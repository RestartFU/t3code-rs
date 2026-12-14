mod common;

use std::sync::Arc;

use common::{at, shell};
use t3_shell_model::models::{
    EnvironmentThreadShell, PendingSubagentRequest, ThreadRunSummary, ThreadRuntimeSummary,
};
use t3_shell_model::thread_settled::{
    can_snooze, effective_snoozed, has_unseen_run_failure, is_thread_woke_unseen, thread_woke_at,
};
use t3_shell_model::wire::{PendingRuntimeRequest, RunStatus, ThreadShell};

const NOW: &str = "2026-04-10T12:00:00.000Z";
const SNOOZED_AT: &str = "2026-04-10T09:00:00.000Z";
const FUTURE_WAKE: &str = "2026-04-11T09:00:00.000Z";
const PAST_WAKE: &str = "2026-04-10T10:00:00.000Z";

#[derive(Clone, Copy, Default)]
enum Pending {
    #[default]
    None,
    Approval,
    UserInput,
}

#[derive(Clone, Copy, Default)]
struct Input {
    snoozed_until: Option<&'static str>,
    session: Option<RunStatus>,
    pending: Pending,
    pending_user_input_at: Option<&'static str>,
    turn_completed_at: Option<&'static str>,
}

fn make_shell(input: Input) -> EnvironmentThreadShell {
    EnvironmentThreadShell {
        snoozed_until: input.snoozed_until.map(at),
        snoozed_at: input.snoozed_until.map(|_| at(SNOOZED_AT)),
        has_pending_approvals: matches!(input.pending, Pending::Approval),
        has_pending_user_input: matches!(input.pending, Pending::UserInput),
        pending_user_input_at: input.pending_user_input_at.map(str::to_owned),
        runtime: input.session.map(|status| ThreadRuntimeSummary {
            status,
            provider_name: Some("Codex".to_owned()),
            last_error: (status == RunStatus::Failed).then(|| "boom".to_owned()),
            updated_at: at("2026-04-10T11:00:00.000Z"),
            ..Default::default()
        }),
        latest_run: input
            .turn_completed_at
            .map(|completed_at| ThreadRunSummary {
                run_id: "turn-1".to_owned(),
                status: RunStatus::Completed,
                requested_at: Some(at(SNOOZED_AT)),
                completed_at: Some(at(completed_at)),
                ..Default::default()
            }),
        ..shell("thread-1")
    }
}

fn now() -> i64 {
    at(NOW)
}

#[test]
fn defers_an_existing_question_until_the_timer_but_wakes_for_a_new_question() {
    let snoozed = make_shell(Input {
        snoozed_until: Some(FUTURE_WAKE),
        pending: Pending::UserInput,
        pending_user_input_at: Some(SNOOZED_AT),
        ..Default::default()
    });
    assert!(effective_snoozed(&snoozed, now()));
    assert_eq!(thread_woke_at(&snoozed, now()), None);
    assert!(!effective_snoozed(&snoozed, at(FUTURE_WAKE)));
    assert_eq!(
        thread_woke_at(&snoozed, at(FUTURE_WAKE)),
        Some(at(FUTURE_WAKE))
    );

    let new_question = EnvironmentThreadShell {
        pending_user_input_at: Some("2026-04-10T10:00:00.000Z".to_owned()),
        ..snoozed.clone()
    };
    assert!(!effective_snoozed(&new_question, now()));
    assert_eq!(
        thread_woke_at(&new_question, now()),
        Some(at("2026-04-10T10:00:00.000Z"))
    );
    let invalid = EnvironmentThreadShell {
        pending_user_input_at: Some("invalid".to_owned()),
        ..snoozed
    };
    assert!(!effective_snoozed(&invalid, now()));
}

fn with_source_request(
    shell: &EnvironmentThreadShell,
    kind: &str,
    created_at: &str,
) -> EnvironmentThreadShell {
    EnvironmentThreadShell {
        source: Arc::new(ThreadShell {
            pending_runtime_request: Some(PendingRuntimeRequest {
                id: "question".to_owned(),
                kind: kind.to_owned(),
                created_at: at(created_at),
                blocking: Some(false),
                user_only: None,
            }),
            ..Default::default()
        }),
        ..shell.clone()
    }
}

#[test]
fn snoozes_existing_source_questions_and_wakes_for_newer_ones() {
    let base = make_shell(Input {
        snoozed_until: Some(FUTURE_WAKE),
        ..Default::default()
    });
    let existing = with_source_request(&base, "user_input", SNOOZED_AT);
    assert!(can_snooze(&existing, now()));
    assert!(effective_snoozed(&existing, now()));
    let newer = with_source_request(&base, "user_input", "2026-04-10T10:00:00.000Z");
    assert!(!effective_snoozed(&newer, now()));
    assert_eq!(
        thread_woke_at(&newer, now()),
        Some(at("2026-04-10T10:00:00.000Z"))
    );
    let approval = with_source_request(&base, "command", SNOOZED_AT);
    assert!(!can_snooze(&approval, now()));
    assert!(!effective_snoozed(&approval, now()));
}

#[test]
fn uses_the_wake_event_time_for_failures_despite_newer_metadata() {
    for (completed_at, woke_at) in [
        ("2026-04-10T08:00:00.000Z", None),
        (
            "2026-04-10T10:00:00.000Z",
            Some(at("2026-04-10T10:00:00.000Z")),
        ),
    ] {
        let shell = EnvironmentThreadShell {
            runtime: Some(ThreadRuntimeSummary {
                status: RunStatus::Failed,
                updated_at: at("2026-04-10T11:00:00.000Z"),
                ..Default::default()
            }),
            latest_run: Some(ThreadRunSummary {
                status: RunStatus::Failed,
                requested_at: Some(at("2026-04-10T07:00:00.000Z")),
                completed_at: Some(at(completed_at)),
                ..Default::default()
            }),
            ..make_shell(Input {
                snoozed_until: Some(FUTURE_WAKE),
                ..Default::default()
            })
        };
        assert_eq!(effective_snoozed(&shell, now()), woke_at.is_none());
        assert_eq!(thread_woke_at(&shell, now()), woke_at);
    }
}

#[test]
fn stays_snoozed_when_a_run_requested_after_the_snooze_completes() {
    let shell = EnvironmentThreadShell {
        latest_run: Some(ThreadRunSummary {
            status: RunStatus::Completed,
            requested_at: Some(at("2026-04-10T09:00:00.001Z")),
            started_at: Some(at("2026-04-10T09:15:00.000Z")),
            completed_at: Some(at("2026-04-10T10:30:00.000Z")),
            ..Default::default()
        }),
        ..make_shell(Input {
            snoozed_until: Some(FUTURE_WAKE),
            ..Default::default()
        })
    };
    assert!(effective_snoozed(&shell, now()));
    assert_eq!(thread_woke_at(&shell, now()), None);
}

#[test]
fn dates_a_failure_by_its_run_falling_back_to_the_runs_start() {
    let run = ThreadRunSummary {
        run_id: "run-failed".to_owned(),
        status: RunStatus::Failed,
        requested_at: Some(at("2026-04-10T09:00:00.000Z")),
        started_at: Some(at("2026-04-10T09:01:00.000Z")),
        completed_at: Some(at("2026-04-10T09:05:00.000Z")),
        assistant_message_id: None,
    };
    let visited_at = Some(at("2026-04-10T09:06:00.000Z"));
    assert!(has_unseen_run_failure(Some(&run), None));
    assert!(!has_unseen_run_failure(Some(&run), visited_at));
    let failed_again = ThreadRunSummary {
        completed_at: Some(at("2026-04-10T09:10:00.000Z")),
        ..run.clone()
    };
    assert!(has_unseen_run_failure(Some(&failed_again), visited_at));
    let undated = ThreadRunSummary {
        completed_at: None,
        ..run
    };
    assert!(!has_unseen_run_failure(Some(&undated), visited_at));
    assert!(has_unseen_run_failure(
        Some(&undated),
        Some(at("2026-04-10T09:00:30.000Z"))
    ));
}

#[test]
fn can_snooze_user_input_but_not_approvals_or_subagent_requests() {
    assert!(!can_snooze(
        &make_shell(Input {
            pending: Pending::Approval,
            ..Default::default()
        }),
        now()
    ));
    assert!(can_snooze(
        &make_shell(Input {
            pending: Pending::UserInput,
            ..Default::default()
        }),
        now()
    ));
    assert!(!can_snooze(
        &EnvironmentThreadShell {
            pending_subagent_request: Some(PendingSubagentRequest::Approval),
            ..make_shell(Input::default())
        },
        now()
    ));
}

#[test]
fn reports_the_timer_wake_even_after_an_already_requested_run_completes() {
    let woke = make_shell(Input {
        snoozed_until: Some(PAST_WAKE),
        ..Default::default()
    });
    assert_eq!(thread_woke_at(&woke, now()), Some(at(PAST_WAKE)));
    let completed = make_shell(Input {
        snoozed_until: Some(PAST_WAKE),
        turn_completed_at: Some("2026-04-10T09:30:00.000Z"),
        ..Default::default()
    });
    assert!(!effective_snoozed(&completed, now()));
    assert_eq!(thread_woke_at(&completed, now()), Some(at(PAST_WAKE)));
}

#[test]
fn reports_activity_instead_of_an_already_requested_completion() {
    for (session, pending) in [
        (RunStatus::Failed, Pending::None),
        (RunStatus::Completed, Pending::Approval),
        (RunStatus::Completed, Pending::UserInput),
    ] {
        let shell = make_shell(Input {
            snoozed_until: Some(FUTURE_WAKE),
            session: Some(session),
            pending,
            turn_completed_at: Some("2026-04-10T10:30:00.000Z"),
            ..Default::default()
        });
        assert!(!effective_snoozed(&shell, now()));
        assert_eq!(
            thread_woke_at(&shell, now()),
            Some(at("2026-04-10T11:00:00.000Z"))
        );
    }
}

#[test]
fn dismisses_a_wake_at_its_timestamp_without_hiding_a_later_wake() {
    let first_wake = at("2026-04-10T10:00:00.000Z");
    assert!(is_thread_woke_unseen(Some(first_wake), false, None, None));
    assert!(!is_thread_woke_unseen(
        Some(first_wake),
        false,
        Some(first_wake),
        None
    ));
    assert!(is_thread_woke_unseen(
        Some(now()),
        false,
        Some(first_wake),
        None
    ));
}
