mod common;

use std::collections::HashSet;
use std::sync::Arc;

use common::{at, decode_thread, group, ids, row, shell, thread_json, with, ENVIRONMENT};
use serde_json::json;
use t3_shell_model::models::{
    present_thread_shell, ConnectionPhase, EnvironmentThreadShell, ThreadRunSummary,
    ThreadRuntimeSummary,
};
use t3_shell_model::thread_inbox::{is_thread_working, sort_inbox_threads_by_return};
use t3_shell_model::thread_list::{
    derive_thread_list_shelves, partition_thread_list, resolve_older_settled_scopes,
    DeriveThreadListShelvesInput, OlderSettledScope, PartitionThreadListInput, ThreadListSection,
    THREAD_LIST_SETTLED_INITIAL_COUNT,
};
use t3_shell_model::thread_sort::Row;
use t3_shell_model::thread_status::{
    has_unseen_completion, resolve_thread_last_visited_at, resolve_thread_list_status,
    resolve_thread_row_state, should_recede_thread_list_row, ThreadListStatus, ThreadRowInput,
    ThreadStatusIcon,
};
use t3_shell_model::wire::{Lineage, RelationshipToParent, RunStatus, SettledOverride};

const NOW: &str = "2026-03-09T12:00:00.000Z";

fn runtime(status: RunStatus) -> Option<ThreadRuntimeSummary> {
    Some(ThreadRuntimeSummary {
        status,
        provider_instance_id: "codex".to_owned(),
        provider_name: Some("Codex".to_owned()),
        updated_at: at("2026-03-09T10:00:00.000Z"),
        ..Default::default()
    })
}

fn latest_run() -> Option<ThreadRunSummary> {
    Some(ThreadRunSummary {
        run_id: "turn-1".to_owned(),
        status: RunStatus::Completed,
        requested_at: Some(at("2026-03-09T10:00:00.000Z")),
        started_at: Some(at("2026-03-09T10:00:00.000Z")),
        completed_at: Some(at("2026-03-09T10:05:00.000Z")),
        assistant_message_id: None,
    })
}

fn sections() -> Vec<Row> {
    vec![
        row(EnvironmentThreadShell {
            pinned_at: Some(at("2026-03-09T09:00:00.000Z")),
            ..shell("pinned")
        }),
        row(EnvironmentThreadShell {
            settled_override: Some(SettledOverride::Settled),
            settled_at: Some(at("2026-03-09T11:00:00.000Z")),
            ..shell("settled")
        }),
        row(EnvironmentThreadShell {
            snoozed_at: Some(at("2026-03-09T11:00:00.000Z")),
            snoozed_until: Some(at("2026-03-10T09:00:00.000Z")),
            ..shell("snoozed-late")
        }),
        row(EnvironmentThreadShell {
            snoozed_at: Some(at("2026-03-09T11:00:00.000Z")),
            snoozed_until: Some(at("2026-03-09T18:00:00.000Z")),
            ..shell("snoozed-soon")
        }),
        row(EnvironmentThreadShell {
            runtime: runtime(RunStatus::Running),
            ..shell("working")
        }),
        row(shell("active")),
        row(EnvironmentThreadShell {
            archived_at: Some(at("2026-03-09T11:00:00.000Z")),
            ..shell("archived")
        }),
        row(EnvironmentThreadShell {
            lineage: Lineage {
                parent_thread_id: Some("active".to_owned()),
                relationship_to_parent: Some(RelationshipToParent::Subagent),
                ..Default::default()
            },
            ..shell("subagent")
        }),
    ]
}

#[test]
fn partitions_threads_into_their_sections() {
    let threads = sections();
    let partition = partition_thread_list(PartitionThreadListInput {
        threads: &threads,
        now_ms: at(NOW),
        working_shelf_enabled: true,
        ..Default::default()
    });
    assert_eq!(ids(&partition.pinned_threads), ["pinned"]);
    assert_eq!(ids(&partition.settled_threads), ["settled"]);
    assert_eq!(
        ids(&partition.snoozed_threads),
        ["snoozed-soon", "snoozed-late"]
    );
    assert_eq!(ids(&partition.working_threads), ["working"]);
    assert_eq!(ids(&partition.active_threads), ["active"]);
    assert_eq!(partition.visible_threads.len(), 6);
    assert_eq!(
        partition.next_snooze_wake_at,
        Some(at("2026-03-09T18:00:00.000Z"))
    );
    assert_eq!(
        ids(&partition.searchable_threads),
        [
            "pinned",
            "active",
            "working",
            "snoozed-soon",
            "snoozed-late",
            "settled"
        ]
    );

    let without_shelf = partition_thread_list(PartitionThreadListInput {
        threads: &threads,
        now_ms: at(NOW),
        ..Default::default()
    });
    assert!(without_shelf.working_threads.is_empty());
    assert_eq!(without_shelf.active_threads.len(), 2);
}

#[test]
fn keeps_queued_and_unsupported_threads_out_of_parked_sections() {
    let threads = sections();
    let queued = HashSet::from([format!("{ENVIRONMENT}:settled")]);
    let partition = partition_thread_list(PartitionThreadListInput {
        threads: &threads,
        now_ms: at(NOW),
        queued_thread_keys: Some(&queued),
        ..Default::default()
    });
    assert!(partition.settled_threads.is_empty());
    assert!(ids(&partition.active_threads).contains(&"settled"));

    let none = HashSet::new();
    let partition = partition_thread_list(PartitionThreadListInput {
        threads: &threads,
        now_ms: at(NOW),
        snooze_environment_ids: Some(&none),
        settlement_environment_ids: Some(&none),
        ..Default::default()
    });
    assert!(partition.snoozed_threads.is_empty());
    assert!(partition.settled_threads.is_empty());
    assert_eq!(partition.next_snooze_wake_at, None);
    assert_eq!(partition.active_threads.len(), 5);
}

#[test]
fn scopes_by_environment_and_project() {
    let threads = vec![
        row(shell("here")),
        row(EnvironmentThreadShell {
            project_id: "project-2".to_owned(),
            ..shell("other-project")
        }),
        row(EnvironmentThreadShell {
            environment_id: "remote".to_owned(),
            ..shell("remote")
        }),
    ];
    let scoped = HashSet::from([
        format!("{ENVIRONMENT}:project-1"),
        "remote:project-1".to_owned(),
    ]);
    let partition = partition_thread_list(PartitionThreadListInput {
        threads: &threads,
        now_ms: at(NOW),
        scoped_project_keys: Some(&scoped),
        ..Default::default()
    });
    let mut visible = ids(&partition.visible_threads);
    visible.sort();
    assert_eq!(visible, ["here", "remote"]);
    let partition = partition_thread_list(PartitionThreadListInput {
        threads: &threads,
        now_ms: at(NOW),
        environment_id: Some("remote"),
        ..Default::default()
    });
    assert_eq!(ids(&partition.visible_threads), ["remote"]);
}

#[test]
fn keeps_groups_together_and_out_of_working() {
    let threads = vec![
        row(EnvironmentThreadShell {
            group: group("launch"),
            runtime: runtime(RunStatus::Running),
            ..shell("grouped-working")
        }),
        row(EnvironmentThreadShell {
            group: group("pinned-group"),
            pinned_at: Some(at("2026-03-09T09:00:00.000Z")),
            ..shell("pinned-member")
        }),
        row(EnvironmentThreadShell {
            group: group("pinned-group"),
            ..shell("unpinned-member")
        }),
        row(shell("plain")),
    ];
    let partition = partition_thread_list(PartitionThreadListInput {
        threads: &threads,
        now_ms: at(NOW),
        working_shelf_enabled: true,
        ..Default::default()
    });
    assert!(partition.working_threads.is_empty());
    let mut pinned = ids(&partition.pinned_threads);
    pinned.sort();
    assert_eq!(pinned, ["pinned-member", "unpinned-member"]);
    assert_eq!(ids(&partition.active_threads)[0], "grouped-working");
}

#[test]
fn an_override_places_a_thread_in_another_section() {
    let threads = sections();
    let moved = |thread: &Row, key: &str| {
        (key == format!("{ENVIRONMENT}:active"))
            .then(|| (ThreadListSection::Pinned, Arc::clone(thread)))
    };
    let partition = partition_thread_list(PartitionThreadListInput {
        threads: &threads,
        now_ms: at(NOW),
        override_thread: Some(&moved),
        ..Default::default()
    });
    assert!(ids(&partition.pinned_threads).contains(&"active"));
}

#[test]
fn pages_the_settled_shelf_and_keeps_the_open_thread_under_a_collapsed_shelf() {
    let settled: Vec<Row> = (0..12)
        .map(|index| {
            row(EnvironmentThreadShell {
                settled_override: Some(SettledOverride::Settled),
                settled_at: Some(at("2026-03-09T11:00:00.000Z") - index * 60_000),
                ..shell(&format!("settled-{index}"))
            })
        })
        .collect();
    let route = format!("{ENVIRONMENT}:settled-11");
    let shelves = derive_thread_list_shelves(DeriveThreadListShelvesInput {
        settled_threads: &settled,
        parked_route_thread_key: Some(&route),
        settled_limit: THREAD_LIST_SETTLED_INITIAL_COUNT,
        unloaded_settled_count: 5,
        ..Default::default()
    });
    assert_eq!(shelves.visible_settled_threads.len(), 11);
    assert_eq!(ids(&shelves.rendered_settled_threads), ["settled-11"]);
    assert_eq!(shelves.settled_count, 17);
    assert_eq!(shelves.hidden_settled_count, 6);

    let expanded = derive_thread_list_shelves(DeriveThreadListShelvesInput {
        settled_threads: &settled,
        settled_shelf_expanded: true,
        settled_limit: 25,
        ..Default::default()
    });
    assert_eq!(expanded.rendered_settled_threads.len(), 12);
    assert_eq!(expanded.hidden_settled_count, 0);
}

#[test]
fn scopes_older_settled_reads_to_scoped_projects() {
    let environments = ["a".to_owned(), "b".to_owned()];
    assert_eq!(
        resolve_older_settled_scopes(&environments, None, None),
        [
            OlderSettledScope {
                environment_id: "a".to_owned(),
                project_ids: None
            },
            OlderSettledScope {
                environment_id: "b".to_owned(),
                project_ids: None
            },
        ]
    );
    assert_eq!(
        resolve_older_settled_scopes(&environments, Some(&["b:p1".to_owned()]), None),
        [OlderSettledScope {
            environment_id: "b".to_owned(),
            project_ids: Some(vec!["p1".to_owned()])
        }]
    );
}

fn running_shell() -> EnvironmentThreadShell {
    EnvironmentThreadShell {
        interaction_mode: "plan".to_owned(),
        runtime: Some(ThreadRuntimeSummary {
            active_run_id: Some("turn-1".to_owned()),
            ..runtime(RunStatus::Running).unwrap()
        }),
        ..shell("thread-1")
    }
}

#[test]
fn presents_cached_running_work_with_its_connection_phase() {
    for (phase, status) in [
        (ConnectionPhase::Connecting, ThreadListStatus::Connecting),
        (
            ConnectionPhase::Reconnecting,
            ThreadListStatus::Reconnecting,
        ),
        (ConnectionPhase::Offline, ThreadListStatus::Offline),
        (ConnectionPhase::Connected, ThreadListStatus::Working),
    ] {
        let thread = EnvironmentThreadShell {
            connection_phase: Some(phase),
            ..running_shell()
        };
        assert_eq!(resolve_thread_list_status(&thread), status);
    }
}

#[test]
fn keeps_requests_and_terminal_outcomes_when_the_connection_is_lost() {
    let disconnected = EnvironmentThreadShell {
        connection_phase: Some(ConnectionPhase::Reconnecting),
        ..running_shell()
    };
    assert_eq!(
        resolve_thread_list_status(&EnvironmentThreadShell {
            has_pending_approvals: true,
            ..disconnected.clone()
        }),
        ThreadListStatus::Approval
    );
    assert_eq!(
        resolve_thread_list_status(&EnvironmentThreadShell {
            has_pending_user_input: true,
            ..disconnected
        }),
        ThreadListStatus::Input
    );
    for status in [
        RunStatus::Failed,
        RunStatus::Completed,
        RunStatus::Cancelled,
        RunStatus::Interrupted,
        RunStatus::Idle,
    ] {
        let online = EnvironmentThreadShell {
            runtime: runtime(status),
            ..running_shell()
        };
        let offline = EnvironmentThreadShell {
            connection_phase: Some(ConnectionPhase::Reconnecting),
            ..online.clone()
        };
        assert_eq!(
            resolve_thread_list_status(&offline),
            resolve_thread_list_status(&online)
        );
    }
}

#[test]
fn a_run_blocked_on_another_thread_is_waiting() {
    let blocked = EnvironmentThreadShell {
        blocked_on_thread_wait: true,
        runtime: Some(ThreadRuntimeSummary {
            last_error: Some("Provider turn failed.".to_owned()),
            ..runtime(RunStatus::Running).unwrap()
        }),
        ..shell("thread-1")
    };
    assert_eq!(
        resolve_thread_list_status(&blocked),
        ThreadListStatus::Waiting
    );
}

#[test]
fn presents_a_completed_thread_with_background_work() {
    for (task, status, receded) in [
        (
            json!({ "taskId": "background-work", "kind": "command" }),
            ThreadListStatus::Ready,
            false,
        ),
        (
            json!({ "taskId": "background-work", "kind": "command", "awaited": true }),
            ThreadListStatus::Waiting,
            true,
        ),
    ] {
        let thread = present_thread_shell(
            ENVIRONMENT,
            &Arc::new(decode_thread(&with(
                thread_json("thread-1"),
                json!({
                    "latestRunId": "run-background-completion",
                    "status": "completed",
                    "latestRunCompletedAt": "2026-06-20T01:00:00.000Z",
                    "lastVisitedAt": "2026-06-20T00:59:00.000Z",
                    "pendingBackgroundTasks": [task],
                }),
            ))),
            None,
        );
        let visited = thread.last_visited_at.flatten();
        let is_unread = has_unseen_completion(thread.latest_run.as_ref(), visited);
        assert!(is_unread);
        assert_eq!(resolve_thread_list_status(&thread), status);
        assert_eq!(
            should_recede_thread_list_row(status, is_unread, false, false, false),
            receded
        );
        assert_eq!(is_thread_working(&thread), receded);
    }
}

#[test]
fn folds_away_running_threads_and_threads_waiting_on_background_work_only() {
    let idle = EnvironmentThreadShell {
        latest_run: latest_run(),
        ..shell("thread-1")
    };
    let background = json!({
        "taskId": "bg-1",
        "description": "Watch build",
        "kind": "monitor",
        "awaited": true,
    });
    let waiting = present_thread_shell(
        ENVIRONMENT,
        &Arc::new(decode_thread(&with(
            thread_json("thread-1"),
            json!({ "pendingBackgroundTasks": [background] }),
        ))),
        None,
    );
    let waiting = EnvironmentThreadShell {
        latest_run: latest_run(),
        runtime: runtime(RunStatus::Idle),
        ..waiting
    };
    let running = EnvironmentThreadShell {
        runtime: runtime(RunStatus::Running),
        ..idle.clone()
    };
    assert!(is_thread_working(&running));
    assert!(is_thread_working(&waiting));
    assert!(!is_thread_working(&idle));
    assert!(!is_thread_working(&EnvironmentThreadShell {
        has_pending_approvals: true,
        ..running.clone()
    }));
    assert!(!is_thread_working(&EnvironmentThreadShell {
        has_pending_user_input: true,
        ..running
    }));
    assert!(!is_thread_working(&EnvironmentThreadShell {
        runtime: Some(ThreadRuntimeSummary {
            last_error: Some("boom".to_owned()),
            ..runtime(RunStatus::Failed).unwrap()
        }),
        ..waiting
    }));
}

#[test]
fn puts_the_thread_that_finished_last_on_top_whatever_its_age() {
    let thread =
        |id: &str, created_at: &str, completed_at: Option<&str>, unsettled_at: Option<&str>| {
            row(EnvironmentThreadShell {
                created_at: at(created_at),
                unsettled_at: unsettled_at.map(at),
                latest_run: completed_at.map(|completed_at| ThreadRunSummary {
                    requested_at: Some(at(created_at)),
                    completed_at: Some(at(completed_at)),
                    ..latest_run().unwrap()
                }),
                ..shell(id)
            })
        };
    let sorted = sort_inbox_threads_by_return(
        &[
            thread("new", "2026-03-09T11:00:00.000Z", None, None),
            thread(
                "old-finished-now",
                "2026-03-01T09:00:00.000Z",
                Some("2026-03-09T12:00:00.000Z"),
                None,
            ),
            thread(
                "reopened",
                "2026-03-02T09:00:00.000Z",
                None,
                Some("2026-03-09T11:30:00.000Z"),
            ),
        ],
        None,
        None,
    );
    assert_eq!(ids(&sorted), ["old-finished-now", "reopened", "new"]);
}

#[test]
fn a_row_reads_done_until_visited_and_settles_an_opened_failure() {
    let completed = EnvironmentThreadShell {
        latest_run: latest_run(),
        last_visited_at: Some(Some(at("2026-03-09T10:04:00.000Z"))),
        ..shell("thread-1")
    };
    let state = resolve_thread_row_state(&completed, ThreadRowInput::default());
    assert!(state.is_unread);
    assert_eq!(state.status, ThreadListStatus::Ready);
    let done = state.presentation.unwrap();
    assert_eq!((done.label, done.icon), ("Done", ThreadStatusIcon::Done));
    assert!(!state.should_recede);
    assert_eq!(state.timestamp, Some(at("2026-03-09T10:05:00.000Z")));

    let seen = EnvironmentThreadShell {
        last_visited_at: Some(Some(at("2026-03-09T10:06:00.000Z"))),
        ..completed.clone()
    };
    let state = resolve_thread_row_state(&seen, ThreadRowInput::default());
    assert!(!state.is_unread && state.presentation.is_none() && state.should_recede);

    let never_visited = EnvironmentThreadShell {
        last_visited_at: Some(None),
        ..completed.clone()
    };
    assert!(!resolve_thread_row_state(&never_visited, ThreadRowInput::default()).is_unread);
    let older_server = EnvironmentThreadShell {
        last_visited_at: None,
        ..completed
    };
    assert!(
        resolve_thread_row_state(
            &older_server,
            ThreadRowInput {
                local_last_visited_at: Some(at("2026-03-09T10:00:00.000Z")),
                ..Default::default()
            }
        )
        .is_unread
    );

    let failed = EnvironmentThreadShell {
        latest_run: Some(ThreadRunSummary {
            status: RunStatus::Failed,
            ..latest_run().unwrap()
        }),
        runtime: runtime(RunStatus::Failed),
        last_visited_at: Some(Some(at("2026-03-09T10:04:00.000Z"))),
        ..shell("thread-1")
    };
    let state = resolve_thread_row_state(&failed, ThreadRowInput::default());
    assert_eq!(state.status, ThreadListStatus::Failed);
    assert_eq!(state.presentation.unwrap().label, "Failed");
    let opened = EnvironmentThreadShell {
        last_visited_at: Some(Some(at("2026-03-09T10:06:00.000Z"))),
        ..failed
    };
    assert_eq!(
        resolve_thread_row_state(&opened, ThreadRowInput::default()).status,
        ThreadListStatus::Ready
    );
}

#[test]
fn a_row_shows_woke_until_visited_and_never_once_settled() {
    let woke_at = at("2026-03-09T11:00:00.000Z");
    let thread = EnvironmentThreadShell {
        last_visited_at: Some(Some(at("2026-03-09T10:00:00.000Z"))),
        ..shell("thread-1")
    };
    let input = ThreadRowInput {
        woke_at: Some(woke_at),
        ..Default::default()
    };
    let state = resolve_thread_row_state(&thread, input);
    assert!(state.is_woke);
    assert_eq!(state.presentation.unwrap().label, "Woke");
    let settled = EnvironmentThreadShell {
        settled_override: Some(SettledOverride::Settled),
        ..thread.clone()
    };
    assert!(!resolve_thread_row_state(&settled, input).is_woke);
    let visited = EnvironmentThreadShell {
        last_visited_at: Some(Some(woke_at + 1)),
        ..thread
    };
    assert!(!resolve_thread_row_state(&visited, input).is_woke);
}

#[test]
fn the_servers_visit_overrides_the_local_watermark() {
    assert_eq!(resolve_thread_last_visited_at(None, Some(5)), Some(5));
    assert_eq!(resolve_thread_last_visited_at(Some(None), Some(5)), None);
    assert_eq!(
        resolve_thread_last_visited_at(Some(Some(3)), Some(5)),
        Some(3)
    );
}
