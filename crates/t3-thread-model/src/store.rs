use serde_json::{json, Map, Value};

use crate::bodies::bounded_snapshot_projection;
use crate::history::{
    merge_older_history_into_projection, merge_older_messages_into_projection,
    merge_older_subagents_into_projection, merge_restored_history_messages_into_projection,
    oldest_history_seam, HistoryMeta, HistoryPage,
};
use crate::json::{expected, i, is_true, kind, object, req_str, req_u64, s, Decoded};
use crate::projection::{
    apply_projection_event, apply_text_delta, is_known_turn_item, ApplyOptions, ThreadProjection,
    DOMAIN_EVENT_TYPES,
};

pub const SUBSCRIBE_THREAD_METHOD: &str = "orchestration.subscribeThread";
pub const MAX_TEXT_DELTA_RESYNCS: u32 = 2;

#[derive(Clone, Debug, PartialEq)]
pub struct ThreadSnapshot {
    pub snapshot_sequence: u64,
    pub projection: ThreadProjection,
    pub history_cursor: Option<String>,
    pub has_more_history: Option<bool>,
    pub latest_local_turn_ordinal: Option<i64>,
    /// Whether the snapshot carried any of the history fields.
    pub progressive_history: bool,
}

/// One item of `orchestration.subscribeThread` (`OrchestrationV2ThreadStreamItem`).
#[derive(Clone, Debug, PartialEq)]
pub enum ThreadStreamItem {
    Synchronized,
    Snapshot(Box<ThreadSnapshot>),
    Event { sequence: u64, event: Value },
    TextDelta { sequence: u64, delta: Value },
    UnknownEvent { sequence: u64, event_type: String },
}

impl ThreadStreamItem {
    pub fn decode(value: &Value) -> Decoded<Self> {
        object(value, "item")?;
        match s(value, "kind") {
            Some("synchronized") => Ok(Self::Synchronized),
            Some("snapshot") => {
                let projection =
                    ThreadProjection::decode(value.get("projection").unwrap_or(&Value::Null))?;
                let projection = bounded_snapshot_projection(
                    projection,
                    is_true(value, "turnItemsOmitLocalVisible"),
                );
                Ok(Self::Snapshot(Box::new(ThreadSnapshot {
                    snapshot_sequence: req_u64(value, "snapshotSequence")?,
                    projection,
                    history_cursor: s(value, "historyCursor").map(str::to_owned),
                    has_more_history: value.get("hasMoreHistory").and_then(Value::as_bool),
                    latest_local_turn_ordinal: i(value, "latestLocalTurnOrdinal"),
                    progressive_history: [
                        "historyCursor",
                        "hasMoreHistory",
                        "latestLocalTurnOrdinal",
                    ]
                    .iter()
                    .any(|key| value.get(*key).is_some()),
                })))
            }
            Some("event") => {
                let sequence = req_u64(value, "sequence")?;
                let event = value.get("event").unwrap_or(&Value::Null);
                object(event, "event")?;
                let event_type = req_str(event, "type")?;
                let payload = event.get("payload").unwrap_or(&Value::Null);
                if !DOMAIN_EVENT_TYPES.contains(&event_type.as_str())
                    || (event_type == "turn-item.updated" && !is_known_turn_item(payload))
                {
                    return Ok(Self::UnknownEvent {
                        sequence,
                        event_type,
                    });
                }
                object(payload, "event.payload")?;
                Ok(Self::Event {
                    sequence,
                    event: event.clone(),
                })
            }
            Some("text-delta") => {
                let sequence = req_u64(value, "sequence")?;
                match s(value, "target") {
                    Some("message" | "turn-item" | "plan") => {}
                    _ => return expected("target", "message, turn-item or plan"),
                }
                req_str(value, "id")?;
                req_u64(value, "offset")?;
                req_str(value, "chunk")?;
                Ok(Self::TextDelta {
                    sequence,
                    delta: value.clone(),
                })
            }
            _ => expected("kind", "a thread stream item kind"),
        }
    }

    pub fn sequence(&self) -> Option<u64> {
        match self {
            Self::Synchronized => None,
            Self::Snapshot(snapshot) => Some(snapshot.snapshot_sequence),
            Self::Event { sequence, .. }
            | Self::TextDelta { sequence, .. }
            | Self::UnknownEvent { sequence, .. } => Some(*sequence),
        }
    }
}

/// `ThreadStreamState`: a thread built from its stream alone (`threadStream.ts`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThreadStreamState {
    pub projection: Option<ThreadProjection>,
    pub sequence: u64,
    /// `Some` while the snapshot is a window of a longer history, with the latest local turn ordinal.
    pub partial: Option<Option<i64>>,
    pub history_cursor: Option<String>,
}

impl ThreadStreamState {
    fn options(&self) -> ApplyOptions {
        match self.partial {
            Some(latest) => ApplyOptions {
                partial_timeline: true,
                latest_local_turn_ordinal: latest,
            },
            None => ApplyOptions::default(),
        }
    }
}

/// `applyThreadStreamItem`.
pub fn apply_thread_stream_item(state: &mut ThreadStreamState, item: &ThreadStreamItem) {
    let sequence = match item {
        ThreadStreamItem::Snapshot(snapshot) => {
            *state = ThreadStreamState {
                projection: Some(snapshot.projection.clone()),
                sequence: snapshot.snapshot_sequence,
                partial: (snapshot.has_more_history == Some(true)
                    || snapshot.history_cursor.is_some())
                .then_some(snapshot.latest_local_turn_ordinal),
                history_cursor: if snapshot.has_more_history == Some(true) {
                    snapshot.history_cursor.clone()
                } else {
                    None
                },
            };
            return;
        }
        ThreadStreamItem::Synchronized => return,
        ThreadStreamItem::Event { sequence, .. }
        | ThreadStreamItem::TextDelta { sequence, .. }
        | ThreadStreamItem::UnknownEvent { sequence, .. } => *sequence,
    };
    if sequence <= state.sequence {
        return;
    }
    let options = state.options();
    match item {
        ThreadStreamItem::UnknownEvent { .. } => state.sequence = sequence,
        ThreadStreamItem::TextDelta { delta, .. } => {
            let Some(projection) = &state.projection else {
                return;
            };
            if let Some(next) = apply_text_delta(projection, delta, options) {
                state.projection = Some(next);
                state.sequence = sequence;
            }
        }
        ThreadStreamItem::Event { event, .. } => {
            if let Some(projection) = &mut state.projection {
                apply_projection_event(projection, event, options);
            }
            state.sequence = sequence;
            if let (Some(watermark), "turn-item.updated") =
                (state.partial, s(event, "type").unwrap_or(""))
            {
                let ordinal = event.get("payload").map_or(0, crate::json::ordinal);
                if watermark.is_none_or(|latest| ordinal > latest) {
                    state.partial = Some(Some(ordinal));
                }
            }
        }
        _ => {}
    }
}

fn prepend_history(projection: &mut ThreadProjection, page: &HistoryPage) {
    merge_older_history_into_projection(projection, &page.items, None, page.detached);
    merge_older_subagents_into_projection(projection, &page.subagents);
    merge_older_messages_into_projection(projection, &page.messages);
    merge_restored_history_messages_into_projection(projection, &page.items);
}

/// `applyThreadHistoryPage`: merges a page of older turns, fetched from `cursor`, in front.
pub fn apply_thread_history_page(state: &mut ThreadStreamState, cursor: &str, page: &HistoryPage) {
    if state.history_cursor.as_deref() != Some(cursor) {
        return;
    }
    let Some(projection) = &mut state.projection else {
        return;
    };
    prepend_history(projection, page);
    state.history_cursor = if page.has_more_history {
        page.next_cursor.clone()
    } else {
        None
    };
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThreadStatus {
    #[default]
    Empty,
    Synchronizing,
    Live,
    Deleted,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApplyOutcome {
    Applied,
    Unchanged,
    /// The thread was deleted; its rows are gone.
    Deleted,
    /// A text delta did not match the local text: subscribe again without `afterSequence`
    /// (`subscribe_input` does so) to receive a fresh snapshot.
    SnapshotRequired,
}

/// One thread fed by `orchestration.subscribeThread`, as `EnvironmentThreadState` holds it
/// (`threads.ts`), without its cache and its async scheduling.
#[derive(Clone, Debug, Default)]
pub struct ThreadStore {
    projection: Option<ThreadProjection>,
    status: ThreadStatus,
    sequence: u64,
    history: HistoryMeta,
    awaiting_completion: bool,
    force_snapshot: bool,
    delta_resyncs: u32,
    generation: u64,
}

impl ThreadStore {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn projection(&self) -> Option<&ThreadProjection> {
        self.projection.as_ref()
    }

    pub fn status(&self) -> ThreadStatus {
        self.status
    }

    pub fn is_live(&self) -> bool {
        self.status == ThreadStatus::Live
    }

    pub fn sequence(&self) -> u64 {
        self.sequence
    }

    pub fn history(&self) -> &HistoryMeta {
        &self.history
    }

    /// Increments with every snapshot; a history page requested before one no longer applies.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The `orchestration.subscribeThread` input for a new subscription; call when one opens.
    pub fn subscribe_input(&mut self, thread_id: &str) -> Value {
        self.awaiting_completion = true;
        if self.status == ThreadStatus::Live {
            self.status = ThreadStatus::Synchronizing;
        }
        let mut input = Map::new();
        input.insert("threadId".into(), Value::from(thread_id));
        if self.projection.is_some() && !self.force_snapshot {
            input.insert("afterSequence".into(), Value::from(self.sequence));
        }
        input.insert("requestCompletionMarker".into(), Value::Bool(true));
        input.insert("acceptBoundedSnapshot".into(), Value::Bool(true));
        input.insert("acceptPrunedOffWindowMessages".into(), Value::Bool(true));
        input.insert("acceptDedupedBodies".into(), Value::Bool(true));
        if self.delta_resyncs < MAX_TEXT_DELTA_RESYNCS {
            input.insert("acceptTextDeltas".into(), Value::Bool(true));
        }
        Value::Object(input)
    }

    pub fn apply(&mut self, item: &Value) -> Decoded<ApplyOutcome> {
        Ok(self.apply_decoded(&ThreadStreamItem::decode(item)?))
    }

    /// Applies stream items in arrival order. Nothing applies when one fails to decode.
    pub fn apply_items(&mut self, items: &[Value]) -> Decoded<ApplyOutcome> {
        let decoded = items
            .iter()
            .map(ThreadStreamItem::decode)
            .collect::<Decoded<Vec<_>>>()?;
        let mut outcome = ApplyOutcome::Unchanged;
        for item in &decoded {
            match self.apply_decoded(item) {
                ApplyOutcome::Unchanged => {}
                ApplyOutcome::Applied => outcome = ApplyOutcome::Applied,
                stop => return Ok(stop),
            }
        }
        Ok(outcome)
    }

    fn partial(&self) -> ApplyOptions {
        if self.history.history_cursor.is_some()
            || self.history.gaps.as_ref().is_some_and(|g| !g.is_empty())
        {
            ApplyOptions {
                partial_timeline: true,
                latest_local_turn_ordinal: self.history.latest_local_turn_ordinal,
            }
        } else {
            ApplyOptions::default()
        }
    }

    fn settle(&mut self) {
        if !self.awaiting_completion && self.projection.is_some() {
            self.status = ThreadStatus::Live;
        }
    }

    pub fn apply_decoded(&mut self, item: &ThreadStreamItem) -> ApplyOutcome {
        match item {
            ThreadStreamItem::Synchronized => {
                self.awaiting_completion = false;
                if self.projection.is_some()
                    && !matches!(self.status, ThreadStatus::Deleted | ThreadStatus::Live)
                {
                    self.status = ThreadStatus::Live;
                    return ApplyOutcome::Applied;
                }
                ApplyOutcome::Unchanged
            }
            ThreadStreamItem::Snapshot(snapshot) => {
                self.force_snapshot = false;
                self.sequence = snapshot.snapshot_sequence;
                self.generation += 1;
                let projection = snapshot.projection.clone();
                self.history = if snapshot.progressive_history {
                    HistoryMeta {
                        top_seam: snapshot
                            .history_cursor
                            .as_ref()
                            .and_then(|_| oldest_history_seam(&projection.visible_turn_items)),
                        history_cursor: snapshot.history_cursor.clone(),
                        has_more_history: snapshot.has_more_history.unwrap_or(false),
                        latest_local_turn_ordinal: snapshot.latest_local_turn_ordinal,
                        ..HistoryMeta::default()
                    }
                } else {
                    HistoryMeta::default()
                };
                self.projection = Some(projection);
                self.status = if self.awaiting_completion {
                    ThreadStatus::Synchronizing
                } else {
                    ThreadStatus::Live
                };
                ApplyOutcome::Applied
            }
            ThreadStreamItem::UnknownEvent { sequence, .. } => {
                if *sequence > self.sequence {
                    self.sequence = *sequence;
                }
                ApplyOutcome::Unchanged
            }
            ThreadStreamItem::TextDelta { sequence, delta } => {
                if *sequence <= self.sequence {
                    return ApplyOutcome::Unchanged;
                }
                if self.status == ThreadStatus::Deleted {
                    self.sequence = *sequence;
                    return ApplyOutcome::Unchanged;
                }
                let Some(projection) = &self.projection else {
                    return ApplyOutcome::Unchanged;
                };
                match apply_text_delta(projection, delta, self.partial()) {
                    Some(next) => {
                        self.projection = Some(next);
                        self.sequence = *sequence;
                        self.settle();
                        ApplyOutcome::Applied
                    }
                    None => {
                        self.delta_resyncs += 1;
                        self.force_snapshot = true;
                        self.awaiting_completion = true;
                        if self.status == ThreadStatus::Live {
                            self.status = ThreadStatus::Synchronizing;
                        }
                        ApplyOutcome::SnapshotRequired
                    }
                }
            }
            ThreadStreamItem::Event { sequence, event } => {
                if *sequence <= self.sequence {
                    return ApplyOutcome::Unchanged;
                }
                self.sequence = *sequence;
                if self.status == ThreadStatus::Deleted {
                    return ApplyOutcome::Unchanged;
                }
                if kind(event) == "thread.deleted" {
                    if self.projection.is_none() && self.status == ThreadStatus::Empty {
                        self.status = ThreadStatus::Deleted;
                        return ApplyOutcome::Deleted;
                    }
                    self.projection = None;
                    self.history = HistoryMeta::default();
                    self.status = ThreadStatus::Deleted;
                    return ApplyOutcome::Deleted;
                }
                let options = self.partial();
                let Some(projection) = &mut self.projection else {
                    return ApplyOutcome::Unchanged;
                };
                if !apply_projection_event(projection, event, options) {
                    return ApplyOutcome::Unchanged;
                }
                if options.partial_timeline && kind(event) == "turn-item.updated" {
                    let ordinal = event.get("payload").map_or(0, crate::json::ordinal);
                    if self
                        .history
                        .latest_local_turn_ordinal
                        .is_none_or(|latest| ordinal > latest)
                    {
                        self.history.latest_local_turn_ordinal = Some(ordinal);
                    }
                }
                self.settle();
                ApplyOutcome::Applied
            }
        }
    }

    /// The query of `GET /api/orchestration/threads/{threadId}/history` for "Load earlier",
    /// or None when the whole thread is loaded.
    pub fn history_page_query(&self) -> Option<Value> {
        let cursor = self.history.history_cursor.as_ref()?;
        Some(json!({ "cursor": cursor, "dedupeBodies": "1" }))
    }

    pub fn begin_history_load(&mut self) {
        if self.history.history_cursor.is_some() {
            self.history.loading = true;
            self.history.error = None;
        }
    }

    pub fn fail_history_load(&mut self, cursor: &str, message: &str) {
        if crate::history::holds_history_cursor(&self.history, cursor) {
            self.history.loading = false;
            self.history.error = Some(message.to_owned());
        }
    }

    /// Merges a history page fetched from `cursor` (`loadEarlier` from the top). Returns false when
    /// a snapshot or another page replaced that cursor since the request.
    pub fn apply_history_page(&mut self, cursor: &str, page: &Value) -> Decoded<bool> {
        let page = HistoryPage::decode(page)?;
        Ok(self.apply_decoded_history_page(cursor, &page))
    }

    pub fn apply_decoded_history_page(&mut self, cursor: &str, page: &HistoryPage) -> bool {
        if self.history.history_cursor.as_deref() != Some(cursor)
            || self.status == ThreadStatus::Deleted
        {
            return false;
        }
        let Some(projection) = &mut self.projection else {
            return false;
        };
        prepend_history(projection, page);
        self.history = crate::history::apply_history_page_meta(&self.history, page);
        true
    }
}
