mod common;

use common::{merge, with};
use serde_json::{json, Value};
use t3_thread_model::projection::{
    apply_projection_event, apply_text_delta, ApplyOptions, ThreadProjection,
};

const NOW: &str = "2026-06-20T00:00:00.000Z";
const THREAD: &str = "thread-reducer";
const RUN: &str = "run-reducer";

fn run() -> Value {
    json!({
        "id": RUN,
        "threadId": THREAD,
        "ordinal": 1,
        "providerInstanceId": "codex",
        "modelSelection": { "instanceId": "codex", "model": "gpt-5.4" },
        "providerThreadId": null,
        "userMessageId": "message-reducer",
        "rootNodeId": null,
        "activeAttemptId": null,
        "status": "completed",
        "requestedAt": NOW,
        "startedAt": NOW,
        "completedAt": NOW,
        "checkpointId": null,
        "contextHandoffId": null
    })
}

fn command_item(id: &str, output: &str, ordinal: i64) -> Value {
    json!({
        "id": id,
        "threadId": THREAD,
        "runId": RUN,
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
        "type": "command_execution",
        "input": "pwd",
        "output": output,
        "exitCode": 0
    })
}

fn empty_json() -> Value {
    let mut value = common::projection_json();
    value["thread"]["id"] = json!(THREAD);
    value["thread"]["projectId"] = json!("project-reducer");
    value["thread"]["title"] = json!("Reducer");
    value["thread"]["lineage"]["rootThreadId"] = json!(THREAD);
    value
}

fn projection(patch: Value) -> ThreadProjection {
    let mut value = empty_json();
    merge(&mut value, patch);
    ThreadProjection::decode(&value).expect("projection")
}

fn local_row(item: &Value, position: u64) -> Value {
    json!({
        "position": position,
        "visibility": "local",
        "sourceThreadId": THREAD,
        "sourceItemId": item["id"],
        "item": item
    })
}

fn event(event_type: &str, payload: Value) -> Value {
    json!({
        "id": format!("event-{event_type}"),
        "type": event_type,
        "threadId": THREAD,
        "occurredAt": NOW,
        "payload": payload
    })
}

fn apply(projection: &mut ThreadProjection, event: &Value) -> bool {
    apply_projection_event(projection, event, ApplyOptions::default())
}

fn visible_ids(projection: &ThreadProjection) -> Vec<String> {
    projection
        .visible_turn_items
        .iter()
        .map(|row| row.item["id"].as_str().unwrap().to_owned())
        .collect()
}

fn link(number: u64) -> Value {
    json!({
        "host": "github.com",
        "repository": "pingdotgg/t3code",
        "number": number,
        "url": format!("https://github.com/pingdotgg/t3code/pull/{number}"),
        "source": "manual",
        "linkedAt": NOW,
        "snapshot": null,
        "stack": null
    })
}

#[test]
fn streamed_replacement_keeps_other_rows_and_positions() {
    let items: Vec<Value> = (0..100)
        .map(|i| command_item(&format!("item-{i}"), "before", i))
        .collect();
    let mut projection = window_of(vec![run()], &items);
    let first = projection.visible_turn_items[0].clone();
    let payload = command_item("item-99", "after", 99);
    apply(
        &mut projection,
        &event("turn-item.updated", payload.clone()),
    );
    let last = projection.visible_turn_items.last().unwrap();
    assert_eq!(last.item, payload);
    assert_eq!(last.position, 99);
    assert_eq!(projection.visible_turn_items[0], first);
    assert_eq!(projection.visible_turn_items.len(), 100);
}

#[test]
fn applies_a_compact_pr_sync_without_replacing_other_links_or_thread_metadata() {
    let mut thread = empty_json()["thread"].clone();
    thread["pullRequests"] = json!([link(1), link(2)]);
    let mut projection = projection(json!({ "thread": thread }));
    let updated = with(link(2), json!({ "source": "agent" }));
    let mut sync = event("thread.pull-request-link-updated", updated.clone());
    sync["occurredAt"] = json!("2026-06-20T01:00:00.000Z");
    assert!(apply(&mut projection, &sync));
    let mut expected = thread.clone();
    expected["pullRequests"] = json!([link(1), updated]);
    assert_eq!(projection.thread, expected);
    assert_eq!(projection.updated_at, NOW);
}

#[test]
fn keeps_the_threads_activity_time_on_pull_request_synced() {
    let mut projection = projection(json!({}));
    let mut sync = event("thread.pull-request-synced", empty_json()["thread"].clone());
    sync["occurredAt"] = json!("2026-06-20T01:00:00.000Z");
    apply(&mut projection, &sync);
    assert_eq!(projection.updated_at, NOW);
}

#[test]
fn keeps_the_threads_activity_time_when_recovery_ends_leftover_work() {
    let mut projection = projection(json!({}));
    let item = with(
        command_item("item-stale", "done", 1),
        json!({ "status": "cancelled" }),
    );
    let mut cleanup = event("turn-item.updated", item.clone());
    cleanup["cleanup"] = json!(true);
    cleanup["occurredAt"] = json!("2026-06-20T01:00:00.000Z");
    assert!(apply(&mut projection, &cleanup));
    assert_eq!(projection.turn_items, vec![item]);
    assert_eq!(projection.updated_at, NOW);
}

#[test]
fn applies_thread_lifecycle_payloads_instead_of_leaving_stale_metadata() {
    let archived_at = "2026-06-20T01:00:00.000Z";
    let mut projection = projection(json!({}));
    let mut archive = event(
        "thread.archived",
        with(
            empty_json()["thread"].clone(),
            json!({ "archivedAt": archived_at, "updatedAt": archived_at }),
        ),
    );
    archive["occurredAt"] = json!(archived_at);
    assert!(apply(&mut projection, &archive));
    assert_eq!(projection.thread["archivedAt"], json!(archived_at));
    assert_eq!(projection.updated_at, archived_at);
}

#[test]
fn replaces_only_the_updated_visible_item_and_retains_its_deferred_work_cursor() {
    let deferred = json!({ "cursor": "remaining-work", "itemCount": 100, "lastOrdinal": 101 });
    let first = with(
        command_item("item-first", "first", 1),
        json!({ "deferredWork": deferred }),
    );
    let second = command_item("item-second", "second", 1);
    let mut projection = projection(json!({
        "runs": [run()],
        "turnItems": [first, second],
        "visibleTurnItems": [local_row(&first, 0), local_row(&second, 1)],
    }));
    let second_row = projection.visible_turn_items[1].clone();
    let updated = command_item("item-first", "streamed output", 1);
    assert!(apply(
        &mut projection,
        &event("turn-item.updated", updated.clone())
    ));
    assert_eq!(
        projection.visible_turn_items[0].item["deferredWork"],
        deferred
    );
    assert_eq!(
        projection.visible_turn_items[0].item,
        with(updated, json!({ "deferredWork": deferred }))
    );
    assert_eq!(projection.visible_turn_items[1], second_row);
}

#[test]
fn inserts_live_turn_items_by_authoritative_ordinal() {
    let queued = command_item("item-queued-future", "queued", 300);
    let active = command_item("item-active-assistant", "done", 201);
    let mut projection = projection(json!({
        "runs": [run()],
        "turnItems": [queued],
        "visibleTurnItems": [local_row(&queued, 0)],
    }));
    apply(&mut projection, &event("turn-item.updated", active));
    assert_eq!(
        visible_ids(&projection),
        ["item-active-assistant", "item-queued-future"]
    );
    let positions: Vec<u64> = projection
        .visible_turn_items
        .iter()
        .map(|r| r.position)
        .collect();
    assert_eq!(positions, [0, 1]);
}

#[test]
fn moves_an_updated_item_to_its_new_ordinal_and_renumbers_the_rows_it_passes() {
    let inherited = with(
        command_item("item-inherited", "parent", 0),
        json!({ "threadId": "parent" }),
    );
    let items = [
        command_item("item-a", "a", 1),
        command_item("item-b", "b", 2),
        command_item("item-c", "c", 2),
    ];
    let mut rows = vec![json!({
        "position": 0,
        "visibility": "inherited",
        "sourceThreadId": "parent",
        "sourceItemId": "item-inherited",
        "item": inherited
    })];
    rows.extend(
        items
            .iter()
            .enumerate()
            .map(|(i, item)| local_row(item, i as u64 + 1)),
    );
    let mut projection =
        projection(json!({ "runs": [run()], "turnItems": items, "visibleTurnItems": rows }));
    let inherited_row = projection.visible_turn_items[0].clone();
    let moved = command_item("item-a", "moved", 2);
    apply(&mut projection, &event("turn-item.updated", moved.clone()));
    let order = |p: &ThreadProjection| -> Vec<(String, u64)> {
        p.visible_turn_items
            .iter()
            .map(|r| (r.item["id"].as_str().unwrap().to_owned(), r.position))
            .collect()
    };
    assert_eq!(
        order(&projection),
        [
            ("item-inherited".to_owned(), 0),
            ("item-a".to_owned(), 1),
            ("item-b".to_owned(), 2),
            ("item-c".to_owned(), 3)
        ]
    );
    assert_eq!(projection.visible_turn_items[0], inherited_row);
    assert_eq!(projection.visible_turn_items[1].item, moved);
    let turn_ids: Vec<&str> = projection
        .turn_items
        .iter()
        .map(|i| i["id"].as_str().unwrap())
        .collect();
    assert_eq!(turn_ids, ["item-a", "item-b", "item-c"]);

    let later = command_item("item-a", "later", 3);
    apply(&mut projection, &event("turn-item.updated", later.clone()));
    assert_eq!(
        order(&projection),
        [
            ("item-inherited".to_owned(), 0),
            ("item-b".to_owned(), 1),
            ("item-c".to_owned(), 2),
            ("item-a".to_owned(), 3)
        ]
    );
    assert_eq!(projection.turn_items[0], later);
}

fn run_item(id: &str, run_id: &str, ordinal: i64) -> Value {
    with(command_item(id, id, ordinal), json!({ "runId": run_id }))
}

fn window_of(runs: Vec<Value>, items: &[Value]) -> ThreadProjection {
    let rows: Vec<Value> = items
        .iter()
        .enumerate()
        .map(|(i, item)| local_row(item, i as u64))
        .collect();
    projection(json!({ "runs": runs, "turnItems": items, "visibleTurnItems": rows }))
}

fn partial(latest: i64) -> ApplyOptions {
    ApplyOptions {
        partial_timeline: true,
        latest_local_turn_ordinal: Some(latest),
    }
}

#[test]
fn partial_timeline_shows_a_queued_run_that_starts_after_a_newer_steer_raised_the_watermark() {
    let queued_run = with(
        run(),
        json!({ "id": "run-queued", "ordinal": 2, "status": "queued" }),
    );
    let steer_run = with(
        run(),
        json!({ "id": "run-steer", "ordinal": 3, "status": "completed" }),
    );
    let steer_items = [
        run_item("item-steer-user", "run-steer", 3_000_001),
        run_item("item-steer-reply", "run-steer", 3_000_002),
    ];
    let mut projection = window_of(vec![run(), queued_run.clone(), steer_run], &steer_items);
    let mut latest = 3_000_002;
    let queued_user = run_item("item-queued-user", "run-queued", 2_000_001);
    let queued_reply = run_item("item-queued-reply", "run-queued", 2_000_002);
    for event in [
        event("turn-item.updated", queued_user),
        event(
            "run.updated",
            with(queued_run.clone(), json!({ "status": "running" })),
        ),
        event("turn-item.updated", queued_reply),
        event(
            "run.updated",
            with(queued_run, json!({ "status": "completed" })),
        ),
    ] {
        apply_projection_event(&mut projection, &event, partial(latest));
        if event["type"] == "turn-item.updated" {
            latest = latest.max(event["payload"]["ordinal"].as_i64().unwrap());
        }
    }
    assert_eq!(
        visible_ids(&projection),
        [
            "item-queued-user",
            "item-queued-reply",
            "item-steer-user",
            "item-steer-reply"
        ]
    );
    assert!(projection
        .turn_items
        .iter()
        .any(|i| i["id"] == "item-queued-reply"));
}

#[test]
fn partial_timeline_keeps_a_running_runs_item_when_the_window_starts_after_its_earlier_items() {
    let running_run = with(
        run(),
        json!({ "id": "run-queued", "ordinal": 2, "status": "running" }),
    );
    let steer_run = with(run(), json!({ "id": "run-steer", "ordinal": 3 }));
    let steer_items = [
        run_item("item-steer-user", "run-steer", 3_000_001),
        run_item("item-steer-reply", "run-steer", 3_000_002),
    ];
    let mut projection = window_of(vec![run(), running_run, steer_run], &steer_items);
    let reply = run_item("item-running-reply", "run-queued", 2_000_003);
    apply_projection_event(
        &mut projection,
        &event("turn-item.updated", reply),
        partial(3_000_002),
    );
    assert_eq!(
        visible_ids(&projection),
        ["item-running-reply", "item-steer-user", "item-steer-reply"]
    );
}

#[test]
fn partial_timeline_keeps_or_drops_an_item_that_arrives_below_the_watermark() {
    for (item_run, kept) in [("run-steer", true), (RUN, false)] {
        let steer_run = with(run(), json!({ "id": "run-steer", "ordinal": 3 }));
        let first = run_item("item-first", "run-steer", 3_000_001);
        let later = run_item("item-later", "run-steer", 3_000_003);
        let late = run_item("item-late", item_run, 3_000_002);
        let mut projection = window_of(vec![run(), steer_run], &[first, later]);
        let before = projection.clone();
        let changed = apply_projection_event(
            &mut projection,
            &event("turn-item.updated", late),
            partial(3_000_003),
        );
        if kept {
            assert_eq!(
                visible_ids(&projection),
                ["item-first", "item-late", "item-later"]
            );
        } else {
            assert!(!changed);
            assert_eq!(projection, before);
        }
    }
}

#[test]
fn hides_a_steer_that_fell_back_to_the_queue_until_its_run_starts() {
    let queued_run = with(
        run(),
        json!({ "id": "run-requeued-steer", "ordinal": 2, "status": "queued", "startedAt": null }),
    );
    let reply = command_item("item-reply", "reply", 102);
    let steer = json!({
        "id": "item-steer",
        "threadId": THREAD,
        "runId": RUN,
        "nodeId": null,
        "providerThreadId": null,
        "providerTurnId": null,
        "nativeItemRef": null,
        "parentItemId": null,
        "ordinal": 101,
        "status": "completed",
        "title": null,
        "startedAt": NOW,
        "completedAt": NOW,
        "updatedAt": NOW,
        "type": "user_message",
        "messageId": "message-steer",
        "inputIntent": "steer",
        "text": "steer",
        "attachments": [],
        "createdBy": "user",
        "creationSource": "web"
    });
    let apply_all = |projection: &ThreadProjection, events: &[Value], options: ApplyOptions| {
        let mut next = projection.clone();
        for event in events {
            apply_projection_event(&mut next, event, options);
        }
        next
    };
    let accepted = apply_all(
        &projection(json!({})),
        &[
            event("run.updated", with(run(), json!({ "status": "running" }))),
            event("turn-item.updated", steer.clone()),
            event("turn-item.updated", reply.clone()),
        ],
        ApplyOptions::default(),
    );
    assert_eq!(visible_ids(&accepted), ["item-steer", "item-reply"]);

    let queued_steer = event(
        "turn-item.updated",
        with(
            steer.clone(),
            json!({
                "runId": "run-requeued-steer",
                "inputIntent": "queued_turn",
                "status": "pending",
                "startedAt": null,
                "completedAt": null
            }),
        ),
    );
    let requeued = apply_all(
        &accepted,
        &[event("run.updated", queued_run.clone()), queued_steer],
        ApplyOptions::default(),
    );
    assert_eq!(visible_ids(&requeued), ["item-reply"]);

    let starting = event(
        "run.updated",
        with(queued_run.clone(), json!({ "status": "starting" })),
    );
    let dispatched = event(
        "turn-item.updated",
        with(
            steer.clone(),
            json!({ "runId": "run-requeued-steer", "inputIntent": "queued_turn" }),
        ),
    );
    assert_eq!(
        visible_ids(&apply_all(
            &requeued,
            &[dispatched.clone(), starting.clone()],
            ApplyOptions::default()
        )),
        ["item-steer", "item-reply"]
    );
    assert_eq!(
        visible_ids(&apply_all(
            &requeued,
            &[starting, dispatched],
            ApplyOptions::default()
        )),
        ["item-steer", "item-reply"]
    );
    let cancelled = event(
        "run.updated",
        with(queued_run.clone(), json!({ "status": "cancelled" })),
    );
    assert_eq!(
        visible_ids(&apply_all(&requeued, &[cancelled], ApplyOptions::default())),
        ["item-reply"]
    );

    let mut bounded = requeued.clone();
    bounded.turn_items.retain(|item| item["id"] != "item-steer");
    let options = partial(102);
    let failed = event(
        "run.updated",
        with(queued_run, json!({ "status": "failed" })),
    );
    let failed_steer = event(
        "turn-item.updated",
        with(
            steer,
            json!({ "runId": "run-requeued-steer", "inputIntent": "queued_turn", "status": "failed", "startedAt": null }),
        ),
    );
    let retained = apply_all(&bounded, &[failed_steer], options);
    assert_eq!(visible_ids(&retained), ["item-reply"]);
    assert_eq!(
        visible_ids(&apply_all(
            &retained,
            std::slice::from_ref(&failed),
            options
        )),
        ["item-steer", "item-reply"]
    );
    assert_eq!(
        visible_ids(&apply_all(&bounded, &[failed], options)),
        ["item-reply"]
    );
}

#[test]
fn removes_only_hidden_local_items_while_preserving_inherited_rows() {
    let inherited = command_item("item-inherited", "done", 1);
    let local = command_item("item-local", "done", 1);
    let inherited_row = json!({
        "position": 0,
        "visibility": "inherited",
        "sourceThreadId": "thread-source",
        "sourceItemId": "item-inherited",
        "item": inherited
    });
    let mut projection = projection(json!({
        "runs": [run()],
        "turnItems": [local],
        "visibleTurnItems": [inherited_row, local_row(&local, 1)],
    }));
    let expected = projection.visible_turn_items[0].clone();
    apply(
        &mut projection,
        &event(
            "run.updated",
            with(run(), json!({ "status": "rolled_back" })),
        ),
    );
    assert_eq!(projection.visible_turn_items, vec![expected]);
}

#[test]
fn restores_deduped_bodies_from_the_records_it_already_holds_also_in_a_partial_timeline() {
    let reply = with(
        command_item("item-reply", "", 400),
        json!({ "type": "assistant_message", "messageId": "message-deduped", "text": "the full reply", "streaming": false }),
    );
    let reply_clean = reply;
    let subagent = json!({
        "id": "node-deduped",
        "threadId": THREAD,
        "runId": RUN,
        "parentNodeId": "node-root",
        "origin": "app_owned",
        "createdBy": "agent",
        "driver": "codex",
        "providerInstanceId": "codex",
        "providerThreadId": null,
        "childThreadId": null,
        "nativeTaskRef": null,
        "prompt": "the task brief",
        "title": null,
        "model": null,
        "status": "running",
        "result": null,
        "startedAt": NOW,
        "completedAt": null,
        "updatedAt": NOW
    });
    let base = projection(json!({
        "runs": [run()],
        "messages": [{
            "id": "message-deduped",
            "threadId": THREAD,
            "runId": RUN,
            "nodeId": null,
            "role": "assistant",
            "text": "the full reply",
            "attachments": [],
            "streaming": false,
            "createdBy": "agent",
            "creationSource": "provider",
            "createdAt": NOW,
            "updatedAt": NOW
        }],
        "subagents": [subagent],
    }));
    for options in [ApplyOptions::default(), partial(300)] {
        let mut next = base.clone();
        let omitted = with(
            reply_clean.clone(),
            json!({ "text": "", "textOmitted": true }),
        );
        apply_projection_event(&mut next, &event("turn-item.updated", omitted), options);
        assert_eq!(next.turn_items, vec![reply_clean.clone()]);
        let items: Vec<Value> = next
            .visible_turn_items
            .iter()
            .map(|r| r.item.clone())
            .collect();
        assert_eq!(items, vec![reply_clean.clone()]);
    }
    let mut progressed = base.clone();
    apply(
        &mut progressed,
        &event(
            "subagent.updated",
            with(
                subagent.clone(),
                json!({ "prompt": "", "promptOmitted": true, "progress": "step 2" }),
            ),
        ),
    );
    assert_eq!(
        progressed.subagents,
        vec![with(subagent, json!({ "progress": "step 2" }))]
    );
}

fn provider_thread(id: &str, patch: Value) -> Value {
    with(
        json!({
            "id": id,
            "driver": "codex",
            "providerInstanceId": "codex",
            "providerSessionId": null,
            "appThreadId": THREAD,
            "ownerNodeId": null,
            "nativeThreadRef": null,
            "nativeConversationHeadRef": null,
            "status": "active",
            "firstRunOrdinal": 1,
            "lastRunOrdinal": 1,
            "handoffIds": [],
            "forkedFrom": null,
            "createdAt": NOW,
            "updatedAt": NOW
        }),
        patch,
    )
}

#[test]
fn provider_thread_updated_moves_the_threads_active_provider_thread_to_the_new_one() {
    let mut projection = projection(json!({}));
    apply(
        &mut projection,
        &event(
            "provider-thread.updated",
            provider_thread("provider-thread-previous", json!({})),
        ),
    );
    assert_eq!(
        projection.thread["activeProviderThreadId"],
        "provider-thread-previous"
    );
    apply(
        &mut projection,
        &event(
            "provider-thread.updated",
            provider_thread("provider-thread-next", json!({})),
        ),
    );
    assert_eq!(
        projection.thread["activeProviderThreadId"],
        "provider-thread-next"
    );
}

#[test]
fn provider_thread_updated_keeps_the_active_provider_thread_for_queued_placeholders_and_other_threads(
) {
    let mut queued = projection(json!({}));
    apply(
        &mut queued,
        &event(
            "provider-thread.updated",
            provider_thread(
                "provider-thread-queued",
                json!({ "status": "not_loaded", "firstRunOrdinal": null, "providerSessionId": null }),
            ),
        ),
    );
    assert_eq!(queued.thread["activeProviderThreadId"], Value::Null);
    let mut foreign = projection(json!({}));
    apply(
        &mut foreign,
        &event(
            "provider-thread.updated",
            provider_thread(
                "provider-thread-foreign",
                json!({ "appThreadId": "other-thread" }),
            ),
        ),
    );
    assert_eq!(foreign.thread["activeProviderThreadId"], Value::Null);
    let ids: Vec<&Value> = foreign.provider_threads.iter().map(|t| &t["id"]).collect();
    assert_eq!(ids, [&json!("provider-thread-foreign")]);
}

const LATER: &str = "2026-06-20T00:00:01.000Z";
const LATER_STILL: &str = "2026-06-20T00:00:02.000Z";

fn delta_base() -> (ThreadProjection, Value) {
    let message = json!({
        "id": "msg-delta",
        "threadId": THREAD,
        "runId": RUN,
        "nodeId": null,
        "role": "assistant",
        "text": "Hel",
        "attachments": [],
        "streaming": true,
        "createdBy": "agent",
        "creationSource": "provider",
        "createdAt": NOW,
        "updatedAt": NOW
    });
    let item = |id: &str, item_type: &str, ordinal: i64, extra: Value| {
        with(
            json!({
                "id": id,
                "type": item_type,
                "threadId": THREAD,
                "runId": RUN,
                "nodeId": null,
                "providerThreadId": null,
                "providerTurnId": null,
                "nativeItemRef": null,
                "parentItemId": null,
                "ordinal": ordinal,
                "status": "running",
                "title": null,
                "startedAt": NOW,
                "completedAt": null,
                "updatedAt": NOW
            }),
            extra,
        )
    };
    let reply = item(
        "item-reply-delta",
        "assistant_message",
        1,
        json!({ "messageId": "msg-delta", "text": "Hel", "streaming": true }),
    );
    let reasoning = item(
        "item-reasoning-delta",
        "reasoning",
        2,
        json!({ "text": "Think", "streaming": true, "deferredWork": { "cursor": "work-1", "itemCount": 5, "lastOrdinal": 2 } }),
    );
    let plan_item = item(
        "item-plan-delta",
        "proposed_plan",
        3,
        json!({ "nodeId": "node-plan", "planId": "plan-delta", "markdown": "# Plan", "streaming": true }),
    );
    let plan = json!({
        "id": "plan-delta",
        "threadId": THREAD,
        "runId": RUN,
        "nodeId": "node-plan",
        "status": "draft",
        "kind": "proposed_plan",
        "markdown": "# Plan"
    });
    let items = [reply.clone(), reasoning.clone(), plan_item.clone()];
    let projection = projection(json!({
        "runs": [with(run(), json!({ "status": "running", "completedAt": null }))],
        "messages": [message],
        "plans": [plan],
        "turnItems": items,
        "visibleTurnItems": items.iter().enumerate().map(|(i, item)| local_row(item, i as u64)).collect::<Vec<_>>(),
    }));
    (projection, reasoning)
}

fn delta(
    target: &str,
    id: &str,
    offset: u64,
    chunk: &str,
    occurred_at: &str,
    extra: Value,
) -> Value {
    with(
        json!({ "kind": "text-delta", "sequence": 10, "target": target, "id": id, "offset": offset, "chunk": chunk, "occurredAt": occurred_at }),
        extra,
    )
}

fn assert_fields(value: &Value, expected: Value) {
    for (key, expected) in expected.as_object().unwrap() {
        assert_eq!(&value[key], expected, "field {key}");
    }
}

#[test]
fn text_delta_applies_fused_message_and_reply_deltas_and_completes_on_done() {
    let (base, _) = delta_base();
    let mid = apply_text_delta(
        &base,
        &delta("message", "msg-delta", 3, "lo", LATER, json!({ "mirrorItemId": "item-reply-delta", "updatedAt": NOW, "mirrorUpdatedAt": LATER })),
        ApplyOptions::default(),
    )
    .expect("applies");
    assert_eq!(mid.updated_at, LATER);
    assert_fields(
        &mid.messages[0],
        json!({ "text": "Hello", "streaming": true, "updatedAt": NOW }),
    );
    assert_fields(
        &mid.turn_items[0],
        json!({ "text": "Hello", "streaming": true, "status": "running", "completedAt": null, "updatedAt": LATER }),
    );
    assert_eq!(mid.visible_turn_items[0].item, mid.turn_items[0]);

    let finished = apply_text_delta(
        &mid,
        &delta(
            "message",
            "msg-delta",
            5,
            "!",
            LATER_STILL,
            json!({ "mirrorItemId": "item-reply-delta", "done": true }),
        ),
        ApplyOptions::default(),
    )
    .expect("applies");
    assert_fields(
        &finished.messages[0],
        json!({ "text": "Hello!", "streaming": false, "updatedAt": LATER_STILL }),
    );
    assert_fields(
        &finished.turn_items[0],
        json!({ "text": "Hello!", "streaming": false, "status": "completed", "completedAt": LATER_STILL, "updatedAt": LATER_STILL }),
    );
}

#[test]
fn text_delta_applies_reasoning_deltas_retaining_deferred_work_and_fused_plan_deltas() {
    let (base, reasoning) = delta_base();
    let after_reasoning = apply_text_delta(
        &base,
        &delta(
            "turn-item",
            "item-reasoning-delta",
            5,
            "ing...",
            LATER,
            json!({ "done": true }),
        ),
        ApplyOptions::default(),
    )
    .expect("applies");
    assert_fields(
        &after_reasoning.turn_items[1],
        json!({ "text": "Thinking...", "streaming": false, "status": "completed", "completedAt": LATER, "deferredWork": reasoning["deferredWork"] }),
    );
    let after_plan = apply_text_delta(
        &after_reasoning,
        &delta(
            "plan",
            "plan-delta",
            6,
            "\n1. Ship",
            LATER_STILL,
            json!({ "mirrorItemId": "item-plan-delta" }),
        ),
        ApplyOptions::default(),
    )
    .expect("applies");
    assert_eq!(after_plan.plans[0]["markdown"], "# Plan\n1. Ship");
    assert_fields(
        &after_plan.turn_items[2],
        json!({ "markdown": "# Plan\n1. Ship", "updatedAt": LATER_STILL }),
    );
}

#[test]
fn text_delta_returns_none_when_base_record_offset_type_or_link_mismatches() {
    let (base, reasoning) = delta_base();
    let none = |projection: &ThreadProjection, delta: Value| {
        apply_text_delta(projection, &delta, ApplyOptions::default()).is_none()
    };
    assert!(none(
        &base,
        delta("message", "msg-delta", 99, "!", LATER, json!({}))
    ));
    assert!(none(
        &base,
        delta("turn-item", "missing", 0, "!", LATER, json!({}))
    ));

    let three_char = with(reasoning, json!({ "text": "Thi" }));
    let mut wrong_mirror = base.clone();
    wrong_mirror.turn_items[1] = three_char.clone();
    wrong_mirror.visible_turn_items[1].item = three_char;
    assert!(none(
        &wrong_mirror,
        delta(
            "message",
            "msg-delta",
            3,
            "!",
            LATER,
            json!({ "mirrorItemId": "item-reasoning-delta" })
        )
    ));

    let mut finished = base.clone();
    finished.messages[0]["streaming"] = json!(false);
    assert!(none(
        &finished,
        delta("message", "msg-delta", 3, "!", LATER, json!({}))
    ));
    assert_eq!(base.messages[0]["text"], "Hel");
}

#[test]
fn text_delta_offsets_count_utf16_code_units() {
    let (mut base, _) = delta_base();
    base.messages[0]["text"] = json!("é😀");
    base.turn_items[0]["text"] = json!("é😀");
    base.visible_turn_items[0].item["text"] = json!("é😀");
    let next = apply_text_delta(
        &base,
        &delta(
            "message",
            "msg-delta",
            3,
            "!",
            LATER,
            json!({ "mirrorItemId": "item-reply-delta" }),
        ),
        ApplyOptions::default(),
    )
    .expect("utf-16 offset");
    assert_eq!(next.messages[0]["text"], "é😀!");
}

#[test]
fn preserves_pending_background_task_native_item_ref_and_retained_messages_across_live_updates() {
    let (base, _) = delta_base();
    let bg_cmd = json!({
        "id": "item-bg-cmd-live",
        "threadId": THREAD,
        "runId": "run-bg-live",
        "nodeId": null,
        "providerThreadId": null,
        "providerTurnId": null,
        "nativeItemRef": { "driver": "claudeAgent", "nativeId": "bg_task_1", "strength": "strong" },
        "parentItemId": null,
        "ordinal": 1,
        "status": "running",
        "title": "tail -f server.log",
        "type": "command_execution",
        "input": "tail -f server.log",
        "startedAt": NOW,
        "completedAt": null,
        "updatedAt": NOW
    });
    let message = |id: &str, run_id: &str, text: &str, streaming: bool| {
        json!({
            "id": id, "threadId": THREAD, "runId": run_id, "nodeId": null, "role": "assistant",
            "text": text, "attachments": [], "streaming": streaming, "createdBy": "agent",
            "creationSource": "provider", "createdAt": NOW, "updatedAt": NOW
        })
    };
    let streaming_item = json!({
        "id": "item-stream-live",
        "threadId": THREAD,
        "runId": "run-active-live",
        "nodeId": null,
        "providerThreadId": null,
        "providerTurnId": null,
        "nativeItemRef": null,
        "parentItemId": null,
        "ordinal": 2,
        "status": "running",
        "title": null,
        "type": "assistant_message",
        "messageId": "msg-stream-live",
        "text": "Working",
        "streaming": true,
        "startedAt": NOW,
        "completedAt": null,
        "updatedAt": NOW
    });
    let mut value = base.to_json();
    merge(
        &mut value,
        json!({
            "providerThreads": [provider_thread("pt-bg-live", json!({
                "driver": "claudeAgent",
                "lastRunOrdinal": 2,
                "pendingBackgroundTasks": [{ "kind": "command", "taskId": "bg_task_1", "runId": "run-bg-live" }],
                "contextUsage": null,
                "nativeMetadata": null,
                "goal": null
            }))],
            "messages": [
                message("msg-bg-live", "run-bg-live", "Background task started", false),
                message("msg-stream-live", "run-active-live", "Working", true)
            ],
            "turnItems": [bg_cmd, streaming_item],
            "visibleTurnItems": [local_row(&bg_cmd, 0), local_row(&streaming_item, 1)],
        }),
    );
    let mut projection = ThreadProjection::decode(&value).unwrap();
    let options = partial(2);
    let settled = with(
        bg_cmd.clone(),
        json!({ "status": "completed", "exitCode": 0, "completedAt": NOW }),
    );
    apply_projection_event(
        &mut projection,
        &event("turn-item.updated", settled),
        options,
    );
    let native_id = |p: &ThreadProjection| {
        p.turn_items
            .iter()
            .find(|i| i["id"] == "item-bg-cmd-live")
            .unwrap()["nativeItemRef"]["nativeId"]
            .clone()
    };
    assert_eq!(native_id(&projection), "bg_task_1");
    let message_ids: Vec<&Value> = projection.messages.iter().map(|m| &m["id"]).collect();
    assert_eq!(
        message_ids,
        [&json!("msg-bg-live"), &json!("msg-stream-live")]
    );

    let after = apply_text_delta(
        &projection,
        &delta(
            "message",
            "msg-stream-live",
            7,
            " on it",
            NOW,
            json!({ "mirrorItemId": "item-stream-live", "done": true }),
        ),
        options,
    )
    .expect("applies");
    let texts: Vec<(&Value, &Value)> = after
        .messages
        .iter()
        .map(|m| (&m["id"], &m["text"]))
        .collect();
    assert_eq!(
        texts,
        [
            (&json!("msg-bg-live"), &json!("Background task started")),
            (&json!("msg-stream-live"), &json!("Working on it"))
        ]
    );
    assert_eq!(native_id(&after), "bg_task_1");
}

#[test]
fn compacted_reasoning_live_settle_keeps_streamed_text_only_when_the_preview_agrees() {
    let streamed = format!(
        "**Old heading**\n\n{}",
        "Full live reasoning trace streamed to an open row. ".repeat(10)
    );
    for (preview, expected) in [
        (
            "**Old heading**\nFull live reasoning trace…",
            streamed.as_str(),
        ),
        (
            "**Correct heading**\nFull live reasoning trace…",
            "**Correct heading**\nFull live reasoning trace…",
        ),
    ] {
        let streaming = json!({
            "id": "reasoning-live-settle",
            "threadId": THREAD,
            "runId": RUN,
            "nodeId": null,
            "providerThreadId": null,
            "providerTurnId": null,
            "nativeItemRef": null,
            "parentItemId": null,
            "ordinal": 10,
            "status": "running",
            "title": null,
            "startedAt": NOW,
            "completedAt": null,
            "updatedAt": NOW,
            "type": "reasoning",
            "text": streamed,
            "streaming": true
        });
        let settled = with(
            streaming.clone(),
            json!({ "status": "completed", "completedAt": NOW, "text": preview, "textOmitted": true, "streaming": false }),
        );
        let mut projection = projection(json!({}));
        apply(&mut projection, &event("turn-item.updated", streaming));
        apply(&mut projection, &event("turn-item.updated", settled));
        let item = projection
            .turn_items
            .iter()
            .find(|i| i["id"] == "reasoning-live-settle")
            .unwrap();
        assert_fields(
            item,
            json!({ "type": "reasoning", "status": "completed", "text": expected, "textOmitted": true, "streaming": false }),
        );
    }
}
