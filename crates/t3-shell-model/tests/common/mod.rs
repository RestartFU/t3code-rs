#![allow(dead_code)]

use std::sync::Arc;

use t3_shell_model::iso;
use t3_shell_model::models::EnvironmentThreadShell;
use t3_shell_model::thread_sort::Row;
use t3_shell_model::wire::{Ms, ThreadGroup};

pub const ENVIRONMENT: &str = "environment-local";

pub fn at(value: &str) -> Ms {
    iso::parse(value).unwrap_or_else(|| panic!("bad timestamp {value}"))
}

pub fn shell(id: &str) -> EnvironmentThreadShell {
    EnvironmentThreadShell {
        environment_id: ENVIRONMENT.to_owned(),
        id: id.to_owned(),
        project_id: "project-1".to_owned(),
        title: id.to_owned(),
        created_at: at("2026-03-09T10:00:00.000Z"),
        updated_at: at("2026-03-09T10:00:00.000Z"),
        ..Default::default()
    }
}

pub fn row(thread: EnvironmentThreadShell) -> Row {
    Arc::new(thread)
}

pub fn group(id: &str) -> Option<ThreadGroup> {
    Some(ThreadGroup {
        id: id.to_owned(),
        name: id.to_owned(),
    })
}

pub fn ids(threads: &[Row]) -> Vec<&str> {
    threads.iter().map(|thread| thread.id.as_str()).collect()
}

pub const NOW: &str = "2026-06-20T00:00:00.000Z";

pub fn with(mut value: serde_json::Value, changes: serde_json::Value) -> serde_json::Value {
    for (key, change) in changes.as_object().expect("an object of changes") {
        value[key] = change.clone();
    }
    value
}

pub fn without(mut value: serde_json::Value, key: &str) -> serde_json::Value {
    value.as_object_mut().unwrap().remove(key);
    value
}

pub fn project_json() -> serde_json::Value {
    serde_json::json!({
        "id": "project-v2",
        "title": "Project",
        "workspaceRoot": "/workspace/project",
        "repositoryIdentity": null,
        "defaultModelSelection": null,
        "scripts": [],
        "createdAt": NOW,
        "updatedAt": NOW,
    })
}

pub fn thread_json(id: &str) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "projectId": "project-v2",
        "title": "Thread",
        "providerInstanceId": "codex",
        "modelSelection": { "instanceId": "codex", "model": "gpt-5.4" },
        "runtimeMode": "full-access",
        "interactionMode": "default",
        "branch": null,
        "worktreePath": null,
        "activeProviderThreadId": null,
        "lineage": { "rootThreadId": id, "parentThreadId": null, "relationshipToParent": null },
        "forkedFrom": null,
        "createdBy": "user",
        "creationSource": "web",
        "latestRunId": null,
        "activeRunId": null,
        "status": "idle",
        "pendingRuntimeRequest": null,
        "latestVisibleMessage": null,
        "latestUserMessageAt": null,
        "hasActionableProposedPlan": false,
        "itemCount": 0,
        "visibleItemCount": 0,
        "createdAt": NOW,
        "updatedAt": NOW,
        "archivedAt": null,
        "settledOverride": null,
        "settledAt": null,
        "lastVisitedAt": null,
        "deletedAt": null,
    })
}

pub fn decode_thread(value: &serde_json::Value) -> t3_shell_model::wire::ThreadShell {
    t3_shell_model::wire::ThreadShell::decode(value).expect("a thread shell")
}
