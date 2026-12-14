use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::json::{arr, id, is_true, kind, ms, ordinal, run_id, s, status};
use crate::projection::{renumber, ProjectedRow, ThreadProjection};
use crate::visibility::is_turn_item_visible;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryGapSeam {
    pub seam_item_id: String,
    pub ordinal: i64,
}

/// The skipped rows strictly between `after_ordinal` and the seam, loaded from the newest back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HistoryGap {
    pub seam: HistoryGapSeam,
    pub after_ordinal: i64,
    pub cursor: String,
}

/// `ThreadHistoryMeta`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HistoryMeta {
    pub history_cursor: Option<String>,
    pub top_seam: Option<HistoryGapSeam>,
    pub has_more_history: bool,
    pub loading: bool,
    pub error: Option<String>,
    pub expanded: bool,
    pub latest_local_turn_ordinal: Option<i64>,
    pub gaps: Option<Vec<HistoryGap>>,
}

/// `OrchestrationV2ThreadHistoryPage`.
#[derive(Clone, Debug, PartialEq)]
pub struct HistoryPage {
    pub snapshot_sequence: u64,
    pub items: Vec<ProjectedRow>,
    pub next_cursor: Option<String>,
    pub has_more_history: bool,
    pub subagents: Vec<Value>,
    pub messages: Vec<Value>,
    pub deferred_turn: bool,
    pub detached: bool,
    pub has_earlier_user_message: bool,
}

impl HistoryPage {
    /// Decodes a page and restores its deduped bodies, as the client does before merging.
    pub fn decode(value: &Value) -> crate::json::Decoded<Self> {
        crate::json::object(value, "page")?;
        let mut items = crate::projection::decode_rows(crate::json::req_array(value, "items")?)?;
        let subagents = arr(value, "subagents").to_vec();
        let messages = arr(value, "messages").to_vec();
        crate::bodies::restore_history_page_bodies(&mut items, &messages, &subagents);
        Ok(Self {
            snapshot_sequence: crate::json::u(value, "snapshotSequence").unwrap_or(0),
            items,
            next_cursor: s(value, "nextCursor").map(str::to_owned),
            has_more_history: is_true(value, "hasMoreHistory"),
            subagents,
            messages,
            deferred_turn: is_true(value, "deferredTurn"),
            detached: is_true(value, "detached"),
            has_earlier_user_message: is_true(value, "hasEarlierUserMessage"),
        })
    }
}

pub fn oldest_history_seam(items: &[ProjectedRow]) -> Option<HistoryGapSeam> {
    items
        .iter()
        .find(|row| kind(&row.item) != "run_interrupt_request")
        .map(|row| HistoryGapSeam {
            seam_item_id: row.source_item_id.clone(),
            ordinal: row.ordinal(),
        })
}

/// Whether `cursor` still loads rows the timeline lacks: its top, or one of its gaps.
pub fn holds_history_cursor(history: &HistoryMeta, cursor: &str) -> bool {
    history.history_cursor.as_deref() == Some(cursor)
        || history
            .gaps
            .iter()
            .flatten()
            .any(|gap| gap.cursor == cursor)
}

pub fn clear_active_history_loading(request_cursor: &str, history: &HistoryMeta) -> HistoryMeta {
    if !holds_history_cursor(history, request_cursor) || !history.loading {
        return history.clone();
    }
    HistoryMeta {
        loading: false,
        ..history.clone()
    }
}

fn row_key(row: &ProjectedRow) -> String {
    format!("{}:{}", row.source_thread_id, row.source_item_id)
}

fn place_by_ordinal(current: &[ProjectedRow], page: Vec<ProjectedRow>) -> Vec<ProjectedRow> {
    let held: HashSet<String> = current.iter().map(row_key).collect();
    let fresh: Vec<ProjectedRow> = page
        .into_iter()
        .filter(|row| !held.contains(&row_key(row)))
        .collect();
    let mut merged = Vec::with_capacity(current.len() + fresh.len());
    let mut fresh = fresh.into_iter().peekable();
    for row in current {
        while fresh
            .peek()
            .is_some_and(|next| next.ordinal() < row.ordinal())
        {
            merged.extend(fresh.next());
        }
        merged.push(row.clone());
    }
    merged.extend(fresh);
    merged
}

fn interleave_page(
    current: &[ProjectedRow],
    page: Vec<ProjectedRow>,
    page_keys: &HashSet<String>,
) -> Vec<ProjectedRow> {
    let current_index: HashMap<String, usize> = current
        .iter()
        .enumerate()
        .map(|(i, row)| (row_key(row), i))
        .collect();
    let mut merged = Vec::new();
    let mut pending = Vec::new();
    let mut next = 0;
    let emit_through = |end: usize, merged: &mut Vec<ProjectedRow>, next: &mut usize| {
        while *next < end {
            let row = &current[*next];
            if !page_keys.contains(&row_key(row)) {
                merged.push(row.clone());
            }
            *next += 1;
        }
    };
    for row in page {
        match current_index.get(&row_key(&row)) {
            None => pending.push(row),
            Some(&index) => {
                emit_through(index + 1, &mut merged, &mut next);
                merged.append(&mut pending);
                merged.push(row);
            }
        }
    }
    merged.append(&mut pending);
    emit_through(current.len(), &mut merged, &mut next);
    merged
}

fn base64url_decode(input: &str) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    let mut buffer = 0u32;
    let mut bits = 0;
    for byte in input.bytes() {
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'-' => 62,
            b'_' => 63,
            b'=' => continue,
            _ => return None,
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((buffer >> bits) as u8);
        }
    }
    Some(out)
}

/// `deferredWorkRequiresDeferredTurnPage`.
pub fn deferred_work_requires_deferred_turn_page(deferred: &Value) -> bool {
    if is_true(deferred, "deferredTurn") {
        return true;
    }
    s(deferred, "cursor")
        .and_then(base64url_decode)
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
        .is_some_and(|parsed| parsed.get("dt") == Some(&Value::Bool(true)))
}

/// A page of a deferred work disclosure (`work` in `mergeOlderHistoryIntoProjection`).
#[derive(Clone, Debug)]
pub struct WorkPage {
    pub anchor_id: String,
    pub next_cursor: Option<String>,
    pub deferred_turn: bool,
}

fn is_local_or_own(projection: &ThreadProjection, row: &ProjectedRow) -> bool {
    row.is_local() || row.source_thread_id == projection.thread_id()
}

fn rolled_back_runs(projection: &ThreadProjection) -> HashSet<String> {
    projection
        .runs
        .iter()
        .filter(|run| status(run) == "rolled_back")
        .filter_map(|run| id(run).map(str::to_owned))
        .collect()
}

/// `mergeOlderHistoryIntoProjection`.
pub fn merge_older_history_into_projection(
    projection: &mut ThreadProjection,
    older_items: &[ProjectedRow],
    work: Option<&WorkPage>,
    detached: bool,
) {
    if older_items.is_empty() && work.is_none() {
        return;
    }
    let start = work.and_then(|work| {
        projection
            .visible_turn_items
            .iter()
            .position(|row| row.source_item_id == work.anchor_id)
    });
    let anchor = start.map(|start| projection.visible_turn_items[start].clone());
    let deferred = anchor
        .as_ref()
        .and_then(|anchor| anchor.item.get("deferredWork").cloned());
    if work.is_some() && deferred.is_none() {
        return;
    }
    if let (Some(work), Some(deferred)) = (work, &deferred) {
        if deferred_work_requires_deferred_turn_page(deferred) && !work.deferred_turn {
            return;
        }
    }
    let current_by_key: HashMap<String, ProjectedRow> = projection
        .visible_turn_items
        .iter()
        .map(|row| (row_key(row), row.clone()))
        .collect();
    let rolled_back = rolled_back_runs(projection);
    let mut turn_item_order: Vec<String> = Vec::new();
    let mut turn_item_by_id: HashMap<String, Value> = HashMap::new();
    for item in &projection.turn_items {
        let key = id(item).unwrap_or("").to_owned();
        if !turn_item_by_id.contains_key(&key) {
            turn_item_order.push(key.clone());
        }
        turn_item_by_id.insert(key, item.clone());
    }
    let mut page_keys = HashSet::new();
    let mut page: Vec<ProjectedRow> = Vec::new();
    let mut overlaps_current = false;
    let earlier_work = work.filter(|work| {
        !work.deferred_turn
            && !projection
                .runs
                .iter()
                .find(|run| id(run) == anchor.as_ref().and_then(|a| run_id(&a.item)))
                .is_some_and(|run| s(run, "completedAt").is_some())
    });
    let last_ordinal = deferred
        .as_ref()
        .and_then(|d| crate::json::i(d, "lastOrdinal"))
        .unwrap_or(0);
    for page_row in older_items {
        if let (Some(_), Some(anchor), Some(_)) = (work, &anchor, &deferred) {
            if page_row.source_thread_id != anchor.source_thread_id
                || page_row.ordinal() < anchor.ordinal()
                || page_row.ordinal() > last_ordinal
            {
                continue;
            }
        }
        let key = row_key(page_row);
        if page_keys.contains(&key) {
            continue;
        }
        let mut row = current_by_key
            .get(&key)
            .cloned()
            .unwrap_or_else(|| page_row.clone());
        if !current_by_key.contains_key(&key) && is_local_or_own(projection, &row) {
            if let Some(current_item) = turn_item_by_id.get(&row.source_item_id) {
                if !matches!(
                    kind(current_item),
                    "run_interrupt_request" | "approval_request" | "user_input_request"
                ) || !is_turn_item_visible(
                    current_item,
                    &projection.runs,
                    &projection.attempts,
                    &projection.turn_items,
                ) {
                    continue;
                }
                row.item = current_item.clone();
            }
            if run_id(&row.item).is_some_and(|rid| rolled_back.contains(rid)) {
                continue;
            }
        }
        page_keys.insert(key.clone());
        if current_by_key.contains_key(&key) {
            overlaps_current = true;
        }
        if let Some(work) = earlier_work {
            row.work_anchor_id = Some(work.anchor_id.clone());
        }
        if is_local_or_own(projection, &row) && !turn_item_by_id.contains_key(&row.source_item_id) {
            turn_item_order.push(row.source_item_id.clone());
            turn_item_by_id.insert(row.source_item_id.clone(), row.item.clone());
        }
        page.push(row);
    }
    if page.is_empty() && work.is_none() {
        return;
    }
    let visible: Vec<ProjectedRow> = match (work, start, &anchor, &deferred) {
        (Some(work), Some(start), Some(anchor), Some(deferred)) => {
            let rows = &projection.visible_turn_items;
            let mut end = start + 1;
            while end < rows.len() {
                let row = &rows[end];
                if row.source_thread_id != anchor.source_thread_id
                    || row.visibility == crate::projection::Visibility::Synthetic
                    || row.ordinal() > last_ordinal
                {
                    break;
                }
                end += 1;
            }
            let mut item = anchor.item.clone();
            match &work.next_cursor {
                None => crate::json::remove(&mut item, "deferredWork"),
                Some(cursor) => {
                    let mut next = deferred.clone();
                    crate::json::set(&mut next, "cursor", Value::from(cursor.clone()));
                    crate::json::set(&mut item, "deferredWork", next);
                }
            }
            let mut updated = ProjectedRow {
                item,
                ..anchor.clone()
            };
            if let Some(work) = earlier_work {
                updated.work_anchor_id = Some(work.anchor_id.clone());
            }
            let mut section: Vec<ProjectedRow> = page.clone();
            section.extend(
                rows[start..end]
                    .iter()
                    .filter(|row| !page_keys.contains(&row_key(row)))
                    .cloned(),
            );
            let mut ordered: Vec<ProjectedRow> = section
                .into_iter()
                .map(|row| {
                    if row.source_item_id == anchor.source_item_id {
                        updated.clone()
                    } else {
                        row
                    }
                })
                .collect();
            ordered.sort_by_key(ProjectedRow::ordinal);
            if anchor.is_local() {
                let key = id(&updated.item).unwrap_or("").to_owned();
                if !turn_item_by_id.contains_key(&key) {
                    turn_item_order.push(key.clone());
                }
                turn_item_by_id.insert(key, updated.item.clone());
            }
            let mut visible = rows[..start].to_vec();
            visible.extend(ordered);
            visible.extend(rows[end..].iter().cloned());
            visible
        }
        _ => {
            if detached {
                place_by_ordinal(&projection.visible_turn_items, page)
            } else if overlaps_current {
                interleave_page(&projection.visible_turn_items, page, &page_keys)
            } else {
                let mut visible = page;
                visible.extend(projection.visible_turn_items.iter().cloned());
                visible
            }
        }
    };
    if visible == projection.visible_turn_items {
        return;
    }
    projection.turn_items = turn_item_order
        .iter()
        .filter_map(|key| turn_item_by_id.get(key).cloned())
        .collect();
    projection.visible_turn_items = visible;
    renumber(&mut projection.visible_turn_items);
}

/// Adds the records of older subagents; a record already held is newer and stays.
pub fn merge_older_subagents_into_projection(projection: &mut ThreadProjection, older: &[Value]) {
    let held: HashSet<&str> = projection.subagents.iter().filter_map(id).collect();
    let mut added: Vec<Value> = older
        .iter()
        .filter(|a| !held.contains(id(a).unwrap_or("")))
        .cloned()
        .collect();
    if added.is_empty() {
        return;
    }
    added.append(&mut projection.subagents);
    projection.subagents = added;
}

fn message_from_history_turn_item(item: &Value) -> Option<Value> {
    let mut message = serde_json::Map::new();
    let created_at = item
        .get("startedAt")
        .filter(|v| !v.is_null())
        .or_else(|| item.get("updatedAt"))
        .cloned()
        .unwrap_or(Value::Null);
    let copy = |message: &mut serde_json::Map<String, Value>, from: &str, to: &str| {
        message.insert(to.into(), item.get(from).cloned().unwrap_or(Value::Null));
    };
    match kind(item) {
        "user_message" => {
            if is_true(item, "textOmitted") {
                return None;
            }
            copy(&mut message, "messageId", "id");
            copy(&mut message, "threadId", "threadId");
            copy(&mut message, "runId", "runId");
            copy(&mut message, "nodeId", "nodeId");
            message.insert("role".into(), Value::from("user"));
            copy(&mut message, "text", "text");
            copy(&mut message, "attachments", "attachments");
            message.insert("streaming".into(), Value::Bool(false));
            copy(&mut message, "createdBy", "createdBy");
            copy(&mut message, "creationSource", "creationSource");
            message.insert("createdAt".into(), created_at);
            copy(&mut message, "updatedAt", "updatedAt");
            for key in [
                "context",
                "scheduledTaskId",
                "senderThreadId",
                "linkedSender",
                "idleCompaction",
                "workflowScript",
            ] {
                if let Some(value) = item.get(key) {
                    message.insert(key.into(), value.clone());
                }
            }
        }
        "assistant_message" => {
            if is_true(item, "textOmitted") {
                return None;
            }
            copy(&mut message, "messageId", "id");
            copy(&mut message, "threadId", "threadId");
            copy(&mut message, "runId", "runId");
            copy(&mut message, "nodeId", "nodeId");
            message.insert("role".into(), Value::from("assistant"));
            copy(&mut message, "text", "text");
            message.insert(
                "attachments".into(),
                item.get("attachments")
                    .cloned()
                    .unwrap_or(Value::Array(vec![])),
            );
            copy(&mut message, "streaming", "streaming");
            message.insert("createdBy".into(), Value::from("agent"));
            message.insert("creationSource".into(), Value::from("provider"));
            message.insert("createdAt".into(), created_at);
            copy(&mut message, "updatedAt", "updatedAt");
        }
        _ => return None,
    }
    Some(Value::Object(message))
}

struct RunOrder {
    run_ordinal: HashMap<String, i64>,
    unstarted_runs: HashSet<String>,
    unstarted_messages: HashSet<String>,
}

impl RunOrder {
    fn new(projection: &ThreadProjection) -> Self {
        let mut order = Self {
            run_ordinal: HashMap::new(),
            unstarted_runs: HashSet::new(),
            unstarted_messages: HashSet::new(),
        };
        for run in &projection.runs {
            let rid = id(run).unwrap_or("").to_owned();
            order.run_ordinal.insert(rid.clone(), ordinal(run));
            if status(run) == "queued"
                || (s(run, "startedAt").is_none() && status(run) != "rolled_back")
            {
                order.unstarted_runs.insert(rid);
                order
                    .unstarted_messages
                    .insert(s(run, "userMessageId").unwrap_or("").to_owned());
            }
        }
        order
    }

    fn is_unstarted(&self, message: &Value) -> bool {
        self.unstarted_messages.contains(id(message).unwrap_or(""))
            || run_id(message).is_some_and(|rid| self.unstarted_runs.contains(rid))
    }

    fn run_ordinal(&self, message: &Value) -> Option<i64> {
        run_id(message).and_then(|rid| self.run_ordinal.get(rid).copied())
    }
}

fn created_ms(message: &Value) -> i64 {
    ms(message, "createdAt").unwrap_or(0)
}

fn compare_restored(left: &(Value, i64), right: &(Value, i64)) -> std::cmp::Ordering {
    left.1
        .cmp(&right.1)
        .then_with(|| created_ms(&left.0).cmp(&created_ms(&right.0)))
        .then_with(|| id(&left.0).unwrap_or("").cmp(id(&right.0).unwrap_or("")))
}

fn record_message_ordinal(
    ordinals: &mut HashMap<String, i64>,
    item: &Value,
    rolled_back: &HashSet<String>,
    skip_rolled_back: bool,
) {
    if !matches!(kind(item), "user_message" | "assistant_message") {
        return;
    }
    if skip_rolled_back && run_id(item).is_some_and(|rid| rolled_back.contains(rid)) {
        return;
    }
    let message_id = s(item, "messageId").unwrap_or("").to_owned();
    let ordinal = ordinal(item);
    match ordinals.get(&message_id) {
        Some(&previous) if previous <= ordinal => {}
        _ => {
            ordinals.insert(message_id, ordinal);
        }
    }
}

/// Restores pruned local messages from paged turn items; held records stay.
pub fn merge_restored_history_messages_into_projection(
    projection: &mut ThreadProjection,
    older_items: &[ProjectedRow],
) {
    if older_items.is_empty() {
        return;
    }
    let rolled_back = rolled_back_runs(projection);
    let mut existing: HashSet<String> = projection
        .messages
        .iter()
        .filter_map(|m| id(m).map(str::to_owned))
        .collect();
    let mut restored: Vec<(Value, i64)> = Vec::new();
    for row in older_items {
        if !is_local_or_own(projection, row) {
            continue;
        }
        if run_id(&row.item).is_some_and(|rid| rolled_back.contains(rid)) {
            continue;
        }
        let Some(message) = message_from_history_turn_item(&row.item) else {
            continue;
        };
        let message_id = id(&message).unwrap_or("").to_owned();
        if existing.contains(&message_id) {
            continue;
        }
        existing.insert(message_id);
        restored.push((message, row.ordinal()));
    }
    if restored.is_empty() {
        return;
    }
    restored.sort_by(compare_restored);
    let mut ordinals = HashMap::new();
    for row in &projection.visible_turn_items {
        if is_local_or_own(projection, row) {
            record_message_ordinal(&mut ordinals, &row.item, &rolled_back, true);
        }
    }
    for item in &projection.turn_items {
        record_message_ordinal(&mut ordinals, item, &rolled_back, true);
    }
    for row in older_items {
        if is_local_or_own(projection, row) {
            record_message_ordinal(&mut ordinals, &row.item, &rolled_back, true);
        }
    }
    let order = RunOrder::new(projection);
    let should_flush_before =
        |candidate: &(Value, i64), existing: &Value, existing_ordinal: Option<i64>| -> bool {
            let (message, candidate_ordinal) = candidate;
            if let Some(existing_ordinal) = existing_ordinal {
                if *candidate_ordinal != existing_ordinal {
                    return *candidate_ordinal < existing_ordinal;
                }
                let delta = created_ms(message) - created_ms(existing);
                if delta != 0 {
                    return delta < 0;
                }
                return id(message).unwrap_or("") < id(existing).unwrap_or("");
            }
            if order.is_unstarted(existing) && !order.is_unstarted(message) {
                return true;
            }
            if let (Some(existing_run), Some(candidate_run)) =
                (order.run_ordinal(existing), order.run_ordinal(message))
            {
                if candidate_run != existing_run {
                    return candidate_run < existing_run;
                }
            }
            let delta = created_ms(message) - created_ms(existing);
            if delta != 0 {
                return delta < 0;
            }
            if is_true(existing, "workflowScript") {
                return false;
            }
            if run_id(existing).is_some() && run_id(existing) == run_id(message) {
                let existing_role = s(existing, "role");
                let candidate_role = s(message, "role");
                if existing_role == Some("user") && candidate_role == Some("assistant") {
                    return false;
                }
                if existing_role == Some("assistant") && candidate_role == Some("user") {
                    return true;
                }
            }
            true
        };
    let mut merged = Vec::with_capacity(projection.messages.len() + restored.len());
    let mut restored = restored.into_iter().peekable();
    for existing in &projection.messages {
        let existing_ordinal = ordinals.get(id(existing).unwrap_or("")).copied();
        while restored
            .peek()
            .is_some_and(|candidate| should_flush_before(candidate, existing, existing_ordinal))
        {
            merged.extend(restored.next().map(|(m, _)| m));
        }
        merged.push(existing.clone());
    }
    merged.extend(restored.map(|(m, _)| m));
    projection.messages = merged;
}

/// Adds deferred or older messages in turn-item ordinal order; a record already held stays.
pub fn merge_older_messages_into_projection(projection: &mut ThreadProjection, older: &[Value]) {
    if older.is_empty() {
        return;
    }
    let rolled_back = rolled_back_runs(projection);
    let mut held: HashSet<String> = projection
        .messages
        .iter()
        .filter_map(|m| id(m).map(str::to_owned))
        .collect();
    let mut added = Vec::new();
    for message in older {
        let message_id = id(message).unwrap_or("").to_owned();
        if held.contains(&message_id)
            || run_id(message).is_some_and(|rid| rolled_back.contains(rid))
        {
            continue;
        }
        held.insert(message_id);
        added.push(message.clone());
    }
    if added.is_empty() {
        return;
    }
    let mut ordinals = HashMap::new();
    for row in &projection.visible_turn_items {
        record_message_ordinal(&mut ordinals, &row.item, &rolled_back, false);
    }
    for item in &projection.turn_items {
        record_message_ordinal(&mut ordinals, item, &rolled_back, true);
    }
    let order = RunOrder::new(projection);
    let mut without_ordinal = Vec::new();
    let mut with_ordinal: Vec<(Value, i64)> = Vec::new();
    for message in added {
        match ordinals.get(id(&message).unwrap_or("")) {
            None => without_ordinal.push(message),
            Some(&ordinal) => with_ordinal.push((message, ordinal)),
        }
    }
    with_ordinal.sort_by(compare_restored);
    let should_flush_before =
        |candidate: &(Value, i64), existing: &Value, existing_ordinal: Option<i64>| -> bool {
            let (message, candidate_ordinal) = candidate;
            if let Some(existing_ordinal) = existing_ordinal {
                if *candidate_ordinal != existing_ordinal {
                    return *candidate_ordinal < existing_ordinal;
                }
                let delta = created_ms(message) - created_ms(existing);
                if delta != 0 {
                    return delta < 0;
                }
                return id(message).unwrap_or("") < id(existing).unwrap_or("");
            }
            if is_true(existing, "workflowScript") && !is_true(message, "workflowScript") {
                return false;
            }
            if is_true(message, "workflowScript") && !is_true(existing, "workflowScript") {
                return true;
            }
            if order.is_unstarted(existing) {
                return true;
            }
            if let (Some(existing_run), Some(candidate_run)) =
                (order.run_ordinal(existing), order.run_ordinal(message))
            {
                if candidate_run != existing_run {
                    return candidate_run < existing_run;
                }
            }
            created_ms(message) <= created_ms(existing)
        };
    let mut merged = without_ordinal;
    let mut with_ordinal = with_ordinal.into_iter().peekable();
    for existing in &projection.messages {
        let existing_ordinal = ordinals.get(id(existing).unwrap_or("")).copied();
        while with_ordinal
            .peek()
            .is_some_and(|candidate| should_flush_before(candidate, existing, existing_ordinal))
        {
            merged.extend(with_ordinal.next().map(|(m, _)| m));
        }
        merged.push(existing.clone());
    }
    merged.extend(with_ordinal.map(|(m, _)| m));
    projection.messages = merged;
}

/// History meta after a page loaded from the top of the timeline.
pub fn apply_history_page_meta(current: &HistoryMeta, page: &HistoryPage) -> HistoryMeta {
    let top_seam = match page.next_cursor {
        None => None,
        Some(_) => oldest_history_seam(&page.items).or_else(|| current.top_seam.clone()),
    };
    HistoryMeta {
        history_cursor: page.next_cursor.clone(),
        top_seam,
        has_more_history: page.has_more_history,
        loading: false,
        error: None,
        expanded: true,
        latest_local_turn_ordinal: current.latest_local_turn_ordinal,
        gaps: current.gaps.clone(),
    }
}

/// History meta after a page placed by ordinal; `visible` is the timeline before it.
pub fn apply_history_range_meta(
    current: &HistoryMeta,
    visible: &[ProjectedRow],
    page: &HistoryPage,
    request_cursor: &str,
) -> HistoryMeta {
    let range: Vec<&ProjectedRow> = page
        .items
        .iter()
        .filter(|row| kind(&row.item) != "run_interrupt_request")
        .collect();
    let reaches_start = !page.has_more_history || page.next_cursor.is_none();
    let mut history_cursor = current.history_cursor.clone();
    let mut top_seam = current.top_seam.clone();
    let mut has_more_history = current.has_more_history;
    let mut gaps = Vec::new();
    let first = top_seam.clone().or_else(|| oldest_history_seam(visible));
    struct Stretch {
        top: bool,
        cursor: String,
        seam: HistoryGapSeam,
        after_ordinal: i64,
    }
    let mut stretches = Vec::new();
    if let (true, Some(cursor), Some(first)) =
        (current.has_more_history, &current.history_cursor, first)
    {
        stretches.push(Stretch {
            top: true,
            cursor: cursor.clone(),
            seam: first,
            after_ordinal: -1,
        });
    }
    for gap in current.gaps.iter().flatten() {
        stretches.push(Stretch {
            top: false,
            cursor: gap.cursor.clone(),
            seam: gap.seam.clone(),
            after_ordinal: gap.after_ordinal,
        });
    }
    for stretch in stretches {
        let inside = |row: &&&ProjectedRow| {
            row.ordinal() > stretch.after_ordinal && row.ordinal() < stretch.seam.ordinal
        };
        let first_covered = range.iter().find(inside).copied();
        let last_covered = range.iter().rev().find(inside).copied();
        let requested = stretch.cursor == request_cursor && !page.detached;
        let covers_start = reaches_start
            || range
                .iter()
                .any(|row| row.ordinal() <= stretch.after_ordinal);
        let covers_end = requested
            || range
                .iter()
                .any(|row| row.ordinal() >= stretch.seam.ordinal);
        if stretch.top {
            if reaches_start || requested || first_covered.is_some() {
                history_cursor = if reaches_start {
                    None
                } else {
                    page.next_cursor.clone()
                };
                has_more_history = !reaches_start;
                if reaches_start {
                    top_seam = None;
                } else if let Some(first) = first_covered {
                    top_seam = Some(HistoryGapSeam {
                        seam_item_id: first.source_item_id.clone(),
                        ordinal: first.ordinal(),
                    });
                }
            }
        } else if let Some(first) = first_covered {
            if let (false, Some(cursor)) = (covers_start, &page.next_cursor) {
                gaps.push(HistoryGap {
                    cursor: cursor.clone(),
                    seam: HistoryGapSeam {
                        seam_item_id: first.source_item_id.clone(),
                        ordinal: first.ordinal(),
                    },
                    after_ordinal: stretch.after_ordinal,
                });
            }
        } else if !covers_start || !covers_end {
            gaps.push(HistoryGap {
                cursor: if requested {
                    page.next_cursor
                        .clone()
                        .unwrap_or_else(|| stretch.cursor.clone())
                } else {
                    stretch.cursor.clone()
                },
                seam: stretch.seam.clone(),
                after_ordinal: stretch.after_ordinal,
            });
        }
        if let (false, Some(last)) = (covers_end, last_covered) {
            gaps.push(HistoryGap {
                cursor: stretch.cursor.clone(),
                seam: stretch.seam.clone(),
                after_ordinal: last.ordinal(),
            });
        }
    }
    HistoryMeta {
        history_cursor,
        top_seam,
        has_more_history,
        loading: false,
        error: None,
        expanded: true,
        latest_local_turn_ordinal: current.latest_local_turn_ordinal,
        gaps: if gaps.is_empty() { None } else { Some(gaps) },
    }
}

/// A folded row can cover several seams. A seam past the last row goes in the footer (`None`).
pub fn history_gap_seams_by_row(
    seams: &[HistoryGapSeam],
    row_ids: &[String],
    end_ordinal: impl Fn(usize) -> Option<i64>,
) -> Vec<(Option<String>, Vec<String>)> {
    let mut by_row: Vec<(Option<String>, Vec<String>)> = Vec::new();
    let mut ordinals: Vec<Option<i64>> = Vec::new();
    let mut index = 0;
    let mut previous = i64::MIN;
    for seam in seams {
        if seam.ordinal < previous {
            index = 0;
        }
        previous = seam.ordinal;
        while index < row_ids.len() {
            if index == ordinals.len() {
                ordinals.push(end_ordinal(index));
            }
            if ordinals[index].is_some_and(|ordinal| ordinal >= seam.ordinal) {
                break;
            }
            index += 1;
        }
        let key = row_ids.get(index).cloned();
        match by_row.iter_mut().find(|(k, _)| *k == key) {
            Some((_, list)) => list.push(seam.seam_item_id.clone()),
            None => by_row.push((key, vec![seam.seam_item_id.clone()])),
        }
    }
    by_row
}

pub fn should_show_load_earlier_control(history: &HistoryMeta) -> bool {
    history.has_more_history || history.error.is_some()
}

fn starts_turn(item: &Value) -> bool {
    kind(item) == "notification"
        || (kind(item) == "user_message"
            && !matches!(
                s(item, "inputIntent"),
                Some("steer" | "promoted_queued_to_steer")
            ))
}

pub const MAX_AUTO_CONTINUE_HISTORY_PAGES: u64 = 16;
pub const MAX_AUTO_CONTINUE_HISTORY_ITEMS: u64 = 4_000;
pub const MAX_AUTO_CONTINUE_HISTORY_BYTES: u64 = 8 * 1_048_576;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContinuationBudget {
    pub pages: u64,
    pub items: u64,
    pub bytes: u64,
}

/// `nextEarlierHistoryContinuationBudget`: the next budget when "Load earlier" should fetch
/// another page to reach the preceding user message, or None to stop.
pub fn next_earlier_history_continuation_budget(
    page: &HistoryPage,
    budget: ContinuationBudget,
) -> Option<ContinuationBudget> {
    if page.detached || !page.has_more_history {
        return None;
    }
    let wants_more = page.has_earlier_user_message
        || !page.items.iter().any(|row| {
            starts_turn(&row.item)
                || (kind(&row.item) == "user_message" && s(&row.item, "createdBy") == Some("user"))
        });
    if !wants_more {
        return None;
    }
    let pages = budget.pages + 1;
    let items = budget.items + page.items.len() as u64;
    if pages >= MAX_AUTO_CONTINUE_HISTORY_PAGES || items >= MAX_AUTO_CONTINUE_HISTORY_ITEMS {
        return None;
    }
    let encoded: Vec<Value> = page.items.iter().map(ProjectedRow::to_json).collect();
    let bytes = budget.bytes
        + serde_json::to_string(&encoded).map_or(0, |s| s.encode_utf16().count() as u64);
    if bytes >= MAX_AUTO_CONTINUE_HISTORY_BYTES {
        return None;
    }
    Some(ContinuationBudget {
        pages,
        items,
        bytes,
    })
}
