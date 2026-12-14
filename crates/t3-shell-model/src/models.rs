use std::sync::Arc;

use serde_json::Value;

use crate::iso;
use crate::wire::{
    background_work_holds_completion, background_work_needs_user_action, DelegatedFrom, Handoff,
    Lineage, ModelSelection, Ms, PendingBackgroundTask, PendingRuntimeRequest, ProviderGoal,
    RunStatus, SettledOverride, ThreadGroup, ThreadShell, TitleRegeneration,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ConnectionPhase {
    Available,
    Offline,
    Connecting,
    Reconnecting,
    Connected,
    Error,
    Unsupported,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PendingSubagentRequest {
    Approval,
    UserInput,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadRunSummary {
    pub run_id: String,
    pub status: RunStatus,
    pub requested_at: Option<Ms>,
    pub started_at: Option<Ms>,
    pub completed_at: Option<Ms>,
    pub assistant_message_id: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ThreadRuntimeSummary {
    pub status: RunStatus,
    pub active_run_id: Option<String>,
    /// Outer `None`: the server does not report activity starts.
    pub activity_started_at: Option<Option<Ms>>,
    pub provider_instance_id: String,
    pub provider_name: Option<String>,
    pub last_error: Option<String>,
    pub last_error_class: Option<String>,
    pub last_error_code: Option<String>,
    pub usage_limit_reset_at: Option<String>,
    pub updated_at: Ms,
}

/// The client's view of a thread row (`models.ts` `EnvironmentThreadShell`). Times are epoch
/// milliseconds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct EnvironmentThreadShell {
    pub environment_id: String,
    pub connection_phase: Option<ConnectionPhase>,
    pub remote_working: bool,
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub provider_instance_id: String,
    pub model_selection: ModelSelection,
    pub runtime_mode: String,
    pub interaction_mode: String,
    pub branch: Option<String>,
    pub worktree_path: Option<String>,
    pub lineage: Lineage,
    pub forked_from: Option<Value>,
    pub link_origin: Option<Value>,
    pub delegated_from: Option<DelegatedFrom>,
    pub handoff: Option<Handoff>,
    pub workflow_run: Option<Value>,
    pub active_provider_thread_id: Option<String>,
    pub latest_run: Option<ThreadRunSummary>,
    pub runtime: Option<ThreadRuntimeSummary>,
    pub blocked_on_thread_wait: bool,
    pub latest_user_message_at: Option<Ms>,
    /// Outer `None`: the server predates the field.
    pub latest_user_authored_message_at: Option<Option<Ms>>,
    pub has_pending_approvals: bool,
    pub has_pending_user_input: bool,
    /// ISO text as the server stamped it; parse before comparing.
    pub pending_user_input_at: Option<String>,
    pub pending_subagent_request: Option<PendingSubagentRequest>,
    pub pending_guest_message_count: u64,
    pub has_actionable_proposed_plan: bool,
    pub pending_background_tasks: Vec<PendingBackgroundTask>,
    pub running_subagent_count: u64,
    pub provider_instance_history: Vec<String>,
    pub goal: Option<ProviderGoal>,
    pub item_count: u64,
    pub visible_item_count: u64,
    pub created_at: Ms,
    pub updated_at: Ms,
    pub archived_at: Option<Ms>,
    pub settled_override: Option<SettledOverride>,
    pub settled_at: Option<Ms>,
    pub unsettled_at: Option<Ms>,
    pub snoozed_until: Option<Ms>,
    pub snoozed_at: Option<Ms>,
    pub limit_recovery: Option<Value>,
    pub pinned_at: Option<Ms>,
    pub auto_settle_disabled_at: Option<Ms>,
    pub pin_order_key: Option<String>,
    pub active_order_key: Option<String>,
    pub active_order_at: Option<Ms>,
    pub group: Option<ThreadGroup>,
    pub pull_requests: Vec<Value>,
    pub linked_pull_request: Option<Value>,
    pub branch_pull_request: Option<Value>,
    pub issues: Vec<Value>,
    /// Outer `None`: the server predates visit tracking; fall back to a local watermark.
    pub last_visited_at: Option<Option<Ms>>,
    pub opens: Option<Value>,
    pub title_regeneration: Option<TitleRegeneration>,
    pub deleted_at: Option<Ms>,
    pub source: Arc<ThreadShell>,
}

impl EnvironmentThreadShell {
    pub fn pending_runtime_request(&self) -> Option<&PendingRuntimeRequest> {
        self.source.pending_runtime_request.as_ref()
    }

    /// `scopedThreadKey`: `environment:thread`.
    pub fn scoped_key(&self) -> String {
        crate::wire::scoped_key(&self.environment_id, &self.id)
    }

    /// `threadKey`: environment and thread joined by NUL.
    pub fn thread_key(&self) -> String {
        crate::wire::thread_key(&self.environment_id, &self.id)
    }
}

pub fn thread_run_status_is_active(status: RunStatus) -> bool {
    matches!(
        status,
        RunStatus::Preparing
            | RunStatus::Queued
            | RunStatus::Starting
            | RunStatus::Running
            | RunStatus::Waiting
    )
}

pub fn thread_runtime_is_active(runtime: Option<&ThreadRuntimeSummary>) -> bool {
    runtime.is_some_and(|runtime| thread_run_status_is_active(runtime.status))
}

pub fn thread_follows_connection(thread: &EnvironmentThreadShell) -> bool {
    thread_runtime_is_active(thread.runtime.as_ref())
        || (thread.runtime.as_ref().map(|runtime| runtime.status) == Some(RunStatus::Idle)
            && background_work_holds_completion(&thread.pending_background_tasks))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadConnectionStatus {
    Connecting,
    Reconnecting,
    Offline,
}

pub fn resolve_thread_connection_status(
    thread: &EnvironmentThreadShell,
) -> Option<ThreadConnectionStatus> {
    if !thread_follows_connection(thread) {
        return None;
    }
    match thread.connection_phase? {
        ConnectionPhase::Connecting => Some(ThreadConnectionStatus::Connecting),
        ConnectionPhase::Reconnecting => Some(ThreadConnectionStatus::Reconnecting),
        ConnectionPhase::Available
        | ConnectionPhase::Offline
        | ConnectionPhase::Error
        | ConnectionPhase::Unsupported => Some(ThreadConnectionStatus::Offline),
        ConnectionPhase::Connected => None,
    }
}

pub fn thread_runtime_can_archive(runtime: Option<&ThreadRuntimeSummary>) -> bool {
    match runtime.map(|runtime| runtime.status) {
        Some(RunStatus::Queued) => runtime.is_some_and(|runtime| runtime.active_run_id.is_none()),
        Some(RunStatus::Preparing | RunStatus::Starting | RunStatus::Running) => false,
        _ => true,
    }
}

pub fn delegated_child_is_working(thread: &ThreadShell) -> bool {
    thread_runtime_is_active(shell_runtime(thread).as_ref())
        && thread.blocked_on_thread_wait != Some(true)
}

pub fn shell_runtime(thread: &ThreadShell) -> Option<ThreadRuntimeSummary> {
    let park_at_idle = background_work_holds_completion(&thread.pending_background_tasks)
        && thread.status != RunStatus::Failed;
    let activity = thread.activity_run_status.flatten();
    if thread.latest_run_id.is_none() && !park_at_idle && activity.is_none() {
        return None;
    }
    Some(ThreadRuntimeSummary {
        status: if park_at_idle {
            RunStatus::Idle
        } else {
            activity.unwrap_or(thread.status)
        },
        active_run_id: thread.active_run_id.clone(),
        activity_started_at: thread.activity_run_started_at,
        provider_instance_id: thread.provider_instance_id.clone(),
        provider_name: None,
        last_error: thread.last_error.clone(),
        last_error_class: thread.last_error_class.clone(),
        last_error_code: thread.last_error_code.clone(),
        usage_limit_reset_at: thread.usage_limit_reset_at.clone(),
        updated_at: thread.updated_at,
    })
}

/// `subagentDisplay.ts` `formatSubagentDisplayTitle`.
pub fn format_subagent_display_title(title: &str) -> String {
    let display = strip_subagent_prefix(title);
    let Some(rest) = display.strip_prefix("/root/") else {
        return display.to_owned();
    };
    let trimmed = rest.strip_suffix('/').unwrap_or(rest);
    if trimmed.is_empty() || trimmed.contains("//") {
        return display.to_owned();
    }
    let Some(last) = trimmed.rsplit('/').next() else {
        return display.to_owned();
    };
    let mut name = String::new();
    let mut gap = false;
    for character in last.chars() {
        if character == '_' || character.is_whitespace() {
            gap = true;
        } else {
            if gap && !name.is_empty() {
                name.push(' ');
            }
            gap = false;
            name.push(character);
        }
    }
    let mut titled = String::with_capacity(name.len());
    let mut at_word_start = true;
    for character in name.chars() {
        if at_word_start && !character.is_whitespace() {
            titled.extend(character.to_uppercase());
        } else {
            titled.push(character);
        }
        at_word_start = character.is_whitespace();
    }
    if titled.is_empty() {
        display.to_owned()
    } else {
        titled
    }
}

fn strip_subagent_prefix(title: &str) -> &str {
    let prefix = "subagent:";
    if title.len() >= prefix.len()
        && title.is_char_boundary(prefix.len())
        && title[..prefix.len()].eq_ignore_ascii_case(prefix)
    {
        title[prefix.len()..].trim_start()
    } else {
        title
    }
}

fn link_source_is(link: &Value, source: &str) -> bool {
    link.get("source").and_then(Value::as_str) == Some(source)
}

/// `threadPullRequestsOf` without a forge registry: a legacy single link keys by its URL's host.
pub fn thread_pull_requests_of(thread: &ThreadShell) -> Vec<Value> {
    if let Some(links) = &thread.pull_requests {
        return links.clone();
    }
    let Some(linked) = thread.linked_pull_request.as_ref().filter(|v| !v.is_null()) else {
        return Vec::new();
    };
    let url = linked
        .get("url")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let host = url
        .split_once("://")
        .map(|(_, rest)| rest)
        .and_then(|rest| rest.split(['/', '?', '#']).next())
        .map(|authority| authority.rsplit('@').next().unwrap_or(authority))
        .map(|authority| authority.split(':').next().unwrap_or(authority))
        .map(str::to_lowercase)
        .filter(|host| !host.is_empty())
        .unwrap_or_else(|| "unknown".to_owned());
    vec![serde_json::json!({
        "host": host,
        "repository": linked.get("repository").and_then(Value::as_str).unwrap_or_default().trim().to_lowercase(),
        "number": linked.get("number").cloned().unwrap_or(Value::Null),
        "url": url,
        "source": "manual",
        "linkedAt": "1970-01-01T00:00:00.000Z",
        "snapshot": null,
        "stack": null,
    })]
}

/// `isThreadPullRequestDismissed`, matching tombstones by URL only.
pub fn is_thread_pull_request_dismissed(links: &[Value], url: &str) -> bool {
    let target = url.to_lowercase();
    links.iter().any(|link| {
        link_source_is(link, "stack-dismissed")
            && link
                .get("url")
                .and_then(Value::as_str)
                .is_some_and(|candidate| candidate.to_lowercase() == target)
    })
}

/// `presentThreadShell`.
pub fn present_thread_shell(
    environment_id: &str,
    thread: &Arc<ThreadShell>,
    pending_subagent_request: Option<PendingSubagentRequest>,
) -> EnvironmentThreadShell {
    let updated_at = thread.updated_at;
    let latest_run = thread
        .latest_run_id
        .as_ref()
        .map(|run_id| ThreadRunSummary {
            run_id: run_id.clone(),
            status: if thread.status == RunStatus::Idle {
                RunStatus::Completed
            } else {
                thread.status
            },
            requested_at: thread.latest_run_requested_at,
            started_at: thread.latest_run_started_at,
            completed_at: match thread.latest_run_completed_at {
                None => (thread.status == RunStatus::Idle || thread.status.is_terminal())
                    .then_some(updated_at),
                Some(completed_at) => completed_at,
            },
            assistant_message_id: None,
        });
    let runtime = shell_runtime(thread);
    let request = thread.pending_runtime_request.as_ref();
    let waits_on_user_action = background_work_needs_user_action(&thread.pending_background_tasks);
    let pending_user_input_at = thread.pending_background_tasks.iter().fold(
        request
            .filter(|request| request.kind == "user_input")
            .map(|request| iso::format(request.created_at)),
        |newest, task| match &task.needs_user_action_at {
            Some(at)
                if task.needs_user_action
                    && match &newest {
                        None => true,
                        Some(newest) => at.as_str() > newest.as_str(),
                    } =>
            {
                Some(at.clone())
            }
            _ => newest,
        },
    );
    let pull_requests = thread_pull_requests_of(thread);
    let branch_pull_request = thread
        .branch_pull_request
        .clone()
        .filter(|link| !link.is_null())
        .filter(|link| {
            let url = link.get("url").and_then(Value::as_str).unwrap_or_default();
            !is_thread_pull_request_dismissed(&pull_requests, url)
        });
    EnvironmentThreadShell {
        environment_id: environment_id.to_owned(),
        connection_phase: None,
        remote_working: false,
        id: thread.id.clone(),
        project_id: thread.project_id.clone(),
        title: if thread.lineage.is_subagent() {
            format_subagent_display_title(&thread.title)
        } else {
            thread.title.clone()
        },
        provider_instance_id: thread.provider_instance_id.clone(),
        model_selection: thread.model_selection.clone(),
        runtime_mode: thread.runtime_mode.clone(),
        interaction_mode: thread.interaction_mode.clone(),
        branch: thread.branch.clone(),
        worktree_path: thread.worktree_path.clone(),
        lineage: thread.lineage.clone(),
        forked_from: thread.forked_from.clone(),
        link_origin: thread.link_origin.clone(),
        delegated_from: thread.delegated_from.clone(),
        handoff: thread.handoff.clone(),
        workflow_run: thread.workflow_run.clone(),
        active_provider_thread_id: thread.active_provider_thread_id.clone(),
        latest_run,
        runtime,
        blocked_on_thread_wait: thread.blocked_on_thread_wait.unwrap_or(false),
        latest_user_message_at: thread.latest_user_message_at,
        latest_user_authored_message_at: thread.latest_user_authored_message_at,
        has_pending_approvals: request
            .is_some_and(|request| request.kind != "user_input" && request.kind != "auth_refresh"),
        has_pending_user_input: request.is_some_and(|request| request.kind == "user_input")
            || waits_on_user_action,
        pending_user_input_at,
        pending_subagent_request,
        pending_guest_message_count: thread.pending_guest_message_count.unwrap_or(0),
        has_actionable_proposed_plan: thread.has_actionable_proposed_plan,
        pending_background_tasks: thread.pending_background_tasks.clone(),
        running_subagent_count: thread.running_subagent_count.unwrap_or_else(|| {
            thread
                .pending_background_tasks
                .iter()
                .filter(|task| task.kind == "subagent")
                .count() as u64
        }),
        provider_instance_history: thread.provider_instance_history.clone(),
        goal: thread.goal.clone(),
        item_count: thread.item_count,
        visible_item_count: thread.visible_item_count,
        created_at: thread.created_at,
        updated_at,
        archived_at: thread.archived_at,
        settled_override: thread.settled_override,
        settled_at: thread.settled_at,
        unsettled_at: thread.unsettled_at,
        snoozed_until: thread.snoozed_until,
        snoozed_at: thread.snoozed_at,
        limit_recovery: thread.limit_recovery.clone(),
        pinned_at: thread.pinned_at,
        auto_settle_disabled_at: thread.auto_settle_disabled_at,
        pin_order_key: thread.pin_order_key.clone(),
        active_order_key: thread.active_order_key.clone(),
        active_order_at: thread.active_order_at.flatten(),
        group: thread.group.clone(),
        pull_requests,
        linked_pull_request: thread.linked_pull_request.clone().filter(|v| !v.is_null()),
        branch_pull_request,
        issues: thread.issues.clone().unwrap_or_default(),
        last_visited_at: thread.last_visited_at,
        opens: thread.opens.clone(),
        title_regeneration: thread.title_regeneration.clone(),
        deleted_at: thread.deleted_at,
        source: Arc::clone(thread),
    }
}

const THREAD_PROVIDER_STACK_LIMIT: usize = 3;

pub fn resolve_thread_provider_stack(thread: &EnvironmentThreadShell) -> Vec<String> {
    let current = thread
        .runtime
        .as_ref()
        .map_or(&thread.model_selection.instance_id, |runtime| {
            &runtime.provider_instance_id
        });
    let previous: Vec<&String> = thread
        .provider_instance_history
        .iter()
        .filter(|instance_id| *instance_id != current)
        .collect();
    let skip = previous
        .len()
        .saturating_sub(THREAD_PROVIDER_STACK_LIMIT - 1);
    previous
        .into_iter()
        .skip(skip)
        .chain(std::iter::once(current))
        .cloned()
        .collect()
}

/// `resolveThreadWorkingStartedAt`.
pub fn resolve_thread_working_started_at(
    latest_run: Option<&ThreadRunSummary>,
    runtime: Option<&ThreadRuntimeSummary>,
) -> Option<Ms> {
    if let Some(activity_started_at) = runtime.and_then(|runtime| runtime.activity_started_at) {
        return activity_started_at;
    }
    let run = latest_run?;
    if run.completed_at.is_none()
        && Some(&run.run_id) == runtime.and_then(|runtime| runtime.active_run_id.as_ref())
    {
        return run.started_at.or(run.requested_at);
    }
    None
}

pub fn working_duration_shown_ms(elapsed_ms: i64) -> i64 {
    let seconds = (elapsed_ms / 1000).max(0);
    (if seconds < 60 {
        seconds
    } else {
        seconds - seconds % 60
    }) * 1000
}

/// `formatWorkingDurationLabel`: `12s`, `4m`, `1h 5m`.
pub fn format_working_duration_label(elapsed_ms: i64) -> String {
    let seconds = elapsed_ms.div_euclid(1000).max(0);
    if seconds < 60 {
        return format!("{seconds}s");
    }
    let minutes = seconds / 60;
    if minutes < 60 {
        return format!("{minutes}m");
    }
    format!("{}h {}m", minutes / 60, minutes % 60)
}
