mod common;

use common::{projection_json, snapshot_item, stream_event, with, NOW, THREAD_ID};
use serde_json::{json, Value};
use t3_thread_model::history::HistoryPage;
use t3_thread_model::store::{
    apply_thread_history_page, apply_thread_stream_item, ThreadStreamItem, ThreadStreamState,
};
use t3_thread_model::{ApplyOutcome, ThreadStatus, ThreadStore};

const LATER: &str = "2026-06-20T00:00:01.000Z";
const MESSAGE_ID: &str = "msg-stream-delta";
const ITEM_ID: &str = "item-stream-delta";
const RUN_ID: &str = "run-stream-delta";

fn streaming_projection(text: &str, streaming: bool) -> Value {
    let item = json!({
        "id": ITEM_ID,
        "type": "assistant_message",
        "threadId": THREAD_ID,
        "runId": RUN_ID,
        "nodeId": null,
        "providerThreadId": null,
        "providerTurnId": null,
        "nativeItemRef": null,
        "parentItemId": null,
        "ordinal": 1,
        "status": if streaming { "running" } else { "completed" },
        "title": null,
        "startedAt": NOW,
        "completedAt": if streaming { Value::Null } else { json!(LATER) },
        "updatedAt": NOW,
        "messageId": MESSAGE_ID,
        "text": text,
        "streaming": streaming
    });
    with(
        projection_json(),
        json!({
            "messages": [{
                "id": MESSAGE_ID,
                "threadId": THREAD_ID,
                "runId": RUN_ID,
                "nodeId": null,
                "role": "assistant",
                "text": text,
                "attachments": [],
                "streaming": streaming,
                "createdBy": "agent",
                "creationSource": "provider",
                "createdAt": NOW,
                "updatedAt": NOW
            }],
            "turnItems": [item],
            "visibleTurnItems": [{
                "position": 0,
                "visibility": "local",
                "sourceThreadId": THREAD_ID,
                "sourceItemId": ITEM_ID,
                "item": item
            }]
        }),
    )
}

fn delta(sequence: u64, offset: u64, chunk: &str) -> Value {
    json!({
        "kind": "text-delta",
        "sequence": sequence,
        "target": "message",
        "id": MESSAGE_ID,
        "mirrorItemId": ITEM_ID,
        "offset": offset,
        "chunk": chunk,
        "occurredAt": LATER
    })
}

fn decode(value: Value) -> ThreadStreamItem {
    ThreadStreamItem::decode(&value).expect("stream item")
}

fn message_text(store: &ThreadStore) -> String {
    store.projection().unwrap().messages[0]["text"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
fn applies_matching_text_deltas_and_leaves_state_intact_on_mismatch() {
    let mut state = ThreadStreamState::default();
    apply_thread_stream_item(
        &mut state,
        &decode(snapshot_item(10, streaming_projection("Hel", true))),
    );
    apply_thread_stream_item(&mut state, &decode(delta(11, 3, "lo")));
    assert_eq!(state.sequence, 11);
    let projection = state.projection.as_ref().unwrap();
    assert_eq!(projection.messages[0]["text"], "Hello");
    assert_eq!(projection.turn_items[0]["text"], "Hello");

    let updated = state.clone();
    apply_thread_stream_item(&mut state, &decode(delta(12, 99, "!")));
    assert_eq!(state, updated);
}

#[test]
fn restores_pruned_messages_via_apply_thread_history_page_without_overwriting_live_records() {
    let mut snapshot = snapshot_item(10, streaming_projection("Live final", false));
    snapshot["historyCursor"] = json!("cursor-1");
    snapshot["hasMoreHistory"] = json!(true);
    let mut state = ThreadStreamState::default();
    apply_thread_stream_item(&mut state, &decode(snapshot));

    let earlier = json!({
        "id": "item-earlier",
        "type": "assistant_message",
        "threadId": THREAD_ID,
        "runId": RUN_ID,
        "nodeId": null,
        "providerThreadId": null,
        "providerTurnId": null,
        "nativeItemRef": null,
        "parentItemId": null,
        "ordinal": 0,
        "status": "completed",
        "title": null,
        "startedAt": NOW,
        "completedAt": NOW,
        "updatedAt": NOW,
        "messageId": "msg-earlier",
        "text": "Earlier pruned reply",
        "streaming": false
    });
    let duplicate = with(
        earlier.clone(),
        json!({ "id": ITEM_ID, "ordinal": 1, "messageId": MESSAGE_ID, "text": "Stale page copy" }),
    );
    let row = |item: &Value, position: u64| json!({ "position": position, "visibility": "local", "sourceThreadId": THREAD_ID, "sourceItemId": item["id"], "item": item });
    let page = HistoryPage::decode(&json!({
        "snapshotSequence": 10,
        "items": [row(&earlier, 0), row(&duplicate, 1)],
        "nextCursor": null,
        "hasMoreHistory": false
    }))
    .unwrap();
    apply_thread_history_page(&mut state, "cursor-1", &page);
    let messages: Vec<(&Value, &Value)> = state
        .projection
        .as_ref()
        .unwrap()
        .messages
        .iter()
        .map(|m| (&m["id"], &m["text"]))
        .collect();
    assert_eq!(
        messages,
        [
            (&json!("msg-earlier"), &json!("Earlier pruned reply")),
            (&json!(MESSAGE_ID), &json!("Live final"))
        ]
    );
    assert_eq!(state.history_cursor, None);
}

fn cached_store() -> ThreadStore {
    let mut store = ThreadStore::new();
    let input = store.subscribe_input(THREAD_ID);
    assert!(input.get("afterSequence").is_none());
    store
        .apply(&snapshot_item(10, streaming_projection("Hel", true)))
        .unwrap();
    store.apply(&json!({ "kind": "synchronized" })).unwrap();
    assert!(store.is_live());
    store
}

#[test]
fn opts_into_text_deltas_and_forces_a_snapshot_resync_on_offset_mismatch() {
    let mut store = cached_store();
    let input = store.subscribe_input(THREAD_ID);
    assert_eq!(input["threadId"], THREAD_ID);
    assert_eq!(input["afterSequence"], 10);
    assert_eq!(input["acceptTextDeltas"], true);
    assert_eq!(input["requestCompletionMarker"], true);
    assert_eq!(store.status(), ThreadStatus::Synchronizing);

    store.apply(&json!({ "kind": "synchronized" })).unwrap();
    assert_eq!(
        store.apply(&delta(11, 3, "lo")).unwrap(),
        ApplyOutcome::Applied
    );
    assert!(store.is_live());
    assert_eq!(store.sequence(), 11);
    assert_eq!(message_text(&store), "Hello");
    assert_eq!(store.projection().unwrap().turn_items[0]["text"], "Hello");

    assert_eq!(
        store.apply(&delta(12, 99, "CORRUPT")).unwrap(),
        ApplyOutcome::SnapshotRequired
    );
    let input = store.subscribe_input(THREAD_ID);
    assert_eq!(input["acceptTextDeltas"], true);
    assert!(input.get("afterSequence").is_none());
    assert_eq!(message_text(&store), "Hello");
    assert_eq!(store.sequence(), 11);
    assert!(!store.is_live());

    store
        .apply(&snapshot_item(
            15,
            streaming_projection("Hello recovered!", false),
        ))
        .unwrap();
    assert!(!store.is_live());
    store.apply(&json!({ "kind": "synchronized" })).unwrap();
    assert!(store.is_live());
    assert_eq!(store.sequence(), 15);
    assert_eq!(message_text(&store), "Hello recovered!");
    let item = &store.projection().unwrap().turn_items[0];
    assert_eq!(item["text"], "Hello recovered!");
    assert_eq!(item["streaming"], false);
    assert_eq!(item["status"], "completed");
}

#[test]
fn falls_back_to_non_delta_subscriptions_on_repeated_delta_mismatches() {
    let mut store = cached_store();
    let first = store.subscribe_input(THREAD_ID);
    assert_eq!(first["afterSequence"], 10);
    assert_eq!(first["acceptTextDeltas"], true);
    assert_eq!(
        store.apply(&delta(11, 99, "CORRUPT")).unwrap(),
        ApplyOutcome::SnapshotRequired
    );

    let second = store.subscribe_input(THREAD_ID);
    assert_eq!(second["acceptTextDeltas"], true);
    assert!(second.get("afterSequence").is_none());
    store
        .apply(&snapshot_item(12, streaming_projection("Hel", true)))
        .unwrap();
    assert_eq!(
        store.apply(&delta(13, 99, "CORRUPT")).unwrap(),
        ApplyOutcome::SnapshotRequired
    );

    let third = store.subscribe_input(THREAD_ID);
    assert!(third.get("afterSequence").is_none());
    assert!(third.get("acceptTextDeltas").is_none());
    store
        .apply(&snapshot_item(
            16,
            streaming_projection("Hello fallback!", false),
        ))
        .unwrap();
    store.apply(&json!({ "kind": "synchronized" })).unwrap();
    assert!(store.is_live());
    assert_eq!(message_text(&store), "Hello fallback!");
    assert!(store
        .subscribe_input(THREAD_ID)
        .get("acceptTextDeltas")
        .is_none());
}

#[test]
fn subscribe_input_requests_every_optional_snapshot_shape() {
    let mut store = ThreadStore::new();
    assert_eq!(
        store.subscribe_input(THREAD_ID),
        json!({
            "threadId": THREAD_ID,
            "requestCompletionMarker": true,
            "acceptBoundedSnapshot": true,
            "acceptPrunedOffWindowMessages": true,
            "acceptDedupedBodies": true,
            "acceptTextDeltas": true
        })
    );
}

#[test]
fn events_apply_in_order_and_ignore_replays() {
    let mut store = cached_store();
    store.subscribe_input(THREAD_ID);
    let finished = with(
        streaming_projection("Hello", false)["turnItems"][0].clone(),
        json!({ "text": "Done" }),
    );
    assert_eq!(
        store
            .apply(&stream_event(11, "turn-item.updated", finished.clone()))
            .unwrap(),
        ApplyOutcome::Applied
    );
    assert_eq!(store.status(), ThreadStatus::Synchronizing);
    assert_eq!(
        store
            .apply(&stream_event(
                11,
                "turn-item.updated",
                with(finished, json!({ "text": "Replay" }))
            ))
            .unwrap(),
        ApplyOutcome::Unchanged
    );
    assert_eq!(store.projection().unwrap().turn_items[0]["text"], "Done");
    store.apply(&json!({ "kind": "synchronized" })).unwrap();
    assert!(store.is_live());
}

#[test]
fn unknown_events_and_turn_item_types_only_advance_the_sequence() {
    assert!(matches!(
        decode(stream_event(11, "thread.future-feature", json!({}))),
        ThreadStreamItem::UnknownEvent { sequence: 11, .. }
    ));
    let future_item = with(
        streaming_projection("Hel", true)["turnItems"][0].clone(),
        json!({ "type": "future_item" }),
    );
    assert!(matches!(
        decode(stream_event(12, "turn-item.updated", future_item.clone())),
        ThreadStreamItem::UnknownEvent { sequence: 12, .. }
    ));
    let mut store = cached_store();
    let before = store.projection().cloned();
    assert_eq!(
        store
            .apply(&stream_event(12, "turn-item.updated", future_item))
            .unwrap(),
        ApplyOutcome::Unchanged
    );
    assert_eq!(store.sequence(), 12);
    assert_eq!(store.projection().cloned(), before);
}

#[test]
fn thread_deleted_clears_the_thread_and_ignores_later_events() {
    let mut store = cached_store();
    assert_eq!(
        store
            .apply(&stream_event(
                11,
                "thread.deleted",
                json!({ "threadId": THREAD_ID, "deletedAt": NOW })
            ))
            .unwrap(),
        ApplyOutcome::Deleted
    );
    assert_eq!(store.status(), ThreadStatus::Deleted);
    assert!(store.projection().is_none());
    assert_eq!(
        store.apply(&delta(12, 3, "lo")).unwrap(),
        ApplyOutcome::Unchanged
    );
    assert_eq!(store.sequence(), 12);
}

#[test]
fn apply_items_stops_at_the_first_item_that_needs_a_snapshot() {
    let mut store = cached_store();
    let outcome = store
        .apply_items(&[delta(11, 3, "lo"), delta(12, 99, "x"), delta(13, 5, "!")])
        .unwrap();
    assert_eq!(outcome, ApplyOutcome::SnapshotRequired);
    assert_eq!(message_text(&store), "Hello");
    assert!(store
        .apply_items(&[delta(14, 5, "!"), json!({ "kind": "bogus" })])
        .is_err());
    assert_eq!(message_text(&store), "Hello");
}

fn history_store() -> ThreadStore {
    let newer = common::user_message_item("newer", 1);
    let mut snapshot = snapshot_item(
        20,
        with(
            projection_json(),
            json!({
                "turnItems": [newer],
                "visibleTurnItems": [common::row(newer.clone())]
            }),
        ),
    );
    snapshot["historyCursor"] = json!("cursor-older");
    snapshot["hasMoreHistory"] = json!(true);
    snapshot["latestLocalTurnOrdinal"] = json!(1);
    let mut store = ThreadStore::new();
    store.subscribe_input(THREAD_ID);
    store.apply(&snapshot).unwrap();
    store.apply(&json!({ "kind": "synchronized" })).unwrap();
    store
}

#[test]
fn loads_earlier_history_pages_from_the_held_cursor() {
    let mut store = history_store();
    assert!(store.history().has_more_history);
    assert_eq!(
        store.history_page_query(),
        Some(json!({ "cursor": "cursor-older", "dedupeBodies": "1" }))
    );
    store.begin_history_load();
    assert!(store.history().loading);

    let page = json!({
        "snapshotSequence": 20,
        "items": [common::row(common::user_message_item("older", 0))],
        "nextCursor": null,
        "hasMoreHistory": false
    });
    assert!(!store.apply_history_page("cursor-stale", &page).unwrap());
    assert!(store.apply_history_page("cursor-older", &page).unwrap());
    let ids: Vec<&Value> = store
        .projection()
        .unwrap()
        .visible_turn_items
        .iter()
        .map(|r| &r.item["id"])
        .collect();
    assert_eq!(ids, [&json!("older"), &json!("newer")]);
    assert!(!store.history().loading);
    assert!(!store.history().has_more_history);
    assert_eq!(store.history_page_query(), None);
}

#[test]
fn a_failed_history_load_keeps_the_cursor_for_a_retry() {
    let mut store = history_store();
    store.begin_history_load();
    store.fail_history_load("cursor-older", "offline");
    assert!(!store.history().loading);
    assert_eq!(store.history().error.as_deref(), Some("offline"));
    assert!(store.history_page_query().is_some());
}

#[test]
fn a_new_snapshot_replaces_the_history_cursor() {
    let mut store = history_store();
    let generation = store.generation();
    store.apply(&snapshot_item(30, projection_json())).unwrap();
    assert!(store.generation() > generation);
    assert_eq!(store.history_page_query(), None);
    assert!(!store
        .apply_history_page(
            "cursor-older",
            &json!({ "snapshotSequence": 20, "items": [], "nextCursor": null, "hasMoreHistory": false })
        )
        .unwrap());
}

#[test]
fn partial_timeline_events_raise_the_latest_local_turn_ordinal() {
    let mut store = history_store();
    let next = common::user_message_item("next", 2);
    store
        .apply(&stream_event(21, "turn-item.updated", next))
        .unwrap();
    assert_eq!(store.history().latest_local_turn_ordinal, Some(2));
}
