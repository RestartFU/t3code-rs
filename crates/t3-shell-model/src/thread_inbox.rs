use std::collections::HashMap;
use std::sync::{Arc, Mutex, OnceLock};

use crate::collate::locale_compare;
use crate::models::{thread_runtime_is_active, EnvironmentThreadShell, ThreadRuntimeSummary};
use crate::thread_settled::effective_snoozed;
use crate::thread_sort::{active_order_key_at, sort_active_threads_by_order_key, ActiveOrder, Row};
use crate::wire::{Ms, RunStatus, SettledOverride};

/// `isThreadWorking`.
pub fn is_thread_working(thread: &EnvironmentThreadShell) -> bool {
    if thread.has_pending_approvals || thread.has_pending_user_input {
        return false;
    }
    if thread.pending_subagent_request.is_some() {
        return false;
    }
    if thread.remote_working {
        return true;
    }
    let runtime = thread.runtime.as_ref();
    if !thread_runtime_is_active(runtime)
        && runtime.map(|runtime| runtime.status) != Some(RunStatus::Idle)
    {
        return false;
    }
    let run_settled = thread.latest_run.as_ref().is_some_and(|run| {
        !matches!(
            run.status,
            RunStatus::Preparing
                | RunStatus::Queued
                | RunStatus::Starting
                | RunStatus::Running
                | RunStatus::Waiting
        ) && runtime.and_then(|runtime| runtime.active_run_id.as_ref()) != Some(&run.run_id)
    });
    !(thread.interaction_mode == "plan" && thread.has_actionable_proposed_plan && run_settled)
}

/// `asLaunchingThread`: a thread this client is launching reads as preparing until its run lands.
pub fn as_launching_thread(thread: &Row) -> Row {
    if thread.latest_run.is_some() || thread.runtime.is_some() {
        return Arc::clone(thread);
    }
    Arc::new(EnvironmentThreadShell {
        runtime: Some(ThreadRuntimeSummary {
            status: RunStatus::Preparing,
            active_run_id: None,
            activity_started_at: None,
            provider_instance_id: thread.provider_instance_id.clone(),
            provider_name: None,
            last_error: None,
            last_error_class: None,
            last_error_code: None,
            usage_limit_reset_at: None,
            updated_at: thread.updated_at,
        }),
        ..EnvironmentThreadShell::clone(thread)
    })
}

const ORDER_CLOCK_SKEW_MS: Ms = 60_000;

fn returned_at(thread: &EnvironmentThreadShell) -> Ms {
    let run = thread.latest_run.as_ref();
    thread
        .created_at
        .max(0)
        .max(thread.unsettled_at.unwrap_or(0))
        .max(run.and_then(|run| run.requested_at).unwrap_or(0))
        .max(run.and_then(|run| run.completed_at).unwrap_or(0))
}

fn inbox_thread_sort_key(
    thread: &EnvironmentThreadShell,
    observed_return_at: Option<Ms>,
) -> String {
    let returned = returned_at(thread);
    observed_return_at
        .is_none()
        .then(|| arranged_inbox_key(thread, returned))
        .flatten()
        .unwrap_or_else(|| active_order_key_at(returned.max(observed_return_at.unwrap_or(0))))
}

fn arranged_inbox_key(thread: &EnvironmentThreadShell, returned_at: Ms) -> Option<String> {
    let key = thread.active_order_key.as_ref()?;
    let ordered_at = thread.active_order_at?;
    if returned_at > ordered_at {
        return None;
    }
    let top = active_order_key_at(ordered_at + ORDER_CLOCK_SKEW_MS);
    Some(if key.as_str() < top.as_str() {
        top
    } else {
        key.clone()
    })
}

fn origin_returns() -> &'static Mutex<HashMap<String, Ms>> {
    static RETURNS: OnceLock<Mutex<HashMap<String, Ms>>> = OnceLock::new();
    RETURNS.get_or_init(Mutex::default)
}

/// `inboxOriginAt`. Like upstream, it remembers per group formation the return it saw last.
fn inbox_origin_at(thread: &EnvironmentThreadShell, formed_at: Ms) -> Ms {
    let run = thread.latest_run.as_ref();
    let runs = [
        run.and_then(|run| run.requested_at).unwrap_or(0),
        run.and_then(|run| run.completed_at).unwrap_or(0),
    ];
    let formed = if formed_at == Ms::MAX {
        "Infinity".to_owned()
    } else {
        formed_at.to_string()
    };
    let key = format!("{}:{}:{formed}", thread.environment_id, thread.id);
    let mut returns = origin_returns()
        .lock()
        .unwrap_or_else(|error| error.into_inner());
    if runs.iter().any(|&at| at > formed_at) {
        return returns.get(&key).copied().unwrap_or(formed_at);
    }
    let returned = runs[0].max(runs[1]);
    if formed_at != Ms::MAX {
        returns.insert(key, returned);
    }
    returned
}

pub type ReturnedAt<'a> = &'a dyn Fn(&EnvironmentThreadShell) -> Option<Ms>;

/// Active order with the Working shelf on: a thread goes to the top when it returns.
pub fn inbox_active_order<'a>(observed_return_at: Option<ReturnedAt<'a>>) -> ActiveOrder<'a> {
    ActiveOrder {
        key: Box::new(move |thread| {
            inbox_thread_sort_key(
                thread,
                observed_return_at.and_then(|observed| observed(thread)),
            )
        }),
        arranged_key: Box::new(arranged_inbox_key),
        origin_at: Some(Box::new(inbox_origin_at)),
    }
}

/// `sortInboxThreadsByReturn`.
pub fn sort_inbox_threads_by_return(
    threads: &[Row],
    observed_return_at: Option<ReturnedAt<'_>>,
    context: Option<&[Row]>,
) -> Vec<Row> {
    sort_active_threads_by_order_key(
        threads,
        Some(&inbox_active_order(observed_return_at)),
        context,
    )
}

/// `sortWorkingThreadsBySend`: newest send first.
pub fn sort_working_threads_by_send(threads: &[Row]) -> Vec<Row> {
    let sent_at = |thread: &EnvironmentThreadShell| {
        let sent = match thread.latest_user_authored_message_at {
            None => thread.latest_run.as_ref().and_then(|run| run.requested_at),
            Some(authored) => authored,
        };
        thread.created_at.max(0).max(sent.unwrap_or(0))
    };
    let mut sorted = threads.to_vec();
    sorted.sort_by(|left, right| {
        sent_at(right)
            .cmp(&sent_at(left))
            .then_with(|| locale_compare(&left.id, &right.id))
            .then_with(|| locale_compare(&left.environment_id, &right.environment_id))
    });
    sorted
}

/// How long a thread that stopped working keeps reading as working, so an orchestrator's
/// continuation can start before it moves.
pub const WORKING_EXIT_GRACE_MS: Ms = 2_000;
const STALE_EXIT_MS: Ms = 60_000;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Placement {
    archived_at: Option<Ms>,
    deleted_at: Option<Ms>,
    pinned_at: Option<Ms>,
    settled_override: Option<SettledOverride>,
    settled_at: Option<Ms>,
    snoozed_at: Option<Ms>,
    snoozed_until: Option<Ms>,
    active_order_key: Option<String>,
}

#[derive(Clone, Copy, Debug)]
struct Pending {
    deadline: Ms,
    completed_at: Option<Ms>,
}

#[derive(Clone, Debug)]
struct TrackedState {
    working: bool,
    pending: Option<Pending>,
    placement: Option<Placement>,
    ended_at: Option<Ms>,
    ordered_at: Option<Ms>,
}

fn tracker_key(thread: &EnvironmentThreadShell) -> String {
    format!("{}:{}", thread.environment_id, thread.id)
}

/// What one `observe` saw. It stays fixed, so a list built from it can be cached.
#[derive(Clone, Debug, Default)]
pub struct InboxObservation {
    working: HashMap<String, bool>,
    returns: HashMap<String, Ms>,
}

impl InboxObservation {
    pub fn is_working(&self, thread: &EnvironmentThreadShell) -> bool {
        self.working
            .get(&tracker_key(thread))
            .copied()
            .unwrap_or_else(|| is_thread_working(thread))
    }

    pub fn returned_at(&self, thread: &EnvironmentThreadShell) -> Option<Ms> {
        self.returns.get(&tracker_key(thread)).copied()
    }
}

/// `createInboxReturnTracker` with the clock passed in. Instead of a timer, call `tick` at
/// `next_deadline` and rebuild lists when it returns true.
#[derive(Clone, Debug, Default)]
pub struct InboxReturnTracker {
    states: HashMap<String, TrackedState>,
    returns: HashMap<String, Ms>,
}

impl InboxReturnTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Forgets every thread, as `observe(null)` does while the Working shelf is off.
    pub fn clear(&mut self) {
        self.states.clear();
        self.returns.clear();
    }

    /// When the earliest grace ends, if any is running.
    pub fn next_deadline(&self) -> Option<Ms> {
        self.states
            .values()
            .filter_map(|state| state.pending.map(|pending| pending.deadline))
            .min()
    }

    /// The timer: ends every grace due by `now_ms`. True when a grace ended.
    pub fn tick(&mut self, now_ms: Ms) -> bool {
        let mut fired = false;
        for (key, state) in &mut self.states {
            if let Some(pending) = state.pending.filter(|pending| pending.deadline <= now_ms) {
                state.working = false;
                self.returns
                    .insert(key.clone(), pending.completed_at.unwrap_or(now_ms));
                state.pending = None;
                fired = true;
            }
        }
        fired
    }

    pub fn observe(&mut self, threads: &[Row], now_ms: Ms) -> InboxObservation {
        let at = now_ms;
        let mut present = std::collections::HashSet::new();
        for thread in threads {
            let key = tracker_key(thread);
            present.insert(key.clone());
            let previous = self.states.get(&key).cloned();
            let actual = is_thread_working(thread);
            let previously_working = previous.as_ref().is_some_and(|state| state.working);
            let placement = (actual || previously_working).then(|| Placement {
                archived_at: thread.archived_at,
                deleted_at: thread.deleted_at,
                pinned_at: thread.pinned_at,
                settled_override: thread.settled_override,
                settled_at: thread.settled_at,
                snoozed_at: thread.snoozed_at,
                snoozed_until: thread.snoozed_until,
                active_order_key: thread.active_order_key.clone(),
            });
            let actionable = thread.has_pending_approvals
                || thread.has_pending_user_input
                || thread.pending_subagent_request.is_some()
                || thread.pending_guest_message_count > 0
                || (thread.interaction_mode == "plan" && thread.has_actionable_proposed_plan)
                || thread
                    .runtime
                    .as_ref()
                    .is_some_and(|runtime| runtime.last_error.is_some())
                || thread
                    .latest_run
                    .as_ref()
                    .is_some_and(|run| run.status == RunStatus::Failed);
            let moved = previous
                .as_ref()
                .is_some_and(|state| state.placement != placement);
            let excluded = thread.archived_at.is_some()
                || thread.deleted_at.is_some()
                || thread.pinned_at.is_some()
                || thread.settled_override == Some(SettledOverride::Settled)
                || effective_snoozed(thread, at);
            let ended_at = thread.latest_run.as_ref().and_then(|run| run.completed_at);
            let ended_long_ago = ended_at.is_some_and(|ended| {
                ended <= at - STALE_EXIT_MS
                    && previous.as_ref().map(|state| state.ended_at) != Some(ended_at)
            });
            let completed_at = match &previous {
                Some(state) if state.ended_at == ended_at => {
                    state.pending.and_then(|pending| pending.completed_at)
                }
                _ => ended_at,
            };
            let pending = (!actual
                && previously_working
                && !actionable
                && !moved
                && !excluded
                && !ended_long_ago)
                .then(|| Pending {
                    deadline: previous
                        .as_ref()
                        .and_then(|state| state.pending)
                        .map_or(at + WORKING_EXIT_GRACE_MS, |pending| pending.deadline),
                    completed_at,
                });
            let working = actual || pending.is_some_and(|pending| pending.deadline > at);
            if previously_working && !working {
                self.returns.insert(key.clone(), completed_at.unwrap_or(at));
            }
            let ordered_at = thread.active_order_at;
            if previous
                .as_ref()
                .is_some_and(|state| state.ordered_at != ordered_at)
            {
                self.returns.remove(&key);
            }
            self.states.insert(
                key,
                TrackedState {
                    working,
                    pending: if working { pending } else { None },
                    placement,
                    ended_at,
                    ordered_at,
                },
            );
        }
        self.states.retain(|key, _| present.contains(key));
        self.returns.retain(|key, _| present.contains(key));
        InboxObservation {
            working: self
                .states
                .iter()
                .map(|(key, state)| (key.clone(), state.working))
                .collect(),
            returns: self.returns.clone(),
        }
    }

    pub fn is_working(&self, thread: &EnvironmentThreadShell) -> bool {
        self.states
            .get(&tracker_key(thread))
            .map_or_else(|| is_thread_working(thread), |state| state.working)
    }

    pub fn returned_at(&self, thread: &EnvironmentThreadShell) -> Option<Ms> {
        self.returns.get(&tracker_key(thread)).copied()
    }
}
