use crate::models::{
    resolve_thread_connection_status, EnvironmentThreadShell, PendingSubagentRequest,
    ThreadConnectionStatus, ThreadRunSummary,
};
use crate::thread_settled::has_unseen_run_failure;
use crate::thread_sort::{resolve_settled_thread_timestamp, resolve_thread_activity_timestamp};
use crate::wire::{Ms, RunStatus, SettledOverride};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThreadListStatus {
    Connecting,
    Reconnecting,
    Offline,
    Approval,
    Input,
    Request,
    Preparing,
    Working,
    Waiting,
    Failed,
    Limited,
    Ready,
}

impl ThreadListStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Connecting => "connecting",
            Self::Reconnecting => "reconnecting",
            Self::Offline => "offline",
            Self::Approval => "approval",
            Self::Input => "input",
            Self::Request => "request",
            Self::Preparing => "preparing",
            Self::Working => "working",
            Self::Waiting => "waiting",
            Self::Failed => "failed",
            Self::Limited => "limited",
            Self::Ready => "ready",
        }
    }
}

/// `resolveThreadLastVisitedAt`: the server's visit wins, mark-unread rewinds included; the
/// local watermark counts only when the server sends none.
pub fn resolve_thread_last_visited_at(
    server_last_visited_at: Option<Option<Ms>>,
    local_last_visited_at: Option<Ms>,
) -> Option<Ms> {
    match server_last_visited_at {
        None => local_last_visited_at,
        Some(server) => server,
    }
}

/// `hasUnseenCompletion`: the row's "Done" mark.
pub fn has_unseen_completion(
    latest_run: Option<&ThreadRunSummary>,
    last_visited_at: Option<Ms>,
) -> bool {
    let Some(run) = latest_run else {
        return false;
    };
    let Some(completed_at) = run.completed_at else {
        return false;
    };
    if matches!(run.status, RunStatus::Interrupted | RunStatus::Cancelled) {
        return false;
    }
    match last_visited_at {
        None => false,
        Some(last_visited_at) => completed_at > last_visited_at,
    }
}

/// `resolveThreadRequest`.
pub fn resolve_thread_request(thread: &EnvironmentThreadShell) -> Option<ThreadListStatus> {
    if thread.has_pending_approvals
        || thread.pending_subagent_request == Some(PendingSubagentRequest::Approval)
    {
        return Some(ThreadListStatus::Approval);
    }
    if thread.has_pending_user_input
        || thread.pending_subagent_request == Some(PendingSubagentRequest::UserInput)
    {
        return Some(ThreadListStatus::Input);
    }
    (thread.pending_guest_message_count > 0).then_some(ThreadListStatus::Request)
}

/// `resolveThreadListStatus`.
pub fn resolve_thread_list_status(thread: &EnvironmentThreadShell) -> ThreadListStatus {
    if let Some(request) = resolve_thread_request(thread) {
        return request;
    }
    if let Some(connection) = resolve_thread_connection_status(thread) {
        return match connection {
            ThreadConnectionStatus::Connecting => ThreadListStatus::Connecting,
            ThreadConnectionStatus::Reconnecting => ThreadListStatus::Reconnecting,
            ThreadConnectionStatus::Offline => ThreadListStatus::Offline,
        };
    }
    let runtime = thread.runtime.as_ref();
    match runtime.map(|runtime| runtime.status) {
        Some(RunStatus::Running) if thread.blocked_on_thread_wait => ThreadListStatus::Waiting,
        Some(RunStatus::Preparing) => ThreadListStatus::Preparing,
        Some(RunStatus::Queued | RunStatus::Starting | RunStatus::Running | RunStatus::Waiting) => {
            ThreadListStatus::Working
        }
        Some(RunStatus::Idle) => ThreadListStatus::Waiting,
        _ if thread.remote_working => ThreadListStatus::Working,
        Some(RunStatus::Failed) => {
            if runtime.and_then(|runtime| runtime.last_error_class.as_deref())
                == Some("usage_limit")
            {
                ThreadListStatus::Limited
            } else {
                ThreadListStatus::Failed
            }
        }
        _ => ThreadListStatus::Ready,
    }
}

/// `resolveThreadListRowStatus`: a failure the user already opened settles to ready.
pub fn resolve_thread_list_row_status(
    thread: &EnvironmentThreadShell,
    last_visited_at: Option<Ms>,
) -> ThreadListStatus {
    let status = resolve_thread_list_status(thread);
    let run_failed = thread
        .latest_run
        .as_ref()
        .is_some_and(|run| run.status == RunStatus::Failed);
    if status != ThreadListStatus::Failed || !run_failed {
        return status;
    }
    if has_unseen_run_failure(thread.latest_run.as_ref(), last_visited_at) {
        status
    } else {
        ThreadListStatus::Ready
    }
}

/// `shouldRecedeThreadListRow`: the row is busy, or read with nothing new.
pub fn should_recede_thread_list_row(
    status: ThreadListStatus,
    is_unread: bool,
    is_woke: bool,
    is_active: bool,
    is_selected: bool,
) -> bool {
    if is_active
        || is_selected
        || matches!(status, ThreadListStatus::Input | ThreadListStatus::Request)
    {
        return false;
    }
    match status {
        ThreadListStatus::Preparing | ThreadListStatus::Working | ThreadListStatus::Waiting => true,
        ThreadListStatus::Ready | ThreadListStatus::Approval => !is_unread && !is_woke,
        _ => false,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThreadStatusIcon {
    Working,
    Waiting,
    Approval,
    Input,
    Request,
    Failed,
    Woke,
    Done,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThreadStatusTone {
    Info,
    Muted,
    Warning,
    Indigo,
    Guest,
    Error,
    Success,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThreadStatusPresentation {
    pub label: &'static str,
    pub icon: ThreadStatusIcon,
    pub tone: ThreadStatusTone,
}

/// `resolveThreadStatusPresentation`: the row's status label, icon and color, if any.
pub fn resolve_thread_status_presentation(
    status: ThreadListStatus,
    goal: bool,
    woke: bool,
    unread: bool,
) -> Option<ThreadStatusPresentation> {
    let (label, icon, tone) = match status {
        ThreadListStatus::Preparing => (
            "Setting up",
            ThreadStatusIcon::Working,
            ThreadStatusTone::Info,
        ),
        ThreadListStatus::Working => (
            if goal { "Goal" } else { "Working" },
            ThreadStatusIcon::Working,
            ThreadStatusTone::Info,
        ),
        ThreadListStatus::Waiting => (
            "Waiting",
            ThreadStatusIcon::Waiting,
            ThreadStatusTone::Muted,
        ),
        ThreadListStatus::Approval => (
            "Approval",
            ThreadStatusIcon::Approval,
            ThreadStatusTone::Warning,
        ),
        ThreadListStatus::Input => ("Input", ThreadStatusIcon::Input, ThreadStatusTone::Indigo),
        ThreadListStatus::Request => (
            "Request",
            ThreadStatusIcon::Request,
            ThreadStatusTone::Guest,
        ),
        ThreadListStatus::Limited => (
            "Limited",
            ThreadStatusIcon::Failed,
            ThreadStatusTone::Warning,
        ),
        ThreadListStatus::Failed => ("Failed", ThreadStatusIcon::Failed, ThreadStatusTone::Error),
        _ if woke => ("Woke", ThreadStatusIcon::Woke, ThreadStatusTone::Warning),
        _ if unread => ("Done", ThreadStatusIcon::Done, ThreadStatusTone::Success),
        _ => return None,
    };
    Some(ThreadStatusPresentation { label, icon, tone })
}

/// The connection label a row shows above its status.
pub fn thread_connection_label(status: ThreadListStatus) -> Option<&'static str> {
    match status {
        ThreadListStatus::Connecting => Some("Connecting"),
        ThreadListStatus::Reconnecting => Some("Reconnecting"),
        ThreadListStatus::Offline => Some("Offline"),
        _ => None,
    }
}

/// A sidebar row's state, as `SidebarThreadRow` derives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ThreadRowState {
    pub status: ThreadListStatus,
    /// "Done": the latest run completed after the last visit.
    pub is_unread: bool,
    /// Woke from a snooze after the last visit.
    pub is_woke: bool,
    pub should_recede: bool,
    pub presentation: Option<ThreadStatusPresentation>,
    /// The time the row's label counts from.
    pub timestamp: Option<Ms>,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct ThreadRowInput {
    /// The client's own visit watermark, read when the server sends none.
    pub local_last_visited_at: Option<Ms>,
    /// `threadWokeAt` of the row's thread.
    pub woke_at: Option<Ms>,
    pub is_active: bool,
    pub is_selected: bool,
    /// The row offers to unsettle (the Settled shelf): its time counts from the settle.
    pub unsettle_action: bool,
}

/// `SidebarThreadRow`'s status, unread and woke marks, recession and time.
pub fn resolve_thread_row_state(
    thread: &EnvironmentThreadShell,
    input: ThreadRowInput,
) -> ThreadRowState {
    let last_visited_at =
        resolve_thread_last_visited_at(thread.last_visited_at, input.local_last_visited_at);
    let is_unread = has_unseen_completion(thread.latest_run.as_ref(), last_visited_at);
    let status = resolve_thread_list_row_status(thread, last_visited_at);
    let is_woke = input.woke_at.is_some_and(|woke_at| match last_visited_at {
        None => true,
        Some(last_visited_at) => last_visited_at < woke_at,
    }) && thread.settled_override != Some(SettledOverride::Settled);
    let goal = thread
        .goal
        .as_ref()
        .is_some_and(|goal| goal.status == "active");
    ThreadRowState {
        status,
        is_unread,
        is_woke,
        should_recede: should_recede_thread_list_row(
            status,
            is_unread,
            is_woke,
            input.is_active,
            input.is_selected,
        ),
        presentation: resolve_thread_status_presentation(status, goal, is_woke, is_unread),
        timestamp: if input.unsettle_action {
            resolve_settled_thread_timestamp(thread)
        } else {
            resolve_thread_activity_timestamp(thread)
        },
    }
}
