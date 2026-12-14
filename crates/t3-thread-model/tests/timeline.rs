mod common;

use std::collections::HashSet;

use common::{projection_json, with};
use serde_json::{json, Value};
use t3_thread_model::entries::{
    derive_timeline_entries, ChatMessage, Role, TimelineEntry, TimelineEntryKind, Tone,
    ToolLifecycleStatus, WorkLogEntry,
};
use t3_thread_model::folds::LatestRun;
use t3_thread_model::presentation::ToolCallVisibility;
use t3_thread_model::projection::{ProjectedRow, ThreadProjection};
use t3_thread_model::rows::{derive_messages_timeline_rows, working_row_label, TimelineRowsInput};
use t3_thread_model::tools::{format_duration, format_working_duration_label};
use t3_thread_model::{derive_thread_view, RowContent, TimelineRow, TimelineUiState};

fn at(second: u32) -> String {
    format!("2026-01-01T00:00:{second:02}Z")
}

fn message(id: &str, role: Role, second: u32, run_id: Option<&str>) -> TimelineEntry {
    TimelineEntry {
        id: id.to_owned(),
        created_at: at(second),
        kind: TimelineEntryKind::Message {
            message: ChatMessage {
                id: id.to_owned(),
                role,
                text: id.to_owned(),
                attachments: vec![],
                run_id: run_id.map(str::to_owned),
                streaming: false,
                created_by: None,
                creation_source: None,
                created_at: at(second),
                updated_at: at(second),
                input_intent: None,
                context: None,
                scheduled_task_id: None,
                sender_thread_id: None,
                idle_compaction: None,
            },
            projected: None,
        },
        attempt: None,
        history_ordinal: None,
    }
}

fn with_message(mut entry: TimelineEntry, edit: impl FnOnce(&mut ChatMessage)) -> TimelineEntry {
    if let TimelineEntryKind::Message { message, .. } = &mut entry.kind {
        edit(message);
    }
    entry
}

fn work_entry(id: &str, second: u32, run_id: &str, label: &str) -> WorkLogEntry {
    WorkLogEntry {
        id: id.to_owned(),
        created_at: at(second),
        run_id: Some(run_id.to_owned()),
        label: label.to_owned(),
        detail: None,
        command: None,
        changed_files: None,
        tone: Tone::Tool,
        tool_title: None,
        item_type: None,
        tool_lifecycle_status: None,
        source_activity_kind: None,
        question_answer: None,
        tool_data: None,
        tool_source: None,
        tool_icon: None,
        viewed_image_path: None,
        item: None,
        projected: None,
    }
}

fn work(entry_id: &str, entry: WorkLogEntry) -> TimelineEntry {
    TimelineEntry {
        id: entry_id.to_owned(),
        created_at: entry.created_at.clone(),
        kind: TimelineEntryKind::Work(entry),
        attempt: None,
        history_ordinal: None,
    }
}

fn running(run_id: &str) -> LatestRun {
    LatestRun {
        run_id: run_id.to_owned(),
        status: "running".to_owned(),
        requested_at: None,
        started_at: Some(at(0)),
        completed_at: None,
        turn_ended: false,
    }
}

fn input(entries: Vec<TimelineEntry>) -> TimelineRowsInput {
    TimelineRowsInput {
        timeline_entries: entries,
        now_ms: common::ms("2026-01-01T00:00:30Z"),
        ..TimelineRowsInput::default()
    }
}

fn working(entries: Vec<TimelineEntry>, run_id: &str) -> TimelineRowsInput {
    TimelineRowsInput {
        latest_run: Some(running(run_id)),
        is_working: true,
        active_turn_started_at: Some(at(0)),
        ..input(entries)
    }
}

fn ids(rows: &[TimelineRow]) -> Vec<&str> {
    rows.iter().map(|row| row.id.as_str()).collect()
}

fn kinds(rows: &[TimelineRow]) -> Vec<&'static str> {
    rows.iter().map(TimelineRow::kind).collect()
}

fn set(values: &[&str]) -> HashSet<String> {
    values.iter().map(|v| (*v).to_owned()).collect()
}

fn entry_ids(entries: &[WorkLogEntry]) -> Vec<&str> {
    entries.iter().map(|e| e.id.as_str()).collect()
}

#[test]
fn does_not_show_thinking_once_the_provider_turn_has_ended_or_its_reply_is_streaming() {
    let user = message("user-entry", Role::User, 0, Some("turn-1"));
    let base = working(vec![user.clone()], "turn-1");
    assert_eq!(
        derive_messages_timeline_rows(&base).last().unwrap().kind(),
        "thinking"
    );

    let mut ended = base.clone();
    ended.latest_run.as_mut().unwrap().turn_ended = true;
    assert!(!kinds(&derive_messages_timeline_rows(&ended)).contains(&"thinking"));

    let reply = with_message(
        message("assistant-entry", Role::Assistant, 5, Some("turn-1")),
        |m| {
            m.text = "Here is the first paragraph of the answer".into();
            m.updated_at = at(6);
            m.streaming = true;
        },
    );
    let streaming = TimelineRowsInput {
        timeline_entries: vec![user, reply],
        ..base
    };
    let rows = derive_messages_timeline_rows(&streaming);
    assert_eq!(rows.last().unwrap().id, "assistant-entry");
    assert!(!kinds(&rows).contains(&"thinking"));
}

#[test]
fn keeps_an_actually_running_tool_in_the_shared_activity_row() {
    let mut running_command = work_entry("running-command", 5, "turn-1", "Running rg");
    running_command.command = Some("rg toolCall".into());
    running_command.item_type = Some("command_execution".into());
    running_command.tool_lifecycle_status = Some(ToolLifecycleStatus::InProgress);
    let mut edit = work_entry("completed-edit", 6, "turn-1", "Edited files");
    edit.item_type = Some("file_change".into());
    edit.changed_files = Some(vec!["src/one.ts".into(), "src/two.ts".into()]);
    edit.tool_lifecycle_status = Some(ToolLifecycleStatus::Completed);
    let mut command = work_entry("completed-command", 7, "turn-1", "Ran tests");
    command.command = Some("vp test run".into());
    command.item_type = Some("command_execution".into());
    command.tool_lifecycle_status = Some(ToolLifecycleStatus::Completed);
    let rows = derive_messages_timeline_rows(&working(
        vec![
            work("running-command-entry", running_command),
            work("completed-edit-entry", edit),
            work("completed-command-entry", command),
        ],
        "turn-1",
    ));
    assert_eq!(kinds(&rows), ["working", "work-live"]);
    let RowContent::WorkLive {
        entry,
        entries,
        active,
        ..
    } = &rows[1].content
    else {
        panic!("work-live row");
    };
    assert_eq!(entry.id, "running-command");
    assert!(*active);
    assert_eq!(
        entry_ids(entries),
        ["running-command", "completed-edit", "completed-command"]
    );
}

#[test]
fn reuses_one_activity_row_for_initial_thinking_and_the_latest_tool() {
    let derive = |status: Option<ToolLifecycleStatus>, expanded: &[&str]| {
        let entries = status
            .map(|status| {
                let label = if status == ToolLifecycleStatus::InProgress {
                    "Running rg"
                } else {
                    "Ran rg"
                };
                let mut entry = work_entry("latest-command", 5, "turn-1", label);
                entry.command = Some("rg toolCall".into());
                entry.item_type = Some("command_execution".into());
                entry.tool_lifecycle_status = Some(status);
                if status == ToolLifecycleStatus::InProgress {
                    entry.detail = Some("exit code 1".into());
                }
                vec![work("latest-command-entry", entry)]
            })
            .unwrap_or_default();
        derive_messages_timeline_rows(&TimelineRowsInput {
            expanded_work_group_ids: set(expanded),
            ..working(entries, "turn-1")
        })
    };
    let activity = |rows: &[TimelineRow]| -> Vec<TimelineRow> {
        rows.iter()
            .filter(|row| row.id == "live-activity-row")
            .cloned()
            .collect()
    };
    let initial = derive(None, &[]);
    let in_progress = derive(Some(ToolLifecycleStatus::InProgress), &[]);
    let completed = derive(Some(ToolLifecycleStatus::Completed), &[]);
    let failed = derive(Some(ToolLifecycleStatus::Failed), &[]);
    let declined = derive(Some(ToolLifecycleStatus::Declined), &[]);
    for rows in [&initial, &in_progress, &completed, &failed, &declined] {
        assert_eq!(activity(rows).len(), 1);
    }
    assert_eq!(activity(&initial)[0].kind(), "thinking");
    for rows in [&in_progress, &completed] {
        assert!(matches!(
            activity(rows)[0].content,
            RowContent::WorkLive { active: true, .. }
        ));
    }
    assert!(!kinds(&failed).contains(&"work-live"));
    let last = failed.last().unwrap();
    assert_eq!(
        (last.kind(), last.id.as_str()),
        ("thinking", "live-activity-row")
    );
    let RowContent::Thinking {
        group_id: Some(group_id),
        ..
    } = &last.content
    else {
        panic!("thinking row with a group");
    };
    let expanded = derive(Some(ToolLifecycleStatus::Failed), &[group_id]);
    let tail = &expanded[expanded.len() - 2..];
    assert!(matches!(
        tail[0].content,
        RowContent::Thinking { expanded: true, .. }
    ));
    assert_eq!(tail[0].id, "live-activity-row");
    let RowContent::Work {
        entries,
        is_expanded_tool_group: true,
        ..
    } = &tail[1].content
    else {
        panic!("expanded tool group");
    };
    assert_eq!(entry_ids(entries), ["latest-command"]);
    assert!(declined
        .iter()
        .any(|row| matches!(row.content, RowContent::WorkLive { active: false, .. })));
    let last = declined.last().unwrap();
    assert_eq!(
        (last.kind(), last.id.as_str()),
        ("thinking", "live-activity-row")
    );
}

fn worked_for_entries() -> Vec<TimelineEntry> {
    let user = with_message(message("user-entry", Role::User, 0, None), |m| {
        m.text = "Build it".into()
    });
    let thought = with_message(
        message(
            "assistant-thought-entry",
            Role::Assistant,
            5,
            Some("turn-1"),
        ),
        |m| {
            m.text = "Looking around first.".into();
            m.updated_at = at(6);
        },
    );
    let command = work(
        "work-entry-1",
        work_entry("work-1", 8, "turn-1", "Ran command"),
    );
    let mut recovered = work_entry(
        "provider-recovered",
        9,
        "turn-1",
        "Provider recovered (2/5 retries)",
    );
    recovered.tone = Tone::Info;
    recovered.item_type = Some("error".into());
    recovered.tool_lifecycle_status = Some(ToolLifecycleStatus::Completed);
    let created = TimelineEntry {
        id: "thread-created-entry".into(),
        created_at: at(10),
        kind: TimelineEntryKind::Event(ProjectedRow::local(json!({
            "id": "thread-created",
            "type": "thread_created",
            "ordinal": 10
        }))),
        attempt: None,
        history_ordinal: None,
    };
    let last = with_message(
        message("assistant-final-entry", Role::Assistant, 20, Some("turn-1")),
        |m| {
            m.text = "Done".into();
            m.updated_at = at(22);
        },
    );
    vec![
        user,
        thought,
        command,
        work("provider-recovered-entry", recovered),
        created,
        last,
    ]
}

#[test]
fn folds_settled_turn_commentary_and_work_behind_a_worked_for_row() {
    let collapsed = derive_messages_timeline_rows(&input(worked_for_entries()));
    let fold = collapsed
        .iter()
        .find(|row| row.kind() == "turn-fold")
        .unwrap();
    let RowContent::TurnFold {
        run_id,
        label,
        expanded,
        ..
    } = &fold.content
    else {
        unreachable!()
    };
    assert_eq!(
        (run_id.as_str(), label.as_str(), *expanded),
        ("turn-1", "Worked for 22s", false)
    );
    assert_eq!(
        ids(&collapsed),
        [
            "user-entry",
            "turn-fold:turn-1",
            "thread-created-entry",
            "assistant-final-entry"
        ]
    );

    let expanded = derive_messages_timeline_rows(&TimelineRowsInput {
        expanded_run_ids: set(&["turn-1"]),
        ..input(worked_for_entries())
    });
    assert_eq!(
        ids(&expanded),
        [
            "user-entry",
            "turn-fold:turn-1",
            "assistant-thought-entry",
            "work-toggle:work-entry-1",
            "thread-created-entry",
            "assistant-final-entry"
        ]
    );
    assert!(expanded
        .iter()
        .any(|row| matches!(row.content, RowContent::TurnFold { expanded: true, .. })));

    let opened = derive_messages_timeline_rows(&TimelineRowsInput {
        expanded_run_ids: set(&["turn-1"]),
        expanded_work_group_ids: set(&["work-group:work-entry-1"]),
        ..input(worked_for_entries())
    });
    let RowContent::Work { entries, .. } = &opened
        .iter()
        .find(|row| row.kind() == "work")
        .unwrap()
        .content
    else {
        unreachable!()
    };
    assert_eq!(entry_ids(entries), ["work-1", "provider-recovered"]);
}

#[test]
fn hides_tool_calls_or_everything_but_the_final_answer() {
    let msg = |id: &str, role: Role, second: u32| {
        message(
            id,
            role,
            second,
            if role == Role::User {
                None
            } else {
                Some("turn-1")
            },
        )
    };
    let command = |id: &str, status: ToolLifecycleStatus, second: u32| {
        let mut entry = work_entry(id, second, "turn-1", "Ran command");
        entry.item_type = Some("command_execution".into());
        entry.tool_lifecycle_status = Some(status);
        work(id, entry)
    };
    let user = msg("user", Role::User, 0);
    let step = msg("step", Role::Assistant, 5);
    let passed = command("passed", ToolLifecycleStatus::Completed, 8);
    let failed = command("failed", ToolLifecycleStatus::Failed, 9);
    let last = msg("final", Role::Assistant, 20);
    let ended = LatestRun {
        turn_ended: true,
        ..running("turn-1")
    };
    let rows =
        |entries: Vec<TimelineEntry>, visibility: ToolCallVisibility, latest: Option<LatestRun>| {
            let rows = derive_messages_timeline_rows(&TimelineRowsInput {
                expanded_run_ids: set(&["turn-1"]),
                is_working: latest.is_some(),
                latest_run: latest,
                tool_call_visibility: visibility,
                ..input(entries)
            });
            rows.into_iter().map(|row| row.id).collect::<Vec<_>>()
        };
    let turn = vec![
        user.clone(),
        step.clone(),
        passed.clone(),
        failed.clone(),
        last.clone(),
    ];
    assert_eq!(
        rows(turn.clone(), ToolCallVisibility::HideSuccessful, None),
        ["user", "turn-fold:turn-1", "step", "failed", "final"]
    );
    assert_eq!(
        rows(
            vec![user.clone(), failed.clone(), last.clone()],
            ToolCallVisibility::HideAll,
            None
        ),
        ["user", "final"]
    );
    assert_eq!(
        rows(turn.clone(), ToolCallVisibility::Zen, None),
        ["user", "final"]
    );

    let steer = with_message(msg("steer", Role::User, 4), |m| {
        m.input_intent = Some("steer".into())
    });
    let answer = msg("answer", Role::Assistant, 7);
    assert_eq!(
        rows(
            vec![user.clone(), steer.clone(), answer.clone(), last.clone()],
            ToolCallVisibility::Zen,
            None
        ),
        ["user", "steer", "answer", "final"]
    );
    assert_eq!(
        rows(
            vec![
                user.clone(),
                steer.clone(),
                step.clone(),
                passed.clone(),
                last.clone()
            ],
            ToolCallVisibility::Zen,
            None
        ),
        ["user", "steer", "final"]
    );
    assert_eq!(
        rows(
            vec![user.clone(), steer, answer, step.clone()],
            ToolCallVisibility::Zen,
            Some(running("turn-1"))
        ),
        [
            "user",
            "working-indicator-row",
            "steer",
            "answer",
            "live-activity-row"
        ]
    );
    assert_eq!(
        rows(
            vec![user.clone(), step, passed],
            ToolCallVisibility::Zen,
            Some(running("turn-1"))
        ),
        ["user", "working-indicator-row", "live-activity-row"]
    );
    assert_eq!(
        rows(turn.clone(), ToolCallVisibility::Zen, Some(ended.clone())),
        ["user", "final"]
    );
    let mut follow_up_turn = turn;
    follow_up_turn.push(msg("follow-up", Role::User, 30));
    assert_eq!(
        rows(follow_up_turn, ToolCallVisibility::Zen, Some(ended)),
        ["user", "final", "follow-up", "working-indicator-row"]
    );
    let mut wake = work_entry("wake", 30, "wake", "Task finished");
    wake.tone = Tone::Info;
    wake.item_type = Some("notification".into());
    assert_eq!(
        rows(
            vec![user, last, work("wake", wake)],
            ToolCallVisibility::Zen,
            Some(running("wake"))
        ),
        [
            "user",
            "final",
            "wake",
            "working-indicator-row",
            "live-activity-row"
        ]
    );
}

fn streaming_fixture_items(text: &str) -> Vec<Value> {
    let time = |second: u32| format!("2026-09-04T00:00:{second:02}.000Z");
    let base = |id: &str, run: &str, second: u32| {
        json!({
            "id": id,
            "threadId": "streaming-thread",
            "runId": run,
            "nodeId": null,
            "providerThreadId": null,
            "providerTurnId": null,
            "nativeItemRef": null,
            "parentItemId": null,
            "ordinal": second,
            "status": "completed",
            "title": null,
            "startedAt": time(second),
            "completedAt": time(second),
            "updatedAt": time(second)
        })
    };
    let user = |id: &str, message: &str, run: &str, second: u32, text: &str| {
        with(
            base(id, run, second),
            json!({
                "type": "user_message", "messageId": message, "text": text, "attachments": [],
                "inputIntent": "turn_start", "createdBy": "user", "creationSource": "web"
            }),
        )
    };
    vec![
        user(
            "history-user-item",
            "history-user",
            "history-run",
            0,
            "Inspect",
        ),
        with(
            base("history-work", "history-run", 1),
            json!({ "type": "command_execution", "status": "failed", "input": "vp test", "output": "Test failed", "exitCode": 1 }),
        ),
        with(
            base("history-assistant-item", "history-run", 3),
            json!({ "type": "assistant_message", "messageId": "history-assistant", "text": "Done", "streaming": false, "updatedAt": time(4) }),
        ),
        user("live-user-item", "live-user", "live-run", 5, "Continue"),
        with(
            base("live-work", "live-run", 6),
            json!({ "type": "dynamic_tool", "toolName": "read_file", "input": { "path": "/repo/src/index.ts" }, "output": "Contents" }),
        ),
        with(
            base("live-assistant-item", "live-run", 7),
            json!({ "type": "assistant_message", "messageId": "live-assistant", "text": text, "streaming": true, "status": "running", "completedAt": null }),
        ),
    ]
}

fn projection_of(items: &[Value], patch: Value) -> ThreadProjection {
    let rows: Vec<Value> = items
        .iter()
        .enumerate()
        .map(|(position, item)| {
            json!({ "position": position, "visibility": "local", "sourceThreadId": "streaming-thread", "sourceItemId": item["id"], "item": item })
        })
        .collect();
    let mut value = with(
        projection_json(),
        json!({ "turnItems": items, "visibleTurnItems": rows }),
    );
    common::merge(&mut value, patch);
    ThreadProjection::decode(&value).unwrap()
}

#[test]
fn groups_approval_and_user_input_requests_with_commands_without_expanding_them_when_waiting() {
    let source = streaming_fixture_items("")[0].clone();
    let common = |id: &str, patch: Value| {
        let mut item = with(
            source.clone(),
            json!({ "id": id, "runId": "live-run", "status": "waiting" }),
        );
        for key in [
            "messageId",
            "text",
            "attachments",
            "inputIntent",
            "createdBy",
            "creationSource",
        ] {
            item.as_object_mut().unwrap().remove(key);
        }
        with(item, patch)
    };
    let items = vec![
        common(
            "command",
            json!({ "type": "command_execution", "input": "pwd", "output": "" }),
        ),
        common(
            "approval",
            json!({ "type": "approval_request", "requestId": "approval-request", "requestKind": "command", "prompt": "Allow pwd?" }),
        ),
        common(
            "input",
            json!({ "type": "user_input_request", "requestId": "input-request", "questions": [] }),
        ),
    ];
    let entries = derive_timeline_entries(&projection_of(&items, json!({})));
    assert!(entries
        .iter()
        .all(|entry| matches!(entry.kind, TimelineEntryKind::Work(_))));
    assert_eq!(entries.len(), 3);
    let base = TimelineRowsInput {
        is_working: true,
        running_run_id: Some("live-run".into()),
        active_turn_started_at: Some("2026-09-04T00:00:00.000Z".into()),
        ..input(entries.clone())
    };
    let rows = derive_messages_timeline_rows(&base);
    let work_rows: Vec<&TimelineRow> = rows
        .iter()
        .filter(|row| matches!(row.kind(), "work-toggle" | "work-live"))
        .collect();
    assert_eq!(work_rows.len(), 1);
    let group_id = match &work_rows[0].content {
        RowContent::WorkToggle {
            expanded, group_id, ..
        }
        | RowContent::WorkLive {
            expanded, group_id, ..
        } => {
            assert!(!expanded);
            group_id.clone()
        }
        _ => unreachable!(),
    };
    assert!(!kinds(&rows).contains(&"event"));

    let expanded_rows = derive_messages_timeline_rows(&TimelineRowsInput {
        expanded_work_group_ids: set(&[&group_id]),
        ..base.clone()
    });
    let types: Vec<Option<String>> = expanded_rows
        .iter()
        .find_map(|row| match &row.content {
            RowContent::Work {
                entries,
                is_expanded_tool_group: true,
                ..
            } => Some(entries.iter().map(|e| e.item_type.clone()).collect()),
            _ => None,
        })
        .unwrap();
    assert_eq!(
        types,
        [
            "command_execution",
            "approval_request",
            "user_input_request"
        ]
        .map(|t| Some(t.to_owned()))
    );

    let pending_rows = derive_messages_timeline_rows(&TimelineRowsInput {
        pending_approval_request_ids: set(&["approval-request"]),
        ..base.clone()
    });
    assert!(pending_rows.iter().any(|row| matches!(
        &row.content,
        RowContent::Work { entries, is_expanded_tool_group: false, .. }
            if entries.len() == 1 && entries[0].item_type.as_deref() == Some("approval_request")
    )));
    assert!(!pending_rows.iter().any(|row| matches!(
        &row.content,
        RowContent::WorkLive { entries, .. } if entries.iter().any(|e| e.item_type.as_deref() == Some("approval_request"))
    )));
    let approval_only = derive_messages_timeline_rows(&TimelineRowsInput {
        timeline_entries: entries[1..2].to_vec(),
        pending_approval_request_ids: set(&["approval-request"]),
        ..base
    });
    assert!(!kinds(&approval_only).contains(&"thinking"));
}

#[test]
fn derive_thread_view_runs_the_whole_pipeline_for_a_streaming_thread() {
    let items = streaming_fixture_items("Hel");
    let run = |id: &str, ordinal: u32, status: &str, completed: bool| {
        json!({
            "id": id, "threadId": "streaming-thread", "ordinal": ordinal, "providerInstanceId": "codex",
            "modelSelection": { "instanceId": "codex", "model": "gpt-5.4" }, "providerThreadId": null,
            "userMessageId": null, "rootNodeId": null, "activeAttemptId": null, "status": status,
            "requestedAt": "2026-09-04T00:00:00.000Z", "startedAt": "2026-09-04T00:00:05.000Z",
            "completedAt": if completed { json!("2026-09-04T00:00:04.000Z") } else { Value::Null },
            "checkpointId": null, "contextHandoffId": null
        })
    };
    let projection = projection_of(
        &items,
        json!({ "runs": [run("history-run", 1, "completed", true), run("live-run", 2, "running", false)] }),
    );
    let view = derive_thread_view(
        &projection,
        &TimelineUiState::default(),
        common::ms("2026-09-04T00:00:20.000Z"),
    );
    assert!(view.is_working);
    assert_eq!(view.interruptible_run_id(), Some("live-run"));
    assert_eq!(
        view.active_turn_started_at.as_deref(),
        Some("2026-09-04T00:00:05.000Z")
    );
    let ids = ids(&view.rows);
    assert_eq!(ids.first(), Some(&"history-user"));
    assert!(ids.contains(&"live-assistant"));
    let working = view
        .rows
        .iter()
        .find(|row| row.kind() == "working")
        .unwrap();
    assert!(
        matches!(&working.content, RowContent::Working { label, .. } if label == "Working for 15s")
    );
    assert!(view.pending_approvals.is_empty());
}

#[test]
fn formats_durations_like_upstream() {
    assert_eq!(format_duration(500.0), "500ms");
    assert_eq!(format_duration(22_000.0), "22s");
    assert_eq!(format_working_duration_label(15_000), "15s");
    assert_eq!(format_working_duration_label(125_000), "2m");
    assert_eq!(format_working_duration_label(3_720_000), "1h 2m");
    assert_eq!(
        working_row_label(
            Some("2026-01-01T00:00:00Z"),
            common::ms("2026-01-01T00:00:12Z")
        ),
        "Working for 12s"
    );
    assert_eq!(working_row_label(None, 0), "Working...");
}
