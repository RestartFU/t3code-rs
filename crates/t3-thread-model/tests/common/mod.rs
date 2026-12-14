#![allow(dead_code)]

use serde_json::{json, Value};
use t3_thread_model::projection::ThreadProjection;

pub const NOW: &str = "2026-06-20T00:00:00.000Z";
pub const THREAD_ID: &str = "thread-v2";

/// `v2Projection`.
pub fn projection_json() -> Value {
    json!({
        "thread": {
            "id": THREAD_ID,
            "projectId": "project-v2",
            "title": "Thread",
            "providerInstanceId": "codex",
            "modelSelection": { "instanceId": "codex", "model": "gpt-5.4" },
            "runtimeMode": "full-access",
            "interactionMode": "default",
            "branch": null,
            "worktreePath": null,
            "activeProviderThreadId": null,
            "lineage": { "rootThreadId": THREAD_ID, "parentThreadId": null, "relationshipToParent": null },
            "forkedFrom": null,
            "createdBy": "user",
            "creationSource": "web",
            "createdAt": NOW,
            "updatedAt": NOW,
            "archivedAt": null,
            "settledOverride": null,
            "settledAt": null,
            "lastVisitedAt": null,
            "deletedAt": null
        },
        "runs": [],
        "attempts": [],
        "nodes": [],
        "subagents": [],
        "providerSessions": [],
        "providerThreads": [],
        "providerTurns": [],
        "runtimeRequests": [],
        "messages": [],
        "plans": [],
        "turnItems": [],
        "checkpointScopes": [],
        "checkpoints": [],
        "contextHandoffs": [],
        "contextTransfers": [],
        "visibleTurnItems": [],
        "updatedAt": NOW
    })
}

pub fn projection() -> ThreadProjection {
    ThreadProjection::decode(&projection_json()).expect("fixture projection")
}

pub fn projection_with(patch: Value) -> ThreadProjection {
    let mut value = projection_json();
    merge(&mut value, patch);
    ThreadProjection::decode(&value).expect("patched projection")
}

/// Shallow `{ ...base, ...patch }`.
pub fn merge(base: &mut Value, patch: Value) {
    if let (Some(base), Value::Object(patch)) = (base.as_object_mut(), patch) {
        for (key, value) in patch {
            base.insert(key, value);
        }
    }
}

pub fn with(base: Value, patch: Value) -> Value {
    let mut base = base;
    merge(&mut base, patch);
    base
}

/// The fields every turn item carries, as `v2MessageRow` sets them.
pub fn item_base(id: &str, item_type: &str, ordinal: i64) -> Value {
    json!({
        "id": id,
        "threadId": THREAD_ID,
        "runId": null,
        "nodeId": null,
        "providerThreadId": null,
        "providerTurnId": null,
        "nativeItemRef": null,
        "parentItemId": null,
        "ordinal": ordinal,
        "status": "completed",
        "title": null,
        "startedAt": NOW,
        "completedAt": NOW,
        "updatedAt": NOW,
        "type": item_type
    })
}

pub fn user_message_item(text: &str, ordinal: i64) -> Value {
    with(
        item_base(text, "user_message", ordinal),
        json!({
            "createdBy": "user",
            "creationSource": "web",
            "messageId": text,
            "inputIntent": "turn_start",
            "text": text,
            "attachments": []
        }),
    )
}

pub fn row(item: Value) -> Value {
    json!({
        "position": 0,
        "visibility": "local",
        "sourceThreadId": THREAD_ID,
        "sourceItemId": item["id"],
        "item": item
    })
}

/// `v2MessageRow`.
pub fn message_row(text: &str, ordinal: i64) -> Value {
    row(user_message_item(text, ordinal))
}

pub fn event(event_type: &str, payload: Value) -> Value {
    json!({
        "id": format!("event-{event_type}"),
        "type": event_type,
        "threadId": THREAD_ID,
        "occurredAt": NOW,
        "payload": payload
    })
}

pub fn stream_event(sequence: u64, event_type: &str, payload: Value) -> Value {
    json!({ "kind": "event", "sequence": sequence, "event": event(event_type, payload) })
}

pub fn snapshot_item(sequence: u64, projection: Value) -> Value {
    json!({ "kind": "snapshot", "snapshotSequence": sequence, "projection": projection })
}

pub fn ms(iso: &str) -> i64 {
    t3_shell_model::iso::parse(iso).expect("iso")
}
