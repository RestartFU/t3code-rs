mod common;

use common::{project_json, thread_json, with};
use serde_json::{json, Value};
use t3_shell_model::store::{ApplyOutcome, ShellStatus, ShellStore};
use t3_shell_model::wire::ShellSnapshot;

fn snapshot_item(sequence: u64, threads: &[Value]) -> Value {
    json!({
        "kind": "snapshot",
        "snapshot": {
            "schemaVersion": 1,
            "snapshotSequence": sequence,
            "projects": [project_json()],
            "threads": threads,
            "archivedThreads": [],
        },
    })
}

fn synchronized(through: Option<u64>) -> Value {
    match through {
        None => json!({ "kind": "synchronized" }),
        Some(through) => json!({ "kind": "synchronized", "throughSequence": through }),
    }
}

fn patched(sequence: u64, thread_id: &str, patch: Value) -> Value {
    json!({
        "kind": "thread.patched",
        "sequence": sequence,
        "location": "active",
        "threadId": thread_id,
        "patch": patch,
    })
}

fn removed(sequence: u64, thread_id: &str) -> Value {
    json!({
        "kind": "thread.removed",
        "sequence": sequence,
        "location": "active",
        "threadId": thread_id,
    })
}

fn titles(store: &ShellStore) -> Vec<&str> {
    store
        .threads()
        .iter()
        .map(|thread| thread.title.as_str())
        .collect()
}

#[test]
fn goes_live_after_a_snapshot_and_its_completion_marker() {
    let mut store = ShellStore::new();
    assert_eq!(store.status(), ShellStatus::Empty);
    store.begin_subscription(None);
    assert_eq!(
        store.apply(&snapshot_item(3, &[thread_json("a")])).unwrap(),
        ApplyOutcome::Applied
    );
    assert_eq!(store.status(), ShellStatus::Synchronizing);
    assert_eq!(store.generation(), 1);
    store.apply(&synchronized(None)).unwrap();
    assert!(store.is_live());
    assert_eq!(store.sequence(), Some(3));

    store
        .apply_items(&[
            patched(4, "a", json!({ "title": "Renamed", "branch": "main" })),
            json!({
                "kind": "thread.updated",
                "sequence": 5,
                "location": "active",
                "thread": with(thread_json("b"), json!({ "title": "Second" })),
            }),
        ])
        .unwrap();
    assert_eq!(titles(&store), ["Renamed", "Second"]);
    assert_eq!(store.threads()[0].branch.as_deref(), Some("main"));
    assert_eq!(store.sequence(), Some(5));
}

#[test]
fn a_resumed_subscription_takes_the_completion_cursor_until_a_snapshot_arrives() {
    let cached = ShellSnapshot::decode(&snapshot_item(3, &[thread_json("a")])["snapshot"]).unwrap();
    let mut store = ShellStore::from_cache(cached.clone());
    assert_eq!(store.status(), ShellStatus::Cached);
    store.begin_subscription(Some(3));
    store
        .apply_items(&[
            patched(4, "a", json!({ "itemCount": 2 })),
            synchronized(Some(6)),
        ])
        .unwrap();
    assert!(store.is_live());
    assert_eq!(store.sequence(), Some(6));
    assert_eq!(store.threads()[0].item_count, 2);

    let mut fresh = ShellStore::from_cache(cached);
    fresh.begin_subscription(Some(3));
    fresh
        .apply_items(&[snapshot_item(4, &[thread_json("a")]), synchronized(Some(9))])
        .unwrap();
    assert_eq!(fresh.sequence(), Some(4));
}

#[test]
fn tracks_removals_for_the_current_generation_only() {
    let mut store = ShellStore::new();
    store.begin_subscription(None);
    store
        .apply_items(&[
            snapshot_item(1, &[thread_json("a"), thread_json("b")]),
            synchronized(None),
            removed(2, "a"),
        ])
        .unwrap();
    assert_eq!(store.removed_at().get("a"), Some(&2));
    assert_eq!(store.threads().len(), 1);

    store.begin_subscription(None);
    store.apply(&snapshot_item(5, &[thread_json("b")])).unwrap();
    assert!(store.removed_at().is_empty());
    assert_eq!(store.generation(), 2);
}

#[test]
fn asks_for_a_snapshot_when_the_stream_cannot_continue() {
    let mut store = ShellStore::new();
    store.begin_subscription(None);
    store
        .apply_items(&[snapshot_item(1, &[thread_json("a")]), synchronized(None)])
        .unwrap();
    assert_eq!(
        store
            .apply(&patched(2, "missing", json!({ "title": "Ghost" })))
            .unwrap(),
        ApplyOutcome::SnapshotRequired
    );
    assert_eq!(store.sequence(), Some(1));
    assert_eq!(
        store
            .apply(&json!({ "kind": "snapshot-required" }))
            .unwrap(),
        ApplyOutcome::SnapshotRequired
    );

    let mut empty = ShellStore::new();
    empty.begin_subscription(None);
    assert_eq!(
        empty.apply(&synchronized(None)).unwrap(),
        ApplyOutcome::SnapshotRequired
    );
}

#[test]
fn rejects_the_compact_wire_form_without_applying_anything() {
    let mut store = ShellStore::new();
    store.begin_subscription(None);
    let mut compact = snapshot_item(1, &[thread_json("a")]);
    compact["compactShell"] = json!(true);
    assert!(store
        .apply_items(&[snapshot_item(1, &[thread_json("a")]), compact])
        .is_err());
    assert!(store.snapshot().is_none());
}

#[test]
fn keeps_unported_fields_through_patches() {
    let mut store = ShellStore::new();
    store.begin_subscription(None);
    let thread = with(thread_json("a"), json!({ "futureField": { "kept": true } }));
    store
        .apply_items(&[
            snapshot_item(1, &[thread]),
            synchronized(None),
            patched(2, "a", json!({ "title": "Renamed", "branch": null })),
        ])
        .unwrap();
    let raw = &store.threads()[0].raw;
    assert_eq!(raw["futureField"], json!({ "kept": true }));
    assert_eq!(raw["title"], json!("Renamed"));
    assert_eq!(store.threads()[0].branch, None);
}
