use serde_json::{Map, Value};

use crate::bodies::{restore_subagent_bodies, restore_turn_item_bodies, LatestSource};
use crate::json::{
    expected, id, is_true, kind, object, ordinal, present, req_str, req_u64, run_id, s, set,
    status, upsert, Decoded,
};
use crate::visibility::{
    is_turn_item_visible, with_previous_provider_turn_usage, TurnItemVisibility,
};

/// Every `OrchestrationV2TurnItem` type this port knows; rows of other types are dropped on
/// decode, as the forward-compatible union upstream does.
pub const TURN_ITEM_TYPES: &[&str] = &[
    "notification",
    "user_message",
    "assistant_message",
    "reasoning",
    "proposed_plan",
    "todo_list",
    "user_input_request",
    "file_change",
    "command_execution",
    "file_search",
    "web_search",
    "approval_request",
    "checkpoint",
    "run_interrupt_request",
    "run_interrupt_result",
    "system_notice",
    "error",
    "compaction",
    "handoff",
    "fork",
    "thread_created",
    "secret_request",
    "link_request",
    "feedback_request",
    "handoff_request",
    "subagent",
    "dynamic_tool",
];

pub fn is_known_turn_item(item: &Value) -> bool {
    TURN_ITEM_TYPES.contains(&kind(item))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Visibility {
    Local,
    Inherited,
    Synthetic,
}

impl Visibility {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "local" => Self::Local,
            "inherited" => Self::Inherited,
            "synthetic" => Self::Synthetic,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Local => "local",
            Self::Inherited => "inherited",
            Self::Synthetic => "synthetic",
        }
    }
}

/// An `OrchestrationV2ProjectedTurnItem`; `item` is the turn item as the server sent it.
#[derive(Clone, Debug, PartialEq)]
pub struct ProjectedRow {
    pub position: u64,
    pub visibility: Visibility,
    pub source_thread_id: String,
    pub source_item_id: String,
    pub item: Value,
    /// Set by a work page whose disclosure still owns the row (`ThreadHistoryRow`).
    pub work_anchor_id: Option<String>,
}

impl ProjectedRow {
    pub fn decode(value: &Value) -> Decoded<Self> {
        object(value, "visibleTurnItems[]")?;
        let visibility = s(value, "visibility")
            .and_then(Visibility::parse)
            .map_or_else(
                || expected("visibility", "local, inherited or synthetic"),
                Ok,
            )?;
        let item = value.get("item").cloned().unwrap_or(Value::Null);
        object(&item, "item")?;
        Ok(Self {
            position: req_u64(value, "position")?,
            visibility,
            source_thread_id: req_str(value, "sourceThreadId")?,
            source_item_id: req_str(value, "sourceItemId")?,
            item,
            work_anchor_id: s(value, "workAnchorId").map(str::to_owned),
        })
    }

    pub fn local(item: Value) -> Self {
        Self {
            position: 0,
            visibility: Visibility::Local,
            source_thread_id: s(&item, "threadId").unwrap_or("").to_owned(),
            source_item_id: id(&item).unwrap_or("").to_owned(),
            item,
            work_anchor_id: None,
        }
    }

    pub fn is_local(&self) -> bool {
        self.visibility == Visibility::Local
    }

    pub fn ordinal(&self) -> i64 {
        ordinal(&self.item)
    }

    pub fn to_json(&self) -> Value {
        let mut obj = Map::new();
        obj.insert("position".into(), Value::from(self.position));
        obj.insert("visibility".into(), Value::from(self.visibility.as_str()));
        obj.insert(
            "sourceThreadId".into(),
            Value::from(self.source_thread_id.clone()),
        );
        obj.insert(
            "sourceItemId".into(),
            Value::from(self.source_item_id.clone()),
        );
        obj.insert("item".into(), self.item.clone());
        if let Some(anchor) = &self.work_anchor_id {
            obj.insert("workAnchorId".into(), Value::from(anchor.clone()));
        }
        Value::Object(obj)
    }
}

pub(crate) fn decode_rows(values: &[Value]) -> Decoded<Vec<ProjectedRow>> {
    values
        .iter()
        .filter(|row| row.get("item").is_some_and(is_known_turn_item))
        .map(ProjectedRow::decode)
        .collect()
}

/// An `OrchestrationV2ThreadProjection`. Records stay raw JSON; the reducer reads the fields its
/// rules need and keeps the rest as sent.
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadProjection {
    pub thread: Value,
    pub runs: Vec<Value>,
    pub attempts: Vec<Value>,
    pub nodes: Vec<Value>,
    pub subagents: Vec<Value>,
    pub provider_sessions: Vec<Value>,
    pub provider_threads: Vec<Value>,
    pub provider_turns: Vec<Value>,
    pub runtime_requests: Vec<Value>,
    pub messages: Vec<Value>,
    pub plans: Vec<Value>,
    pub turn_items: Vec<Value>,
    pub checkpoint_scopes: Vec<Value>,
    pub checkpoints: Vec<Value>,
    pub context_handoffs: Vec<Value>,
    pub context_transfers: Vec<Value>,
    pub visible_turn_items: Vec<ProjectedRow>,
    pub updated_at: String,
    pub extra: Map<String, Value>,
}

const RECORD_KEYS: [&str; 15] = [
    "runs",
    "attempts",
    "nodes",
    "subagents",
    "providerSessions",
    "providerThreads",
    "providerTurns",
    "runtimeRequests",
    "messages",
    "plans",
    "turnItems",
    "checkpointScopes",
    "checkpoints",
    "contextHandoffs",
    "contextTransfers",
];

impl ThreadProjection {
    pub fn decode(value: &Value) -> Decoded<Self> {
        let obj = object(value, "projection")?;
        let thread = obj.get("thread").cloned().unwrap_or(Value::Null);
        object(&thread, "thread")?;
        let list = |key: &str| -> Decoded<Vec<Value>> {
            match obj.get(key) {
                None => Ok(Vec::new()),
                Some(Value::Array(items)) => Ok(items.clone()),
                Some(_) => expected(key, "an array"),
            }
        };
        let turn_items = list("turnItems")?
            .into_iter()
            .filter(is_known_turn_item)
            .collect();
        let visible = match obj.get("visibleTurnItems") {
            None => Vec::new(),
            Some(Value::Array(rows)) => decode_rows(rows)?,
            Some(_) => return expected("visibleTurnItems", "an array"),
        };
        let extra = obj
            .iter()
            .filter(|(key, _)| {
                !RECORD_KEYS.contains(&key.as_str())
                    && !matches!(key.as_str(), "thread" | "visibleTurnItems" | "updatedAt")
            })
            .map(|(key, field)| (key.clone(), field.clone()))
            .collect();
        Ok(Self {
            thread,
            runs: list("runs")?,
            attempts: list("attempts")?,
            nodes: list("nodes")?,
            subagents: list("subagents")?,
            provider_sessions: list("providerSessions")?,
            provider_threads: list("providerThreads")?,
            provider_turns: list("providerTurns")?,
            runtime_requests: list("runtimeRequests")?,
            messages: list("messages")?,
            plans: list("plans")?,
            turn_items,
            checkpoint_scopes: list("checkpointScopes")?,
            checkpoints: list("checkpoints")?,
            context_handoffs: list("contextHandoffs")?,
            context_transfers: list("contextTransfers")?,
            visible_turn_items: visible,
            updated_at: req_str(value, "updatedAt")?,
            extra,
        })
    }

    pub fn to_json(&self) -> Value {
        let mut obj = self.extra.clone();
        obj.insert("thread".into(), self.thread.clone());
        for (key, items) in RECORD_KEYS.iter().zip(self.records()) {
            obj.insert((*key).into(), Value::Array(items.clone()));
        }
        obj.insert(
            "visibleTurnItems".into(),
            Value::Array(
                self.visible_turn_items
                    .iter()
                    .map(ProjectedRow::to_json)
                    .collect(),
            ),
        );
        obj.insert("updatedAt".into(), Value::from(self.updated_at.clone()));
        Value::Object(obj)
    }

    fn records(&self) -> [&Vec<Value>; 15] {
        [
            &self.runs,
            &self.attempts,
            &self.nodes,
            &self.subagents,
            &self.provider_sessions,
            &self.provider_threads,
            &self.provider_turns,
            &self.runtime_requests,
            &self.messages,
            &self.plans,
            &self.turn_items,
            &self.checkpoint_scopes,
            &self.checkpoints,
            &self.context_handoffs,
            &self.context_transfers,
        ]
    }

    pub fn thread_id(&self) -> &str {
        id(&self.thread).unwrap_or("")
    }

    fn should_show_local_turn_item(&self, item: &Value) -> bool {
        is_turn_item_visible(item, &self.runs, &self.attempts, &self.turn_items)
    }

    fn active_visible_turn_items(&mut self) {
        let visibility = TurnItemVisibility::new(&self.runs, &self.attempts, &self.turn_items);
        let before = self.visible_turn_items.len();
        self.visible_turn_items
            .retain(|row| !row.is_local() || visibility.is_visible(&row.item));
        if self.visible_turn_items.len() != before {
            renumber(&mut self.visible_turn_items);
        }
    }
}

pub(crate) fn renumber(rows: &mut [ProjectedRow]) {
    for (position, row) in rows.iter_mut().enumerate() {
        row.position = position as u64;
    }
}

/// `ApplyOrchestrationV2ProjectionEventOptions`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ApplyOptions {
    pub partial_timeline: bool,
    pub latest_local_turn_ordinal: Option<i64>,
}

fn oldest_local_turn_ordinal(rows: &[ProjectedRow]) -> Option<i64> {
    rows.iter()
        .filter(|row| row.is_local())
        .map(ProjectedRow::ordinal)
        .min()
}

fn is_unfinished_run_status(status: &str) -> bool {
    matches!(
        status,
        "preparing" | "queued" | "starting" | "running" | "waiting"
    )
}

fn is_below_partial_window(
    projection: &ThreadProjection,
    item: &Value,
    latest: Option<i64>,
) -> bool {
    if latest.is_some_and(|latest| ordinal(item) <= latest) {
        return true;
    }
    oldest_local_turn_ordinal(&projection.visible_turn_items)
        .is_some_and(|oldest| ordinal(item) < oldest)
}

fn should_drop_missing_partial_turn_item(
    projection: &ThreadProjection,
    item: &Value,
    latest: Option<i64>,
) -> bool {
    let item_id = id(item).unwrap_or("");
    if projection
        .visible_turn_items
        .iter()
        .any(|row| row.source_item_id == item_id)
    {
        return false;
    }
    let Some(item_run) = run_id(item) else {
        return is_below_partial_window(projection, item, latest);
    };
    if projection
        .runs
        .iter()
        .any(|run| id(run) == Some(item_run) && is_unfinished_run_status(status(run)))
    {
        return false;
    }
    if projection.visible_turn_items.iter().any(|row| {
        row.is_local() && run_id(&row.item) == Some(item_run) && row.ordinal() <= ordinal(item)
    }) {
        return false;
    }
    is_below_partial_window(projection, item, latest)
}

fn upsert_visible_turn_item(
    projection: &mut ThreadProjection,
    item: &Value,
    partial: bool,
    latest: Option<i64>,
) {
    let item_id = id(item).unwrap_or("").to_owned();
    let rows = &projection.visible_turn_items;
    let mut index = rows.len() as isize - 1;
    let mut can_append = true;
    while index >= 0 {
        let row = &rows[index as usize];
        if row.source_item_id == item_id {
            break;
        }
        if row.position != index as u64 || (row.is_local() && row.ordinal() >= ordinal(item)) {
            can_append = false;
        }
        index -= 1;
    }
    let next = ProjectedRow::local(item.clone());
    if index >= 0 {
        let previous = &rows[index as usize];
        if previous.visibility == next.visibility
            && previous.source_thread_id == next.source_thread_id
        {
            if &previous.item == item {
                return;
            }
            if previous.ordinal() == ordinal(item) {
                let position = previous.position;
                projection.visible_turn_items[index as usize] = ProjectedRow { position, ..next };
                return;
            }
        }
    }
    if index == -1 && partial && should_drop_missing_partial_turn_item(projection, item, latest) {
        return;
    }
    let rows = &mut projection.visible_turn_items;
    if index == -1 && can_append {
        let position = rows.len() as u64;
        rows.push(ProjectedRow { position, ..next });
        return;
    }
    let mut insertion = rows.len();
    for (candidate, row) in rows.iter().enumerate() {
        if candidate as isize != index
            && row.is_local()
            && (row.ordinal() > ordinal(item)
                || (row.ordinal() == ordinal(item)
                    && id(&row.item).unwrap_or("") > item_id.as_str()))
        {
            insertion = candidate;
            break;
        }
    }
    let previous = std::mem::take(rows);
    let len = previous.len();
    let mut next = Some(next);
    for (source, row) in previous.into_iter().enumerate() {
        if source == insertion {
            rows.extend(next.take());
        }
        if source as isize != index {
            rows.push(row);
        }
    }
    if insertion == len {
        rows.extend(next.take());
    }
    renumber(rows);
}

fn remove_visible_item(rows: &mut Vec<ProjectedRow>, source_item_id: &str) {
    if let Some(index) = rows
        .iter()
        .position(|row| row.source_item_id == source_item_id)
    {
        rows.remove(index);
        renumber(rows);
    }
}

fn restore_queued_user_items(projection: &mut ThreadProjection, only_run: Option<&str>) {
    let candidates: Vec<Value> = projection
        .turn_items
        .iter()
        .filter(|item| {
            (only_run.is_none() || run_id(item) == only_run)
                && kind(item) == "user_message"
                && s(item, "inputIntent") == Some("queued_turn")
        })
        .cloned()
        .collect();
    for item in candidates {
        if projection.should_show_local_turn_item(&item) {
            upsert_visible_turn_item(projection, &item, false, None);
        }
    }
}

/// `restoreCachedProjectionVisibility`: older caches can hold delivered queued input that the
/// former visibility rule hid.
pub fn restore_cached_projection_visibility(projection: &mut ThreadProjection) {
    projection.active_visible_turn_items();
    restore_queued_user_items(projection, None);
}

fn reasoning_preview_matches(preview: &str, text: &str) -> bool {
    let collapse = |value: &str| value.split_whitespace().collect::<Vec<_>>().join(" ");
    let preview = preview.strip_suffix('…').unwrap_or(preview);
    collapse(text).starts_with(&collapse(preview))
}

fn thread_pull_request_key(link: &Value) -> String {
    format!(
        "{}/{}#{}",
        s(link, "host").unwrap_or("").trim().to_lowercase(),
        s(link, "repository").unwrap_or("").trim().to_lowercase(),
        link.get("number").map(Value::to_string).unwrap_or_default()
    )
}

fn apply_pull_request_link_update(thread: &mut Value, updated: &Value) {
    let key = thread_pull_request_key(updated);
    let mut replaced = false;
    let links: Vec<Value> = crate::json::arr(thread, "pullRequests")
        .iter()
        .filter_map(|link| {
            if thread_pull_request_key(link) != key {
                return Some(link.clone());
            }
            if replaced {
                return None;
            }
            replaced = true;
            Some(updated.clone())
        })
        .collect();
    set(thread, "pullRequests", Value::Array(links));
}

fn is_queued_provider_thread_placeholder(provider_thread: &Value) -> bool {
    status(provider_thread) == "not_loaded"
        && !present(provider_thread, "firstRunOrdinal")
        && !present(provider_thread, "nativeThreadRef")
        && !present(provider_thread, "providerSessionId")
}

/// Every `OrchestrationV2DomainEvent` type.
pub const DOMAIN_EVENT_TYPES: &[&str] = &[
    "thread.created",
    "thread.archived",
    "thread.unarchived",
    "thread.deleted",
    "thread.settled",
    "thread.unsettled",
    "thread.snoozed",
    "thread.unsnoozed",
    "thread.pinned",
    "thread.auto-settle-set",
    "thread.unpinned",
    "thread.pin-reordered",
    "thread.active-reordered",
    "thread.tags-updated",
    "thread.tool-overrides-updated",
    "thread.visited",
    "thread.marked-unread",
    "thread.metadata-updated",
    "thread.pull-request-synced",
    "thread.issue-synced",
    "thread.runtime-mode-updated",
    "thread.interaction-mode-updated",
    "thread.model-selection-updated",
    "thread.provider-switched",
    "thread.guest-share-updated",
    "thread.pull-request-link-updated",
    "thread.visit-recorded",
    "run.created",
    "run.updated",
    "run.background-work-cancelled",
    "run.output-submitted",
    "run-attempt.created",
    "run-attempt.updated",
    "node.updated",
    "subagent.updated",
    "provider-session.attached",
    "provider-session.updated",
    "provider-session.detached",
    "provider-thread.updated",
    "provider-turn.updated",
    "runtime-request.updated",
    "message.updated",
    "turn-item.updated",
    "plan.updated",
    "checkpoint-scope.created",
    "checkpoint.captured",
    "checkpoint.rollback-requested",
    "context-handoff.updated",
    "context-transfer.created",
    "context-transfer.updated",
];

/// `applyOrchestrationV2ProjectionEvent`. Returns false when the event leaves the projection as
/// it was: another thread's event, or a turn item outside a partial window.
pub fn apply_projection_event(
    projection: &mut ThreadProjection,
    event: &Value,
    options: ApplyOptions,
) -> bool {
    if s(event, "threadId") != Some(projection.thread_id()) {
        return false;
    }
    let payload = event.get("payload").cloned().unwrap_or(Value::Null);
    let occurred_at = s(event, "occurredAt").unwrap_or("").to_owned();
    let bump = |projection: &mut ThreadProjection| {
        if !is_true(event, "cleanup") {
            projection.updated_at = occurred_at.clone();
        }
    };
    match kind(event) {
        "thread.pull-request-link-updated" => {
            apply_pull_request_link_update(&mut projection.thread, &payload);
        }
        "thread.created"
        | "thread.archived"
        | "thread.unarchived"
        | "thread.deleted"
        | "thread.settled"
        | "thread.unsettled"
        | "thread.snoozed"
        | "thread.unsnoozed"
        | "thread.auto-settle-set"
        | "thread.pinned"
        | "thread.unpinned"
        | "thread.pin-reordered"
        | "thread.metadata-updated"
        | "thread.runtime-mode-updated"
        | "thread.interaction-mode-updated"
        | "thread.model-selection-updated"
        | "thread.provider-switched"
        | "thread.guest-share-updated" => {
            bump(projection);
            projection.thread = payload;
        }
        "thread.active-reordered" | "thread.pull-request-synced" | "thread.issue-synced" => {
            projection.updated_at = s(&payload, "updatedAt").unwrap_or("").to_owned();
            projection.thread = payload;
        }
        "thread.visited"
        | "thread.tags-updated"
        | "thread.tool-overrides-updated"
        | "thread.marked-unread" => {
            projection.thread = payload;
        }
        "thread.visit-recorded" => {
            set(
                &mut projection.thread,
                "lastVisitedAt",
                payload.get("lastVisitedAt").cloned().unwrap_or(Value::Null),
            );
            if let Some(opens) = payload.get("opens") {
                set(&mut projection.thread, "opens", opens.clone());
            }
        }
        "run.created" | "run.updated" => {
            bump(projection);
            let known = projection
                .runs
                .iter()
                .find(|run| id(run) == id(&payload))
                .cloned();
            let mut run = payload.clone();
            if !run.get("output").is_some() {
                if let Some(output) = known.as_ref().and_then(|known| known.get("output")) {
                    set(&mut run, "output", output.clone());
                }
            }
            upsert(&mut projection.runs, run);
            projection.active_visible_turn_items();
            let was_queued = known
                .as_ref()
                .is_some_and(|known| status(known) == "queued");
            if was_queued && status(&payload) != "queued" {
                restore_queued_user_items(projection, id(&payload));
            }
        }
        "run.background-work-cancelled" => {
            bump(projection);
            for run in &mut projection.runs {
                if id(run) == s(&payload, "runId") {
                    match payload.get("restartCancelledBackgroundWork") {
                        Some(value) => set(run, "restartCancelledBackgroundWork", value.clone()),
                        None => crate::json::remove(run, "restartCancelledBackgroundWork"),
                    }
                }
            }
        }
        "run.output-submitted" => {
            bump(projection);
            for run in &mut projection.runs {
                if id(run) == s(&payload, "runId") {
                    set(
                        run,
                        "output",
                        payload.get("output").cloned().unwrap_or(Value::Null),
                    );
                }
            }
        }
        "run-attempt.created" | "run-attempt.updated" => {
            bump(projection);
            upsert(&mut projection.attempts, payload);
            projection.active_visible_turn_items();
        }
        "node.updated" => {
            bump(projection);
            upsert(&mut projection.nodes, payload);
        }
        "subagent.updated" => {
            bump(projection);
            let previous = projection
                .subagents
                .iter()
                .find(|a| id(a) == id(&payload))
                .cloned();
            upsert(
                &mut projection.subagents,
                restore_subagent_bodies(payload, previous.as_ref()),
            );
        }
        "provider-session.attached" | "provider-session.updated" => {
            upsert(&mut projection.provider_sessions, payload);
        }
        "provider-session.detached" => {
            let detached = s(&payload, "providerSessionId");
            projection
                .provider_sessions
                .retain(|session| id(session) != detached);
        }
        "provider-thread.updated" => {
            bump(projection);
            if s(&payload, "appThreadId") == Some(projection.thread_id())
                && !is_queued_provider_thread_placeholder(&payload)
            {
                set(
                    &mut projection.thread,
                    "activeProviderThreadId",
                    payload.get("id").cloned().unwrap_or(Value::Null),
                );
            }
            upsert(&mut projection.provider_threads, payload);
        }
        "provider-turn.updated" => {
            bump(projection);
            let turn = with_previous_provider_turn_usage(&projection.provider_turns, payload);
            upsert(&mut projection.provider_turns, turn);
        }
        "runtime-request.updated" => {
            bump(projection);
            upsert(&mut projection.runtime_requests, payload);
        }
        "message.updated" => {
            bump(projection);
            upsert(&mut projection.messages, payload);
        }
        "plan.updated" => {
            bump(projection);
            upsert(&mut projection.plans, payload);
        }
        "turn-item.updated" => {
            return apply_turn_item_updated(projection, payload, options, &occurred_at, event)
        }
        "checkpoint-scope.created" => {
            bump(projection);
            upsert(&mut projection.checkpoint_scopes, payload);
        }
        "checkpoint.captured" => {
            bump(projection);
            upsert(&mut projection.checkpoints, payload);
        }
        "checkpoint.rollback-requested" => bump(projection),
        "context-handoff.updated" => {
            bump(projection);
            upsert(&mut projection.context_handoffs, payload);
        }
        "context-transfer.created" | "context-transfer.updated" => {
            bump(projection);
            upsert(&mut projection.context_transfers, payload);
        }
        _ => return false,
    }
    true
}

fn apply_turn_item_updated(
    projection: &mut ThreadProjection,
    payload: Value,
    options: ApplyOptions,
    occurred_at: &str,
    event: &Value,
) -> bool {
    let mut payload = restore_turn_item_bodies(payload, &LatestSource(projection));
    let item_index = projection
        .turn_items
        .iter()
        .rposition(|item| id(item) == id(&payload));
    let previous = item_index.map(|index| projection.turn_items[index].clone());
    if let Some(deferred) = previous.as_ref().and_then(|p| p.get("deferredWork")) {
        set(&mut payload, "deferredWork", deferred.clone());
    }
    if let Some(previous) = &previous {
        let previous_text = s(previous, "text").unwrap_or("");
        let text = s(&payload, "text").unwrap_or("");
        if kind(&payload) == "reasoning"
            && is_true(&payload, "textOmitted")
            && kind(previous) == "reasoning"
            && !is_true(previous, "textOmitted")
            && previous_text.encode_utf16().count() > text.encode_utf16().count()
            && reasoning_preview_matches(text, previous_text)
        {
            set(&mut payload, "text", Value::from(previous_text));
        }
    }
    if options.partial_timeline
        && item_index.is_none()
        && should_drop_missing_partial_turn_item(
            projection,
            &payload,
            options.latest_local_turn_ordinal,
        )
    {
        return false;
    }
    match item_index {
        Some(index) => projection.turn_items[index] = payload.clone(),
        None => projection.turn_items.push(payload.clone()),
    }
    if !is_true(event, "cleanup") {
        projection.updated_at = occurred_at.to_owned();
    }
    if kind(&payload) == "run_interrupt_request"
        || previous
            .as_ref()
            .is_some_and(|p| kind(p) == "run_interrupt_request")
    {
        projection.active_visible_turn_items();
    }
    if projection.should_show_local_turn_item(&payload) {
        upsert_visible_turn_item(
            projection,
            &payload,
            options.partial_timeline,
            options.latest_local_turn_ordinal,
        );
    } else {
        remove_visible_item(
            &mut projection.visible_turn_items,
            id(&payload).unwrap_or(""),
        );
    }
    true
}

enum ExpectedType {
    Any,
    AssistantMessage,
    ProposedPlan,
}

struct TurnItemDelta<'a> {
    id: &'a str,
    expected: ExpectedType,
    expected_record_id: Option<&'a str>,
    offset: u64,
    chunk: &'a str,
    occurred_at: &'a str,
    updated_at: &'a str,
    done: bool,
}

fn utf16_len(text: &str) -> u64 {
    text.encode_utf16().count() as u64
}

fn apply_turn_item_text_delta(
    mut projection: ThreadProjection,
    input: TurnItemDelta<'_>,
    options: ApplyOptions,
) -> Option<ThreadProjection> {
    let index = projection
        .turn_items
        .iter()
        .rposition(|item| id(item) == Some(input.id))?;
    let existing = &projection.turn_items[index];
    let existing_type = kind(existing);
    if !matches!(
        existing_type,
        "assistant_message" | "reasoning" | "proposed_plan"
    ) {
        return None;
    }
    match input.expected {
        ExpectedType::Any => {}
        ExpectedType::AssistantMessage => {
            if existing_type != "assistant_message"
                || s(existing, "messageId") != input.expected_record_id
            {
                return None;
            }
        }
        ExpectedType::ProposedPlan => {
            if existing_type != "proposed_plan" || s(existing, "planId") != input.expected_record_id
            {
                return None;
            }
        }
    }
    if !is_true(existing, "streaming") || status(existing) != "running" {
        return None;
    }
    let text_key = if existing_type == "proposed_plan" {
        "markdown"
    } else {
        "text"
    };
    let previous_text = s(existing, text_key).unwrap_or("");
    if utf16_len(previous_text) != input.offset {
        return None;
    }
    let mut next = existing.clone();
    set(
        &mut next,
        text_key,
        Value::from(format!("{previous_text}{}", input.chunk)),
    );
    if input.done {
        set(&mut next, "status", Value::from("completed"));
        set(&mut next, "streaming", Value::Bool(false));
        set(&mut next, "completedAt", Value::from(input.updated_at));
    }
    set(&mut next, "updatedAt", Value::from(input.updated_at));
    projection.turn_items[index] = next.clone();
    projection.updated_at = input.occurred_at.to_owned();
    if projection.should_show_local_turn_item(&next) {
        upsert_visible_turn_item(
            &mut projection,
            &next,
            options.partial_timeline,
            options.latest_local_turn_ordinal,
        );
    } else {
        remove_visible_item(&mut projection.visible_turn_items, id(&next).unwrap_or(""));
    }
    Some(projection)
}

/// `applyOrchestrationV2ThreadTextDelta`. None when the delta's record or offset does not match,
/// so the caller resynchronizes.
pub fn apply_text_delta(
    projection: &ThreadProjection,
    delta: &Value,
    options: ApplyOptions,
) -> Option<ThreadProjection> {
    let delta_id = s(delta, "id")?;
    let offset = crate::json::u(delta, "offset")?;
    let chunk = s(delta, "chunk").unwrap_or("");
    let occurred_at = s(delta, "occurredAt").unwrap_or("");
    let done = is_true(delta, "done");
    match s(delta, "target")? {
        "message" => {
            let index = projection
                .messages
                .iter()
                .rposition(|m| id(m) == Some(delta_id))?;
            let existing = &projection.messages[index];
            let text = s(existing, "text").unwrap_or("");
            if !is_true(existing, "streaming") || utf16_len(text) != offset {
                return None;
            }
            let message_updated_at = s(delta, "updatedAt").unwrap_or(occurred_at);
            let mut next_message = existing.clone();
            set(
                &mut next_message,
                "text",
                Value::from(format!("{text}{chunk}")),
            );
            set(
                &mut next_message,
                "updatedAt",
                Value::from(message_updated_at),
            );
            if done {
                set(&mut next_message, "streaming", Value::Bool(false));
            }
            let mut next = projection.clone();
            next.messages[index] = next_message;
            next.updated_at = occurred_at.to_owned();
            let Some(mirror) = s(delta, "mirrorItemId") else {
                return Some(next);
            };
            apply_turn_item_text_delta(
                next,
                TurnItemDelta {
                    id: mirror,
                    expected: ExpectedType::AssistantMessage,
                    expected_record_id: Some(delta_id),
                    offset,
                    chunk,
                    occurred_at,
                    updated_at: s(delta, "mirrorUpdatedAt").unwrap_or(message_updated_at),
                    done,
                },
                options,
            )
        }
        "turn-item" => apply_turn_item_text_delta(
            projection.clone(),
            TurnItemDelta {
                id: delta_id,
                expected: ExpectedType::Any,
                expected_record_id: None,
                offset,
                chunk,
                occurred_at,
                updated_at: s(delta, "updatedAt").unwrap_or(occurred_at),
                done,
            },
            options,
        ),
        "plan" => {
            let index = projection
                .plans
                .iter()
                .rposition(|p| id(p) == Some(delta_id))?;
            let existing = &projection.plans[index];
            let markdown = s(existing, "markdown").unwrap_or("");
            if s(existing, "kind") != Some("proposed_plan")
                || !matches!(status(existing), "draft" | "active")
                || utf16_len(markdown) != offset
            {
                return None;
            }
            let mut next = projection.clone();
            set(
                &mut next.plans[index],
                "markdown",
                Value::from(format!("{markdown}{chunk}")),
            );
            next.updated_at = occurred_at.to_owned();
            let Some(mirror) = s(delta, "mirrorItemId") else {
                return Some(next);
            };
            apply_turn_item_text_delta(
                next,
                TurnItemDelta {
                    id: mirror,
                    expected: ExpectedType::ProposedPlan,
                    expected_record_id: Some(delta_id),
                    offset,
                    chunk,
                    occurred_at,
                    updated_at: s(delta, "mirrorUpdatedAt").unwrap_or(occurred_at),
                    done: false,
                },
                options,
            )
        }
        _ => None,
    }
}
