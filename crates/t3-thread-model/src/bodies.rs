use std::collections::HashMap;

use serde_json::Value;

use crate::json::{id, is_true, kind, remove, s, set};
use crate::projection::{ProjectedRow, ThreadProjection};

/// Where a deduped body is copied back from (`DedupedBodySource`).
pub trait BodySource {
    fn message_text(&self, id: &str) -> Option<String>;
    fn checkpoint_files(&self, id: &str) -> Option<Value>;
    fn subagent(&self, id: &str) -> Option<Value>;
}

/// `restoreSubagentBodies`.
pub fn restore_subagent_bodies(value: Value, previous: Option<&Value>) -> Value {
    let Some(previous) = previous else {
        return value;
    };
    let previous_prompt = s(previous, "prompt").unwrap_or("");
    let previous_result = previous.get("result").filter(|r| !r.is_null());
    let restore_prompt = is_true(&value, "promptOmitted")
        && s(&value, "prompt") == Some("")
        && !previous_prompt.is_empty();
    let restore_result = is_true(&value, "resultOmitted")
        && value.get("result").is_none_or(Value::is_null)
        && previous_result.is_some();
    if !restore_prompt && !restore_result {
        return value;
    }
    let keep_prompt_omitted = if restore_prompt {
        is_true(previous, "promptOmitted")
    } else {
        is_true(&value, "promptOmitted")
    };
    let keep_result_omitted = if restore_result {
        is_true(previous, "resultOmitted")
    } else {
        is_true(&value, "resultOmitted")
    };
    let mut next = value;
    remove(&mut next, "promptOmitted");
    remove(&mut next, "resultOmitted");
    if restore_prompt {
        set(&mut next, "prompt", Value::from(previous_prompt));
    }
    if keep_prompt_omitted {
        set(&mut next, "promptOmitted", Value::Bool(true));
    }
    if restore_result {
        set(
            &mut next,
            "result",
            previous_result.cloned().unwrap_or(Value::Null),
        );
    }
    if keep_result_omitted {
        set(&mut next, "resultOmitted", Value::Bool(true));
    }
    next
}

/// `restoreTurnItemBodies`.
pub fn restore_turn_item_bodies(item: Value, source: &dyn BodySource) -> Value {
    match kind(&item) {
        "user_message" | "assistant_message" => {
            if !is_true(&item, "textOmitted") {
                return item;
            }
            let Some(text) = s(&item, "messageId").and_then(|m| source.message_text(m)) else {
                return item;
            };
            let mut next = item;
            remove(&mut next, "textOmitted");
            set(&mut next, "text", Value::from(text));
            next
        }
        "checkpoint" => {
            if !is_true(&item, "filesOmitted") {
                return item;
            }
            let Some(files) = s(&item, "checkpointId").and_then(|c| source.checkpoint_files(c))
            else {
                return item;
            };
            let count = files.as_array().map_or(0, Vec::len) as u64;
            let total = item
                .get("filesTotal")
                .and_then(|t| t.get("count"))
                .and_then(Value::as_u64);
            if count == 0 && total.unwrap_or(0) > 0 {
                return item;
            }
            let mut next = item;
            if total.is_some_and(|total| count < total) {
                set(&mut next, "files", files);
                return next;
            }
            remove(&mut next, "filesOmitted");
            remove(&mut next, "filesTotal");
            set(&mut next, "files", files);
            next
        }
        "subagent" => {
            if is_true(&item, "promptOmitted") || is_true(&item, "resultOmitted") {
                let previous = s(&item, "subagentId").and_then(|id| source.subagent(id));
                restore_subagent_bodies(item, previous.as_ref())
            } else {
                item
            }
        }
        _ => item,
    }
}

struct SnapshotSource {
    messages: HashMap<String, String>,
    checkpoints: HashMap<String, Value>,
    subagents: HashMap<String, Value>,
}

impl SnapshotSource {
    fn new(projection: &ThreadProjection) -> Self {
        Self {
            messages: projection
                .messages
                .iter()
                .filter_map(|m| Some((id(m)?.to_owned(), s(m, "text").unwrap_or("").to_owned())))
                .collect(),
            checkpoints: projection
                .checkpoints
                .iter()
                .filter_map(|c| {
                    Some((
                        id(c)?.to_owned(),
                        c.get("files").cloned().unwrap_or(Value::Array(vec![])),
                    ))
                })
                .collect(),
            subagents: projection
                .subagents
                .iter()
                .filter_map(|a| Some((id(a)?.to_owned(), a.clone())))
                .collect(),
        }
    }
}

impl BodySource for SnapshotSource {
    fn message_text(&self, id: &str) -> Option<String> {
        self.messages.get(id).cloned()
    }
    fn checkpoint_files(&self, id: &str) -> Option<Value> {
        self.checkpoints.get(id).cloned()
    }
    fn subagent(&self, id: &str) -> Option<Value> {
        self.subagents.get(id).cloned()
    }
}

/// The newest record first, as a deduped item repeats one the stream just sent.
pub(crate) struct LatestSource<'a>(pub &'a ThreadProjection);

impl BodySource for LatestSource<'_> {
    fn message_text(&self, wanted: &str) -> Option<String> {
        self.0
            .messages
            .iter()
            .rev()
            .find(|m| id(m) == Some(wanted))
            .map(|m| s(m, "text").unwrap_or("").to_owned())
    }
    fn checkpoint_files(&self, wanted: &str) -> Option<Value> {
        self.0
            .checkpoints
            .iter()
            .rev()
            .find(|c| id(c) == Some(wanted))
            .and_then(|c| c.get("files").cloned())
    }
    fn subagent(&self, wanted: &str) -> Option<Value> {
        self.0
            .subagents
            .iter()
            .rev()
            .find(|a| id(a) == Some(wanted))
            .cloned()
    }
}

fn map_local_turn_items(projection: &mut ThreadProjection, map: impl Fn(Value) -> Value) {
    let thread_id = projection.thread_id().to_owned();
    for row in &mut projection.visible_turn_items {
        if !row.is_local() && row.source_thread_id != thread_id {
            continue;
        }
        row.item = map(std::mem::take(&mut row.item));
    }
    for item in &mut projection.turn_items {
        *item = map(std::mem::take(item));
    }
}

/// `restoreSnapshotBodies`: call on every snapshot before the reducer sees it.
pub fn restore_snapshot_bodies(projection: &mut ThreadProjection) {
    let source = SnapshotSource::new(projection);
    map_local_turn_items(projection, |item| restore_turn_item_bodies(item, &source));
}

fn is_local_timeline_row(thread_id: &str, row: &ProjectedRow) -> bool {
    row.is_local() || row.source_thread_id == thread_id
}

/// `restoreLocalVisibleTurnItems`.
pub fn restore_local_visible_turn_items(projection: &mut ThreadProjection) {
    let thread_id = projection.thread_id().to_owned();
    let mut local: Vec<Value> = projection
        .visible_turn_items
        .iter()
        .filter(|row| is_local_timeline_row(&thread_id, row))
        .map(|row| row.item.clone())
        .collect();
    if local.is_empty() {
        return;
    }
    local.append(&mut projection.turn_items);
    projection.turn_items = local;
}

/// `boundedSnapshotProjection`.
pub fn bounded_snapshot_projection(
    mut projection: ThreadProjection,
    omit_local_visible: bool,
) -> ThreadProjection {
    if omit_local_visible {
        restore_local_visible_turn_items(&mut projection);
    }
    restore_snapshot_bodies(&mut projection);
    projection
}

struct PageSource {
    messages: HashMap<String, String>,
    subagents: HashMap<String, Value>,
}

impl BodySource for PageSource {
    fn message_text(&self, id: &str) -> Option<String> {
        self.messages.get(id).cloned()
    }
    fn checkpoint_files(&self, _id: &str) -> Option<Value> {
        None
    }
    fn subagent(&self, id: &str) -> Option<Value> {
        self.subagents.get(id).cloned()
    }
}

/// `restoreHistoryPageBodies`.
pub fn restore_history_page_bodies(
    items: &mut [ProjectedRow],
    messages: &[Value],
    subagents: &[Value],
) {
    if messages.is_empty() && subagents.is_empty() {
        return;
    }
    let source = PageSource {
        messages: messages
            .iter()
            .filter_map(|m| Some((id(m)?.to_owned(), s(m, "text").unwrap_or("").to_owned())))
            .collect(),
        subagents: subagents
            .iter()
            .filter_map(|a| Some((id(a)?.to_owned(), a.clone())))
            .collect(),
    };
    for row in items {
        row.item = restore_turn_item_bodies(std::mem::take(&mut row.item), &source);
    }
}
