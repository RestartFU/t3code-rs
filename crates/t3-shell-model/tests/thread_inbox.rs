mod common;

use common::{at, group, ids, row, shell};
use t3_shell_model::models::{EnvironmentThreadShell, ThreadRunSummary, ThreadRuntimeSummary};
use t3_shell_model::thread_inbox::{
    is_thread_working, sort_inbox_threads_by_return, InboxReturnTracker,
};
use t3_shell_model::thread_sort::Row;
use t3_shell_model::thread_status::{resolve_thread_list_status, ThreadListStatus};
use t3_shell_model::wire::{Ms, RunStatus};

fn runtime(status: RunStatus) -> ThreadRuntimeSummary {
    ThreadRuntimeSummary {
        status,
        provider_instance_id: "codex".to_owned(),
        provider_name: Some("Codex".to_owned()),
        updated_at: at("2026-06-01T00:00:00.000Z"),
        ..Default::default()
    }
}

fn thread(id: &str, working: bool) -> EnvironmentThreadShell {
    EnvironmentThreadShell {
        environment_id: "environment-1".to_owned(),
        created_at: at("2026-06-01T00:00:00.000Z"),
        interaction_mode: "default".to_owned(),
        runtime: working.then(|| runtime(RunStatus::Running)),
        ..shell(id)
    }
}

struct Clock {
    now: Ms,
    tracker: InboxReturnTracker,
    notified: usize,
}

impl Clock {
    fn new(now: Ms) -> Self {
        Self {
            now,
            tracker: InboxReturnTracker::new(),
            notified: 0,
        }
    }

    fn observe(
        &mut self,
        threads: Vec<EnvironmentThreadShell>,
    ) -> t3_shell_model::thread_inbox::InboxObservation {
        let rows: Vec<Row> = threads.into_iter().map(row).collect();
        self.tracker.observe(&rows, self.now)
    }

    fn advance(&mut self, ms: Ms) {
        let target = self.now + ms;
        while let Some(deadline) = self.tracker.next_deadline().filter(|d| *d <= target) {
            if self.tracker.tick(deadline) {
                self.notified += 1;
            }
        }
        self.now = target;
    }
}

#[test]
fn stamps_a_thread_when_it_stops_working_but_never_on_the_first_observation() {
    let mut clock = Clock::new(10_000);
    let first = clock.observe(vec![thread("a", true), thread("b", false)]);
    assert_eq!(first.returned_at(&thread("a", true)), None);
    assert_eq!(first.returned_at(&thread("b", false)), None);

    let held = clock.observe(vec![thread("a", false), thread("b", false)]);
    clock.advance(2_000);
    let second = clock.observe(vec![thread("a", false), thread("b", false)]);
    assert!(second.returned_at(&thread("a", false)).is_some());
    assert_eq!(second.returned_at(&thread("b", false)), None);
    assert_eq!(
        clock.tracker.returned_at(&thread("a", false)),
        second.returned_at(&thread("a", false))
    );
    assert!(held.is_working(&thread("a", false)));
    assert_eq!(held.returned_at(&thread("a", false)), None);
}

#[test]
fn holds_only_placement_then_expires_and_notifies_without_another_shell_event() {
    let mut clock = Clock::new(10_000);
    clock.observe(vec![thread("a", true)]);
    clock.observe(vec![thread("a", false)]);
    assert!(!is_thread_working(&thread("a", false)));
    assert!(clock.tracker.is_working(&thread("a", false)));
    clock.advance(1_999);
    clock.observe(vec![thread("a", false)]);
    assert!(clock.tracker.is_working(&thread("a", false)));
    assert_eq!(clock.tracker.returned_at(&thread("a", false)), None);
    clock.advance(1);
    assert!(!clock.tracker.is_working(&thread("a", false)));
    assert_eq!(clock.tracker.returned_at(&thread("a", false)), Some(12_000));
    assert_eq!(clock.notified, 1);
}

#[test]
fn cancels_a_transient_return_on_resume_and_grants_a_fresh_grace_after_the_next_finish() {
    let mut clock = Clock::new(10_000);
    clock.observe(vec![thread("a", false)]);
    assert!(!clock.tracker.is_working(&thread("a", false)));
    clock.observe(vec![thread("a", true)]);
    assert!(clock.tracker.is_working(&thread("a", true)));
    clock.observe(vec![thread("a", false)]);
    clock.advance(1_500);
    clock.observe(vec![thread("a", true)]);
    clock.advance(1_000);
    assert_eq!(clock.tracker.returned_at(&thread("a", true)), None);
    clock.observe(vec![thread("a", false)]);
    clock.advance(1_999);
    assert!(clock.tracker.is_working(&thread("a", false)));
    clock.advance(1);
    assert_eq!(clock.tracker.returned_at(&thread("a", false)), Some(14_500));
}

#[test]
fn ends_a_grace_immediately_for_attention_or_manual_placement() {
    let changes: [fn(&mut EnvironmentThreadShell); 2] = [
        |thread| thread.has_pending_approvals = true,
        |thread| thread.pinned_at = Some(at("2026-06-01T00:00:01Z")),
    ];
    for change in changes {
        let mut clock = Clock::new(10_000);
        clock.observe(vec![thread("a", true)]);
        clock.observe(vec![thread("a", false)]);
        let mut changed = thread("a", false);
        change(&mut changed);
        clock.observe(vec![changed]);
        assert!(!clock.tracker.is_working(&thread("a", false)));
        assert_eq!(clock.tracker.returned_at(&thread("a", false)), Some(10_000));
        assert_eq!(clock.tracker.next_deadline(), None);
    }
}

fn completed_run(id: &str, requested: &str, completed: &str) -> ThreadRunSummary {
    ThreadRunSummary {
        run_id: id.to_owned(),
        status: RunStatus::Completed,
        requested_at: Some(at(requested)),
        started_at: Some(at(requested)),
        completed_at: Some(at(completed)),
        assistant_message_id: None,
    }
}

#[test]
fn keeps_manual_placement_until_the_next_return_even_above_a_thread_moved_to_the_top() {
    let moved = EnvironmentThreadShell {
        active_order_key: Some("t".to_owned()),
        active_order_at: Some(at("2026-06-02T00:00:00Z")),
        ..thread("moved", false)
    };
    let top = EnvironmentThreadShell {
        id: "top".to_owned(),
        active_order_key: Some("0n".to_owned()),
        ..moved.clone()
    };
    let middle = thread("middle", false);
    let sorted = sort_inbox_threads_by_return(
        &[row(moved.clone()), row(middle.clone()), row(top.clone())],
        None,
        None,
    );
    assert_eq!(ids(&sorted), ["top", "middle", "moved"]);

    let returned = EnvironmentThreadShell {
        latest_run: Some(completed_run(
            "next",
            "2026-06-02T01:00:00Z",
            "2026-06-02T01:00:01Z",
        )),
        ..moved.clone()
    };
    let sorted =
        sort_inbox_threads_by_return(&[row(middle), row(top), row(returned.clone())], None, None);
    assert_eq!(ids(&sorted), ["moved", "top", "middle"]);

    let completed_at = at("2026-06-02T01:00:01Z");
    let mut clock = Clock::new(completed_at + 100);
    clock.observe(vec![EnvironmentThreadShell {
        runtime: Some(runtime(RunStatus::Running)),
        ..moved
    }]);
    clock.observe(vec![returned.clone()]);
    clock.advance(2_000);
    assert_eq!(clock.tracker.returned_at(&returned), Some(completed_at));

    clock.observe(vec![EnvironmentThreadShell {
        active_order_at: Some(at("2026-06-02T01:00:00Z")),
        ..returned.clone()
    }]);
    assert_eq!(clock.tracker.returned_at(&returned), None);
}

#[test]
fn stamps_only_stable_returns_and_sorts_them_in_their_actual_return_order() {
    let mut clock = Clock::new(10_000);
    let a = EnvironmentThreadShell {
        created_at: 0,
        ..thread("a", false)
    };
    let b = EnvironmentThreadShell {
        created_at: 0,
        ..thread("b", false)
    };
    clock.observe(vec![thread("a", true), thread("b", true)]);
    clock.observe(vec![a.clone(), thread("b", true)]);
    clock.advance(500);
    clock.observe(vec![a.clone(), b.clone()]);
    clock.advance(1_500);
    assert_eq!(clock.tracker.returned_at(&a), Some(12_000));
    assert_eq!(clock.tracker.returned_at(&b), None);
    clock.advance(500);
    let tracker = &clock.tracker;
    let returned_at = |thread: &EnvironmentThreadShell| tracker.returned_at(thread);
    let sorted = sort_inbox_threads_by_return(&[row(a), row(b)], Some(&returned_at), None);
    assert_eq!(ids(&sorted), ["b", "a"]);
}

fn hour(hour: u32) -> String {
    format!("2026-06-01T{hour:02}:00:00.000Z")
}

fn ran(at_hour: u32) -> Option<ThreadRunSummary> {
    Some(completed_run(
        &format!("run-{at_hour}"),
        &hour(at_hour),
        &hour(at_hour),
    ))
}

#[test]
fn holds_a_group_at_the_place_its_origin_had_when_the_group_formed() {
    let origin = EnvironmentThreadShell {
        created_at: at(&hour(9)),
        latest_run: ran(11),
        active_order_key: Some("m".to_owned()),
        active_order_at: Some(at(&hour(10))),
        group: group("group"),
        ..thread("origin", false)
    };
    let other = EnvironmentThreadShell {
        created_at: at(&hour(10)),
        ..thread("other", false)
    };
    let child = EnvironmentThreadShell {
        created_at: at(&hour(12)),
        group: group("group"),
        ..thread("child", false)
    };
    let order = |threads: Vec<EnvironmentThreadShell>| {
        let rows: Vec<Row> = threads.into_iter().map(row).collect();
        sort_inbox_threads_by_return(&rows, None, None)
            .iter()
            .map(|thread| thread.id.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        order(vec![origin.clone(), other.clone(), child.clone()]),
        ["origin", "child", "other"]
    );
    let newer = EnvironmentThreadShell {
        created_at: at(&hour(13)),
        ..thread("newer", false)
    };
    assert_eq!(
        order(vec![
            EnvironmentThreadShell {
                latest_run: ran(14),
                ..origin.clone()
            },
            other.clone(),
            child.clone(),
            newer,
        ]),
        ["newer", "origin", "child", "other"]
    );
    let idle = EnvironmentThreadShell {
        id: "idle".to_owned(),
        latest_run: None,
        active_order_key: None,
        ..origin
    };
    assert_eq!(order(vec![idle, other, child]), ["other", "idle", "child"]);
}

#[test]
fn list_status_prioritizes_awaiting_input_over_a_running_runtime_below_approval() {
    let waiting_input = EnvironmentThreadShell {
        has_pending_user_input: true,
        runtime: Some(runtime(RunStatus::Running)),
        blocked_on_thread_wait: true,
        ..shell("a")
    };
    assert_eq!(
        resolve_thread_list_status(&waiting_input),
        ThreadListStatus::Input
    );
    let approval = EnvironmentThreadShell {
        has_pending_approvals: true,
        ..waiting_input
    };
    assert_eq!(
        resolve_thread_list_status(&approval),
        ThreadListStatus::Approval
    );
}

#[test]
fn list_status_reports_setup_as_preparing_and_failed_only_while_the_runtime_failed() {
    let with = |status: RunStatus, last_error: Option<&str>| EnvironmentThreadShell {
        runtime: Some(ThreadRuntimeSummary {
            last_error: last_error.map(str::to_owned),
            ..runtime(status)
        }),
        ..shell("a")
    };
    assert_eq!(
        resolve_thread_list_status(&with(RunStatus::Preparing, None)),
        ThreadListStatus::Preparing
    );
    assert_eq!(
        resolve_thread_list_status(&with(RunStatus::Failed, Some("boom"))),
        ThreadListStatus::Failed
    );
    assert_eq!(
        resolve_thread_list_status(&with(RunStatus::Completed, Some("persisted"))),
        ThreadListStatus::Ready
    );
    assert_eq!(
        resolve_thread_list_status(&with(RunStatus::Idle, Some("persisted"))),
        ThreadListStatus::Waiting
    );
}
