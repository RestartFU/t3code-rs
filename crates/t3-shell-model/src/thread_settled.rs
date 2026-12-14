use crate::iso;
use crate::models::{EnvironmentThreadShell, ThreadRunSummary};
use crate::wire::{Ms, RunStatus};

/// Failed starts and stale shells from older servers can leave user messages unadopted; the
/// pending window is bounded so those threads can still settle.
pub const QUEUED_TURN_START_GRACE_MS: i64 = 2 * 60 * 1000;

const INDEFINITE_SNOOZE_UNTIL: &str = "9999-12-31T23:59:59.000Z";

fn at_or_before(at: Option<Ms>, bound: Ms) -> bool {
    at.is_some_and(|at| at <= bound)
}

/// `hasQueuedTurnStart`.
pub fn has_queued_turn_start(shell: &EnvironmentThreadShell, now_ms: Ms) -> bool {
    if matches!(
        shell.runtime.as_ref().map(|runtime| runtime.status),
        Some(RunStatus::Preparing | RunStatus::Queued | RunStatus::Starting)
    ) {
        return true;
    }
    let Some(message_at) = shell.latest_user_message_at else {
        return false;
    };
    if (now_ms - message_at).abs() > QUEUED_TURN_START_GRACE_MS {
        return false;
    }
    let Some(run) = &shell.latest_run else {
        return true;
    };
    [run.requested_at, run.started_at, run.completed_at]
        .into_iter()
        .flatten()
        .all(|at| at < message_at)
}

fn pending_question_at(shell: &EnvironmentThreadShell) -> Option<String> {
    shell.pending_user_input_at.clone().or_else(|| {
        shell
            .pending_runtime_request()
            .filter(|request| request.kind == "user_input")
            .map(|request| iso::format(request.created_at))
    })
}

/// `None`: the runtime has not failed. `Some(None)`: it failed with nothing to date it.
fn failure_edge_at(shell: &EnvironmentThreadShell) -> Option<Option<Ms>> {
    let runtime = shell.runtime.as_ref()?;
    if runtime.status != RunStatus::Failed {
        return None;
    }
    match &shell.latest_run {
        Some(run) if run.status == RunStatus::Failed => Some(run.completed_at),
        _ => Some(Some(runtime.updated_at)),
    }
}

fn raised_hand_while_snoozed(shell: &EnvironmentThreadShell) -> bool {
    let request = shell.pending_runtime_request();
    if shell.has_pending_approvals || request.is_some_and(|request| request.kind != "user_input") {
        return true;
    }
    let question_at = pending_question_at(shell).and_then(|at| iso::parse(&at));
    if (shell.has_pending_user_input || request.is_some_and(|request| request.kind == "user_input"))
        && match shell.snoozed_at {
            None => true,
            Some(snoozed_at) => !at_or_before(question_at, snoozed_at),
        }
    {
        return true;
    }
    if shell.pending_subagent_request.is_some() || shell.pending_guest_message_count > 0 {
        return true;
    }
    match failure_edge_at(shell) {
        None => false,
        Some(failed_at) => match shell.snoozed_at {
            None => true,
            Some(snoozed_at) => failed_at.is_some_and(|failed_at| failed_at > snoozed_at),
        },
    }
}

/// `canSnooze`.
pub fn can_snooze(shell: &EnvironmentThreadShell, now_ms: Ms) -> bool {
    if shell.has_pending_approvals {
        return false;
    }
    if shell
        .pending_runtime_request()
        .is_some_and(|request| request.kind != "user_input")
    {
        return false;
    }
    if shell.pending_subagent_request.is_some() || shell.pending_guest_message_count > 0 {
        return false;
    }
    !has_queued_turn_start(shell, now_ms)
}

/// `effectiveSnoozed`: snoozed until its timer, unless it asked for the user or failed since.
pub fn effective_snoozed(shell: &EnvironmentThreadShell, now_ms: Ms) -> bool {
    match shell.snoozed_until {
        Some(wake_at) if wake_at > now_ms => !raised_hand_while_snoozed(shell),
        _ => false,
    }
}

/// `threadWokeAt`.
pub fn thread_woke_at(shell: &EnvironmentThreadShell, now_ms: Ms) -> Option<Ms> {
    let wake_at = shell.snoozed_until?;
    if raised_hand_while_snoozed(shell) {
        let failed_at = failure_edge_at(shell).flatten();
        let question_at = pending_question_at(shell).and_then(|at| iso::parse(&at));
        let fresh_failure = match (failed_at, shell.snoozed_at) {
            (Some(_), None) => true,
            (Some(failed_at), Some(snoozed_at)) => failed_at > snoozed_at,
            (None, _) => false,
        };
        let fresh_question = match (question_at, shell.snoozed_at) {
            (Some(question_at), Some(snoozed_at)) => question_at > snoozed_at,
            _ => false,
        };
        if fresh_failure {
            let failed_at = failed_at.unwrap_or_default();
            if !fresh_question || question_at.is_some_and(|question_at| failed_at >= question_at) {
                return Some(failed_at);
            }
        }
        if fresh_question {
            return question_at;
        }
        return shell
            .runtime
            .as_ref()
            .map(|runtime| runtime.updated_at)
            .or(shell.snoozed_at);
    }
    (wake_at <= now_ms).then_some(wake_at)
}

pub fn is_indefinite_snooze(snoozed_until: Ms) -> bool {
    iso::parse(INDEFINITE_SNOOZE_UNTIL).is_some_and(|indefinite| snoozed_until >= indefinite)
}

/// `snoozeWakeLabel`: `∞`, `now`, `45m`, `3h`, `2d`, counting clock minutes and rounding up.
pub fn snooze_wake_label(snoozed_until: Ms, now_ms: Ms) -> String {
    if is_indefinite_snooze(snoozed_until) {
        return "∞".to_owned();
    }
    if snoozed_until <= now_ms {
        return "now".to_owned();
    }
    let minutes = (snoozed_until.div_euclid(60_000) - now_ms.div_euclid(60_000)).max(1);
    if minutes < 60 {
        return format!("{minutes}m");
    }
    if minutes < 24 * 60 {
        return format!("{}h", (minutes + 59) / 60);
    }
    format!("{}d", (minutes + 24 * 60 - 1) / (24 * 60))
}

/// `isThreadWokeUnseen`: it woke after the user last saw it, a watched run completion included.
pub fn is_thread_woke_unseen(
    woke_at: Option<Ms>,
    settled: bool,
    last_visited_at: Option<Ms>,
    latest_run_completed_at: Option<Ms>,
) -> bool {
    let Some(woke_at) = woke_at else {
        return false;
    };
    if settled {
        return false;
    }
    [last_visited_at, latest_run_completed_at]
        .into_iter()
        .flatten()
        .all(|seen| seen < woke_at)
}

/// `hasUnseenRunFailure`: the latest run failed after the last visit.
pub fn has_unseen_run_failure(
    latest_run: Option<&ThreadRunSummary>,
    last_visited_at: Option<Ms>,
) -> bool {
    let Some(run) = latest_run.filter(|run| run.status == RunStatus::Failed) else {
        return false;
    };
    let Some(last_visited_at) = last_visited_at else {
        return true;
    };
    match run.completed_at.or(run.started_at).or(run.requested_at) {
        Some(failed_at) => failed_at > last_visited_at,
        None => true,
    }
}
