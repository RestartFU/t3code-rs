mod common;

use common::{event, projection_json, with, NOW, THREAD_ID};
use serde_json::{json, Value};
use t3_thread_model::context::derive_pending_requests;
use t3_thread_model::history::{
    apply_history_range_meta, history_gap_seams_by_row, merge_older_history_into_projection,
    merge_older_subagents_into_projection, next_earlier_history_continuation_budget,
    ContinuationBudget, HistoryGap, HistoryGapSeam, HistoryMeta, HistoryPage, WorkPage,
    MAX_AUTO_CONTINUE_HISTORY_BYTES, MAX_AUTO_CONTINUE_HISTORY_ITEMS,
    MAX_AUTO_CONTINUE_HISTORY_PAGES,
};
use t3_thread_model::projection::{
    apply_projection_event, ApplyOptions, ProjectedRow, ThreadProjection,
};

fn row_json(index: i64) -> Value {
    let id = format!("item-{index}");
    json!({
        "position": index,
        "visibility": "local",
        "sourceThreadId": THREAD_ID,
        "sourceItemId": id,
        "item": {
            "id": id,
            "type": "command_execution",
            "threadId": THREAD_ID,
            "runId": null,
            "nodeId": null,
            "providerThreadId": null,
            "providerTurnId": null,
            "nativeItemRef": null,
            "parentItemId": null,
            "ordinal": index + 1,
            "status": "completed",
            "title": format!("Command {index}"),
            "input": format!("cmd-{index}"),
            "output": format!("out-{index}"),
            "exitCode": 0,
            "startedAt": NOW,
            "completedAt": NOW,
            "updatedAt": NOW
        }
    })
}

fn decode_row(value: Value) -> ProjectedRow {
    ProjectedRow::decode(&value).expect("row")
}

fn row(index: i64) -> ProjectedRow {
    decode_row(row_json(index))
}

fn rows(first: i64, last: i64) -> Vec<ProjectedRow> {
    (first..=last).map(row).collect()
}

fn holding(visible: Vec<ProjectedRow>, turn_items: Vec<Value>) -> ThreadProjection {
    let mut projection = ThreadProjection::decode(&projection_json()).unwrap();
    projection.visible_turn_items = visible;
    projection.turn_items = turn_items;
    projection
}

fn merged(projection: &ThreadProjection, older: &[ProjectedRow]) -> ThreadProjection {
    let mut next = projection.clone();
    merge_older_history_into_projection(&mut next, older, None, false);
    next
}

fn source_ids(projection: &ThreadProjection) -> Vec<String> {
    projection
        .visible_turn_items
        .iter()
        .map(|r| r.source_item_id.clone())
        .collect()
}

fn positions(projection: &ThreadProjection) -> Vec<u64> {
    projection
        .visible_turn_items
        .iter()
        .map(|r| r.position)
        .collect()
}

fn seam(id: &str, ordinal: i64) -> HistoryGapSeam {
    HistoryGapSeam {
        seam_item_id: id.to_owned(),
        ordinal,
    }
}

fn grouped(pairs: &[(Option<&str>, &[&str])]) -> Vec<(Option<String>, Vec<String>)> {
    pairs
        .iter()
        .map(|(row, seams)| {
            (
                row.map(str::to_owned),
                seams.iter().map(|s| (*s).to_owned()).collect(),
            )
        })
        .collect()
}

#[test]
fn keeps_each_seam_at_its_canonical_ordinal_when_rendered_rows_fold_or_disappear() {
    let seams: Vec<HistoryGapSeam> = [10, 20, 30]
        .map(|i| seam(&format!("item-{i}"), i + 1))
        .to_vec();
    let row_ids = ["earlier".to_owned(), "folded".to_owned()];
    let ends = [5, 25];
    assert_eq!(
        history_gap_seams_by_row(&seams, &row_ids, |i| Some(ends[i])),
        grouped(&[
            (Some("folded"), &["item-10", "item-20"]),
            (None, &["item-30"])
        ])
    );
}

#[test]
fn places_out_of_order_seams_and_reads_each_rows_end_ordinal_once() {
    let row_ids = ["a".to_owned(), "b".to_owned(), "c".to_owned()];
    let ends = [Some(5), None, Some(25)];
    let seams: Vec<HistoryGapSeam> = [20, 3, 30, 25]
        .map(|o| seam(&format!("seam-{o}"), o))
        .to_vec();
    let read = std::cell::RefCell::new(Vec::new());
    let by_row = history_gap_seams_by_row(&seams, &row_ids, |i| {
        read.borrow_mut().push(row_ids[i].clone());
        ends[i]
    });
    assert_eq!(
        by_row,
        grouped(&[
            (Some("c"), &["seam-20", "seam-25"]),
            (Some("a"), &["seam-3"]),
            (None, &["seam-30"])
        ])
    );
    assert_eq!(*read.borrow(), ["a", "b", "c"]);
}

#[test]
fn fills_activity_around_partial_messages_in_canonical_order_and_preserves_live_edits() {
    let initial = holding(vec![row(4)], vec![row(4).item]);
    let preview = [row(1), row(3)];
    let partial = merged(&initial, &preview);
    let mut updated = row(1);
    updated.item["title"] = json!("newer live title");
    let mut live = partial.clone();
    for entry in &mut live.visible_turn_items {
        if entry.source_item_id == updated.source_item_id {
            *entry = updated.clone();
        }
    }
    for item in &mut live.turn_items {
        if item["id"] == updated.item["id"] {
            *item = updated.item.clone();
        }
    }
    let complete = merged(&live, &rows(0, 3));
    assert_eq!(
        source_ids(&complete),
        ["item-0", "item-1", "item-2", "item-3", "item-4"]
    );
    assert_eq!(complete.visible_turn_items[1].item, updated.item);
    assert_eq!(positions(&complete), [0, 1, 2, 3, 4]);
    let unique: std::collections::HashSet<&Value> =
        complete.turn_items.iter().map(|i| &i["id"]).collect();
    assert_eq!(unique.len(), 5);

    let anchor = with(
        updated.item.clone(),
        json!({ "deferredWork": { "cursor": "work", "itemCount": 4, "lastOrdinal": 5 } }),
    );
    let mut deferred = live.clone();
    for item in &mut deferred.turn_items {
        if item["id"] == anchor["id"] {
            *item = anchor.clone();
        }
    }
    for entry in &mut deferred.visible_turn_items {
        if entry.item["id"] == anchor["id"] {
            entry.item = anchor.clone();
        }
    }
    let work = WorkPage {
        anchor_id: "item-1".into(),
        next_cursor: None,
        deferred_turn: false,
    };
    let mut loaded = deferred.clone();
    merge_older_history_into_projection(&mut loaded, &rows(1, 3), Some(&work), false);
    assert_eq!(
        source_ids(&loaded),
        ["item-1", "item-2", "item-3", "item-4"]
    );
    assert_eq!(
        loaded.visible_turn_items[0].item["title"],
        "newer live title"
    );
    assert!(loaded.visible_turn_items[0]
        .item
        .get("deferredWork")
        .is_none());

    let mut hidden = partial.clone();
    hidden
        .visible_turn_items
        .retain(|entry| entry.source_item_id != preview[0].source_item_id);
    let hidden_complete = merged(&hidden, &rows(0, 3));
    assert_eq!(
        source_ids(&hidden_complete),
        ["item-0", "item-2", "item-3", "item-4"]
    );
}

fn page_json(first: i64, last: i64, detached: bool) -> Value {
    let mut page = json!({
        "snapshotSequence": 1,
        "items": (first..=last).map(row_json).collect::<Vec<_>>(),
        "nextCursor": if first == 0 { Value::Null } else { json!(format!("before-{first}")) },
        "hasMoreHistory": first > 0
    });
    if detached {
        page["detached"] = json!(true);
    }
    page
}

fn gap(cursor: &str, seam_item_id: &str, ordinal: i64, after_ordinal: i64) -> HistoryGap {
    HistoryGap {
        seam: seam(seam_item_id, ordinal),
        after_ordinal,
        cursor: cursor.to_owned(),
    }
}

struct Landing {
    projection: ThreadProjection,
    history: HistoryMeta,
}

impl Landing {
    fn new() -> Self {
        Self {
            projection: holding(rows(90, 99), vec![]),
            history: HistoryMeta {
                history_cursor: Some("before-90".into()),
                has_more_history: true,
                ..HistoryMeta::default()
            },
        }
    }

    fn land(&mut self, page: Value, request_cursor: &str) -> Vec<i64> {
        let page = HistoryPage::decode(&page).unwrap();
        self.history = apply_history_range_meta(
            &self.history,
            &self.projection.visible_turn_items,
            &page,
            request_cursor,
        );
        merge_older_history_into_projection(&mut self.projection, &page.items, None, true);
        self.projection
            .visible_turn_items
            .iter()
            .map(|r| r.ordinal() - 1)
            .collect()
    }
}

#[test]
fn places_pages_beside_gaps_by_ordinal_and_tracks_what_each_leaves_unloaded() {
    let mut landing = Landing::new();
    let expected: Vec<i64> = (10..=19).chain(90..=99).collect();
    assert_eq!(landing.land(page_json(10, 19, true), "before-90"), expected);
    assert_eq!(landing.history.history_cursor.as_deref(), Some("before-10"));
    assert!(landing.history.has_more_history);
    assert_eq!(
        landing.history.gaps,
        Some(vec![gap("before-90", "item-90", 91, 20)])
    );

    landing.land(page_json(50, 59, true), "before-90");
    assert_eq!(
        landing.history.gaps,
        Some(vec![
            gap("before-50", "item-50", 51, 20),
            gap("before-90", "item-90", 91, 60)
        ])
    );

    landing.land(page_json(70, 89, false), "before-90");
    assert_eq!(
        landing.history.gaps,
        Some(vec![
            gap("before-50", "item-50", 51, 20),
            gap("before-70", "item-70", 71, 60)
        ])
    );
    landing.land(page_json(58, 69, false), "before-70");
    assert_eq!(
        landing.history.gaps,
        Some(vec![gap("before-50", "item-50", 51, 20)])
    );

    let filled = landing.land(page_json(5, 49, false), "before-50");
    assert_eq!(filled, (5..=99).collect::<Vec<_>>());
    assert_eq!(landing.history.gaps, None);
    assert_eq!(landing.history.history_cursor.as_deref(), Some("before-5"));
    assert!(landing.history.has_more_history);

    let mut landing = Landing::new();
    let mut request = row_json(2);
    request["item"]["type"] = json!("run_interrupt_request");
    let mut page = page_json(40, 49, true);
    page["items"].as_array_mut().unwrap().insert(0, request);
    landing.land(page, "before-90");
    assert_eq!(landing.history.history_cursor.as_deref(), Some("before-40"));
    assert_eq!(
        landing.history.gaps,
        Some(vec![gap("before-90", "item-90", 91, 50)])
    );
}

#[test]
fn prepends_older_rows_and_dedupes_by_source_identity() {
    let recent = vec![row(2), row(3)];
    let mut visible = recent.clone();
    for (position, entry) in visible.iter_mut().enumerate() {
        entry.position = position as u64;
    }
    let projection = holding(visible, recent.iter().map(|r| r.item.clone()).collect());
    let next = merged(&projection, &rows(0, 2));
    assert_eq!(source_ids(&next), ["item-0", "item-1", "item-2", "item-3"]);
    assert_eq!(positions(&next), [0, 1, 2, 3]);
    let ids: Vec<&Value> = next.turn_items.iter().map(|i| &i["id"]).collect();
    assert_eq!(
        ids,
        [
            &json!("item-2"),
            &json!("item-3"),
            &json!("item-0"),
            &json!("item-1")
        ]
    );
}

#[test]
fn adds_older_subagent_records_and_keeps_the_newer_record_of_one_already_held() {
    let subagent =
        |id: &str, model: &str| json!({ "id": id, "model": model, "status": "completed" });
    let mut projection = holding(vec![], vec![]);
    projection.subagents = vec![subagent("agent-live", "claude-sonnet-live")];
    let unchanged = projection.clone();
    merge_older_subagents_into_projection(
        &mut projection,
        &[
            subagent("agent-old", "claude-haiku-4-5-20251001"),
            subagent("agent-live", "claude-sonnet-stale"),
        ],
    );
    let models: Vec<(&Value, &Value)> = projection
        .subagents
        .iter()
        .map(|a| (&a["id"], &a["model"]))
        .collect();
    assert_eq!(
        models,
        [
            (&json!("agent-old"), &json!("claude-haiku-4-5-20251001")),
            (&json!("agent-live"), &json!("claude-sonnet-live"))
        ]
    );
    let mut empty = unchanged.clone();
    merge_older_subagents_into_projection(&mut empty, &[]);
    assert_eq!(empty, unchanged);
}

#[test]
fn fills_inherited_activity_without_confusing_identical_item_ids_from_different_source_threads() {
    let inherited = |index: i64| {
        let mut row = row(index);
        row.visibility = t3_thread_model::projection::Visibility::Inherited;
        row.source_thread_id = "fork-source".into();
        row
    };
    let local = row(1);
    let mut preview = inherited(1);
    preview.item["title"] = json!("newer inherited title");
    let projection = holding(
        vec![preview.clone(), local.clone()],
        vec![local.item.clone()],
    );
    let next = merged(&projection, &[inherited(0), inherited(1)]);
    let sources: Vec<(String, String)> = next
        .visible_turn_items
        .iter()
        .map(|r| (r.source_thread_id.clone(), r.source_item_id.clone()))
        .collect();
    assert_eq!(
        sources,
        [
            ("fork-source".to_owned(), "item-0".to_owned()),
            ("fork-source".to_owned(), "item-1".to_owned()),
            (THREAD_ID.to_owned(), "item-1".to_owned())
        ]
    );
    assert_eq!(next.visible_turn_items[1].item, preview.item);
    assert_eq!(next.turn_items, vec![local.item]);
    assert_eq!(merged(&next, &[inherited(0), inherited(1)]), next);
}

#[test]
fn retains_merged_older_rows_when_a_live_turn_item_update_arrives() {
    let recent = vec![row(2), row(3)];
    let mut visible = recent.clone();
    for (position, entry) in visible.iter_mut().enumerate() {
        entry.position = position as u64;
    }
    let projection = holding(visible, recent.iter().map(|r| r.item.clone()).collect());
    let mut next = merged(&projection, &rows(0, 1));
    let live_item = with(row(3).item, json!({ "output": "streamed" }));
    apply_projection_event(
        &mut next,
        &event("turn-item.updated", live_item.clone()),
        ApplyOptions::default(),
    );
    assert_eq!(source_ids(&next), ["item-0", "item-1", "item-2", "item-3"]);
    assert_eq!(next.visible_turn_items[3].item, live_item);
}

#[test]
fn keeps_a_pending_question_actionable_when_paging_a_completed_or_rolled_back_run() {
    for status in ["completed", "rolled_back"] {
        let recent = row(5);
        let card = json!({
            "id": "item-question",
            "type": "user_input_request",
            "threadId": THREAD_ID,
            "runId": "question-run",
            "nodeId": "question-node",
            "providerThreadId": null,
            "providerTurnId": null,
            "nativeItemRef": null,
            "parentItemId": null,
            "ordinal": 1,
            "status": "running",
            "title": null,
            "requestId": "request-question",
            "responseMode": "message",
            "questions": [{ "id": "scope", "header": "Scope", "question": "Which scope?", "options": [] }],
            "startedAt": NOW,
            "completedAt": null,
            "updatedAt": NOW
        });
        let base = projection_json();
        let mut cold_open = ThreadProjection::decode(&with(
            base.clone(),
            json!({
                "runs": [{
                    "id": "question-run",
                    "threadId": THREAD_ID,
                    "ordinal": 1,
                    "providerInstanceId": base["thread"]["providerInstanceId"],
                    "modelSelection": base["thread"]["modelSelection"],
                    "providerThreadId": null,
                    "userMessageId": "question-message",
                    "rootNodeId": "question-node",
                    "activeAttemptId": null,
                    "status": status,
                    "requestedAt": NOW,
                    "startedAt": NOW,
                    "completedAt": NOW,
                    "checkpointId": null,
                    "contextHandoffId": null
                }],
                "runtimeRequests": [{
                    "id": "request-question",
                    "nodeId": "question-node",
                    "providerTurnId": null,
                    "nativeRequestRef": null,
                    "kind": "user_input",
                    "status": "pending",
                    "responseCapability": { "type": "message" },
                    "createdAt": NOW,
                    "resolvedAt": null
                }],
                "turnItems": [card, recent.item],
            }),
        ))
        .unwrap();
        let mut recent_row = recent.clone();
        recent_row.position = 0;
        cold_open.visible_turn_items = vec![recent_row];

        let mut ran = row(1);
        ran.item["runId"] = json!("question-run");
        let mut first = row(0);
        first.position = 0;
        let card_row = decode_row(json!({
            "position": 1,
            "visibility": "local",
            "sourceThreadId": THREAD_ID,
            "sourceItemId": "item-question",
            "item": card
        }));
        let next = merged(&cold_open, &[first, ran, card_row]);
        let expected: &[&str] = if status == "rolled_back" {
            &["item-0", "item-5"]
        } else {
            &["item-0", "item-1", "item-question", "item-5"]
        };
        assert_eq!(source_ids(&next), expected, "{status}");
        assert!(next.turn_items.contains(&card));
        let pending = derive_pending_requests(&next).1;
        assert_eq!(pending, derive_pending_requests(&cold_open).1);
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].request_id, "request-question");
        assert!(pending[0].dismissible);
        assert_eq!(
            pending[0].questions,
            vec![
                json!({ "id": "scope", "header": "Scope", "question": "Which scope?", "options": [], "multiSelect": false })
            ]
        );
    }
}

fn budget_page(items: Vec<Value>, patch: Value) -> HistoryPage {
    HistoryPage::decode(&with(
        json!({ "items": items, "hasMoreHistory": true }),
        patch,
    ))
    .unwrap()
}

#[test]
fn keeps_paging_across_notifications_and_agent_turns_when_has_earlier_user_message_is_set_within_bounds(
) {
    let notification = {
        let mut value = row_json(1);
        let item = value["item"].as_object_mut().unwrap();
        item.insert("type".into(), json!("notification"));
        item.insert("source".into(), json!({ "kind": "monitor" }));
        item.insert("outcome".into(), json!("completed"));
        item.insert("summary".into(), json!("Checks finished"));
        value
    };
    let earlier = json!({ "hasEarlierUserMessage": true });
    let page = budget_page(vec![notification.clone()], earlier.clone());
    let budget = |pages, items, bytes| ContinuationBudget {
        pages,
        items,
        bytes,
    };
    let encoded = ProjectedRow::decode(&notification).unwrap().to_json();
    assert_eq!(
        next_earlier_history_continuation_budget(&page, ContinuationBudget::default()),
        Some(budget(
            1,
            1,
            serde_json::to_string(&[encoded]).unwrap().len() as u64
        ))
    );
    let next = |b| next_earlier_history_continuation_budget(&page, b);
    assert!(next(budget(MAX_AUTO_CONTINUE_HISTORY_PAGES - 2, 1, 1)).is_some());
    assert!(next(budget(MAX_AUTO_CONTINUE_HISTORY_PAGES - 1, 1, 1)).is_none());
    assert!(next(budget(1, MAX_AUTO_CONTINUE_HISTORY_ITEMS - 2, 1)).is_some());
    assert!(next(budget(1, MAX_AUTO_CONTINUE_HISTORY_ITEMS - 1, 1)).is_none());
    assert!(next(budget(1, 1, MAX_AUTO_CONTINUE_HISTORY_BYTES - 1)).is_none());

    let empty = ContinuationBudget::default();
    assert!(next_earlier_history_continuation_budget(
        &budget_page(vec![notification], json!({})),
        empty
    )
    .is_none());
    assert!(next_earlier_history_continuation_budget(
        &budget_page(vec![row_json(1)], json!({})),
        empty
    )
    .is_some());
    assert!(next_earlier_history_continuation_budget(
        &budget_page(
            vec![row_json(1)],
            json!({ "detached": true, "hasEarlierUserMessage": true })
        ),
        empty
    )
    .is_none());
    assert!(next_earlier_history_continuation_budget(
        &budget_page(
            vec![row_json(1)],
            json!({ "hasMoreHistory": false, "hasEarlierUserMessage": true })
        ),
        empty
    )
    .is_none());
}
