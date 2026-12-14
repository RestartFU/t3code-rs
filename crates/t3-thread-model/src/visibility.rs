use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::json::{has, id, kind, present, run_id, s, status};

/// `withPreviousProviderTurnUsage`.
pub fn with_previous_provider_turn_usage(turns: &[Value], next: Value) -> Value {
    if has(&next, "tokenUsage") {
        return next;
    }
    let native = next.get("nativeTurnRef");
    if native.and_then(|r| s(r, "driver")) == Some("opencode")
        && present(&next, "completedAt")
        && has(&next, "turnTokenUsage")
    {
        return next;
    }
    match turns
        .iter()
        .find(|turn| id(turn) == id(&next))
        .and_then(|turn| turn.get("tokenUsage"))
    {
        Some(usage) => {
            let mut next = next;
            crate::json::set(&mut next, "tokenUsage", usage.clone());
            next
        }
        None => next,
    }
}

fn is_held_run(run: &Value) -> bool {
    let status = status(run);
    status == "queued" || (status == "cancelled" && !present(run, "startedAt"))
}

fn is_superseded_interrupt(item: &Value, attempts: &[Value], items: &[Value]) -> bool {
    if kind(item) != "run_interrupt_result" {
        return false;
    }
    let (Some(run), Some(node)) = (run_id(item), s(item, "nodeId")) else {
        return false;
    };
    let superseded = attempts.iter().any(|attempt| {
        run_id(attempt) == Some(run)
            && s(attempt, "rootNodeId") == Some(node)
            && status(attempt) == "superseded"
    });
    if !superseded {
        return false;
    }
    !items.iter().any(|candidate| {
        kind(candidate) == "run_interrupt_request"
            && status(candidate) != "cancelled"
            && run_id(candidate) == Some(run)
    })
}

/// `isOrchestrationV2TurnItemVisible`.
pub fn is_turn_item_visible(
    item: &Value,
    runs: &[Value],
    attempts: &[Value],
    items: &[Value],
) -> bool {
    let run = run_id(item).and_then(|rid| runs.iter().rev().find(|run| id(run) == Some(rid)));
    if run.is_some_and(|run| status(run) == "rolled_back") {
        return false;
    }
    if kind(item) == "user_message"
        && s(item, "inputIntent") == Some("queued_turn")
        && run.is_some_and(is_held_run)
    {
        return false;
    }
    !is_superseded_interrupt(item, attempts, items)
}

/// `createOrchestrationV2TurnItemVisibility`.
pub struct TurnItemVisibility {
    statuses: HashMap<String, String>,
    superseded_roots: HashMap<String, HashSet<String>>,
    interrupt_runs: HashSet<Option<String>>,
}

impl TurnItemVisibility {
    pub fn new(runs: &[Value], attempts: &[Value], items: &[Value]) -> Self {
        let mut statuses = HashMap::new();
        for run in runs {
            let Some(rid) = id(run) else { continue };
            if status(run) == "rolled_back" || is_held_run(run) {
                statuses.insert(rid.to_owned(), status(run).to_owned());
            } else {
                statuses.remove(rid);
            }
        }
        let mut superseded_roots: HashMap<String, HashSet<String>> = HashMap::new();
        for attempt in attempts {
            if status(attempt) != "superseded" {
                continue;
            }
            superseded_roots
                .entry(run_id(attempt).unwrap_or("").to_owned())
                .or_default()
                .insert(s(attempt, "rootNodeId").unwrap_or("").to_owned());
        }
        let mut interrupt_runs = HashSet::new();
        if !superseded_roots.is_empty() {
            for item in items {
                if kind(item) == "run_interrupt_request" && status(item) != "cancelled" {
                    interrupt_runs.insert(run_id(item).map(str::to_owned));
                }
            }
        }
        Self {
            statuses,
            superseded_roots,
            interrupt_runs,
        }
    }

    pub fn is_visible(&self, item: &Value) -> bool {
        if self.statuses.is_empty() && self.superseded_roots.is_empty() {
            return true;
        }
        let status = run_id(item)
            .and_then(|rid| self.statuses.get(rid))
            .map(String::as_str);
        if status == Some("rolled_back") {
            return false;
        }
        if matches!(status, Some("queued" | "cancelled"))
            && kind(item) == "user_message"
            && s(item, "inputIntent") == Some("queued_turn")
        {
            return false;
        }
        !(kind(item) == "run_interrupt_result"
            && run_id(item).is_some()
            && s(item, "nodeId").is_some()
            && self
                .superseded_roots
                .get(run_id(item).unwrap_or(""))
                .is_some_and(|roots| roots.contains(s(item, "nodeId").unwrap_or("")))
            && !self
                .interrupt_runs
                .contains(&run_id(item).map(str::to_owned)))
    }
}

/// `isOrchestrationV2WorkActive`.
pub fn is_work_active(status: &str) -> bool {
    matches!(status, "pending" | "running" | "waiting")
}
