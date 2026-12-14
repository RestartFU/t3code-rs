use std::fmt;

use serde_json::{Map, Value};

use crate::iso;

pub type Ms = i64;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DecodeError(pub String);

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for DecodeError {}

pub(crate) type Decoded<T> = Result<T, DecodeError>;

fn error<T>(key: &str, expected: &str) -> Decoded<T> {
    Err(DecodeError(format!("{key}: expected {expected}")))
}

pub(crate) fn object<'a>(value: &'a Value, key: &str) -> Decoded<&'a Map<String, Value>> {
    value
        .as_object()
        .map_or_else(|| error(key, "an object"), Ok)
}

pub(crate) fn tri<T>(
    obj: &Map<String, Value>,
    key: &str,
    read: impl Fn(&Value) -> Option<T>,
    expected: &str,
) -> Decoded<Option<Option<T>>> {
    match obj.get(key) {
        None => Ok(None),
        Some(Value::Null) => Ok(Some(None)),
        Some(value) => read(value).map_or_else(|| error(key, expected), |v| Ok(Some(Some(v)))),
    }
}

pub(crate) fn opt<T>(
    obj: &Map<String, Value>,
    key: &str,
    read: impl Fn(&Value) -> Option<T>,
    expected: &str,
) -> Decoded<Option<T>> {
    tri(obj, key, read, expected).map(Option::flatten)
}

pub(crate) fn req<T>(
    obj: &Map<String, Value>,
    key: &str,
    read: impl Fn(&Value) -> Option<T>,
    expected: &str,
) -> Decoded<T> {
    match obj.get(key).and_then(&read) {
        Some(value) => Ok(value),
        None => error(key, expected),
    }
}

pub(crate) fn string(value: &Value) -> Option<String> {
    value.as_str().map(str::to_owned)
}

pub(crate) fn timestamp(value: &Value) -> Option<Ms> {
    value.as_str().and_then(iso::parse)
}

pub(crate) fn boolean(value: &Value) -> Option<bool> {
    value.as_bool()
}

pub(crate) fn count(value: &Value) -> Option<u64> {
    value.as_u64()
}

fn array(value: &Value) -> Option<Vec<Value>> {
    value.as_array().cloned()
}

fn strings(value: &Value) -> Option<Vec<String>> {
    value
        .as_array()?
        .iter()
        .map(|item| item.as_str().map(str::to_owned))
        .collect()
}

fn any(value: &Value) -> Option<Value> {
    Some(value.clone())
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum RunStatus {
    #[default]
    Idle,
    Preparing,
    Queued,
    Starting,
    Running,
    Waiting,
    Completed,
    Interrupted,
    Failed,
    Cancelled,
    RolledBack,
}

impl RunStatus {
    pub fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "idle" => Self::Idle,
            "preparing" => Self::Preparing,
            "queued" => Self::Queued,
            "starting" => Self::Starting,
            "running" => Self::Running,
            "waiting" => Self::Waiting,
            "completed" => Self::Completed,
            "interrupted" => Self::Interrupted,
            "failed" => Self::Failed,
            "cancelled" => Self::Cancelled,
            "rolled_back" => Self::RolledBack,
            _ => return None,
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Preparing => "preparing",
            Self::Queued => "queued",
            Self::Starting => "starting",
            Self::Running => "running",
            Self::Waiting => "waiting",
            Self::Completed => "completed",
            Self::Interrupted => "interrupted",
            Self::Failed => "failed",
            Self::Cancelled => "cancelled",
            Self::RolledBack => "rolled_back",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(
            self,
            Self::Completed | Self::Interrupted | Self::Failed | Self::Cancelled | Self::RolledBack
        )
    }
}

fn run_status(value: &Value) -> Option<RunStatus> {
    value.as_str().and_then(RunStatus::parse)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RelationshipToParent {
    Fork,
    Subagent,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lineage {
    pub parent_thread_id: Option<String>,
    pub relationship_to_parent: Option<RelationshipToParent>,
    pub root_thread_id: String,
    pub side_chat: Option<bool>,
    pub workflow_step: Option<bool>,
}

impl Lineage {
    pub fn is_listed(&self) -> bool {
        self.relationship_to_parent != Some(RelationshipToParent::Subagent)
            && self.side_chat != Some(true)
            && self.workflow_step != Some(true)
    }

    pub fn is_subagent(&self) -> bool {
        self.relationship_to_parent == Some(RelationshipToParent::Subagent)
    }

    pub fn is_side_chat(&self) -> bool {
        self.side_chat == Some(true)
    }

    fn decode(value: &Value) -> Decoded<Self> {
        let obj = object(value, "lineage")?;
        Ok(Self {
            parent_thread_id: opt(obj, "parentThreadId", string, "a thread id")?,
            relationship_to_parent: opt(
                obj,
                "relationshipToParent",
                |value| match value.as_str()? {
                    "fork" => Some(RelationshipToParent::Fork),
                    "subagent" => Some(RelationshipToParent::Subagent),
                    _ => None,
                },
                "fork or subagent",
            )?,
            root_thread_id: req(obj, "rootThreadId", string, "a thread id")?,
            side_chat: opt(obj, "sideChat", boolean, "a boolean")?,
            workflow_step: opt(obj, "workflowStep", boolean, "a boolean")?,
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ModelSelection {
    pub instance_id: String,
    pub model: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct ThreadRef {
    pub environment_id: String,
    pub thread_id: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DelegatedFrom {
    pub environment_id: String,
    pub thread_id: String,
    pub title: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandoffState {
    Pending,
    Departing,
    Departed,
    Failed,
    Other,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Handoff {
    pub state: HandoffState,
    pub environment_id: String,
    pub thread_id: Option<String>,
    pub label: String,
    pub raw: Value,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ThreadGroup {
    pub id: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingRuntimeRequest {
    pub id: String,
    pub kind: String,
    pub created_at: Ms,
    pub blocking: Option<bool>,
    pub user_only: Option<bool>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingBackgroundTask {
    pub task_id: String,
    pub kind: String,
    pub awaited: bool,
    pub needs_user_action: bool,
    pub needs_user_action_at: Option<String>,
    pub child_thread_id: Option<String>,
}

impl PendingBackgroundTask {
    fn decode(value: &Value) -> Decoded<Self> {
        let obj = object(value, "pendingBackgroundTasks[]")?;
        let kind = req(obj, "kind", string, "a task kind")?;
        let known = matches!(
            kind.as_str(),
            "subagent" | "command" | "monitor" | "background_task"
        );
        Ok(Self {
            task_id: req(obj, "taskId", string, "a task id")?,
            kind: if known {
                kind
            } else {
                "background_task".to_owned()
            },
            awaited: opt(obj, "awaited", boolean, "true")? == Some(true),
            needs_user_action: opt(obj, "needsUserAction", boolean, "true")? == Some(true),
            needs_user_action_at: opt(obj, "needsUserActionAt", string, "a time")?,
            child_thread_id: opt(obj, "childThreadId", string, "a thread id")?,
        })
    }

    pub fn holds_completion(&self) -> bool {
        self.awaited || !matches!(self.kind.as_str(), "command" | "monitor")
    }
}

pub fn background_work_holds_completion(tasks: &[PendingBackgroundTask]) -> bool {
    tasks.iter().any(PendingBackgroundTask::holds_completion)
}

pub fn background_work_needs_user_action(tasks: &[PendingBackgroundTask]) -> bool {
    tasks.iter().any(|task| task.needs_user_action)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProviderGoal {
    pub objective: String,
    pub status: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TitleRegeneration {
    pub request_id: String,
    pub started_at: Ms,
}

/// A wire `OrchestrationV2ThreadShell`. `raw` is the row as the server sent it, so fields this
/// crate does not read survive patches.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ThreadShell {
    pub raw: Value,
    pub id: String,
    pub project_id: String,
    pub title: String,
    pub created_by: Option<String>,
    pub creation_source: Option<String>,
    pub provider_instance_id: String,
    pub model_selection: ModelSelection,
    pub runtime_mode: String,
    pub interaction_mode: String,
    pub branch: Option<String>,
    pub worktree_path: Option<String>,
    pub linked_pull_request: Option<Value>,
    pub pull_requests: Option<Vec<Value>>,
    pub branch_pull_request: Option<Value>,
    pub issues: Option<Vec<Value>>,
    pub lineage: Lineage,
    pub forked_from: Option<Value>,
    pub active_provider_thread_id: Option<String>,
    pub link_origin: Option<Value>,
    pub delegated_from: Option<DelegatedFrom>,
    pub workflow_run: Option<Value>,
    pub handoff: Option<Handoff>,
    pub latest_run_id: Option<String>,
    pub latest_run_requested_at: Option<Ms>,
    pub latest_run_started_at: Option<Ms>,
    pub latest_run_completed_at: Option<Option<Ms>>,
    pub active_run_id: Option<String>,
    pub activity_run_started_at: Option<Option<Ms>>,
    pub activity_run_status: Option<Option<RunStatus>>,
    pub blocked_on_thread_wait: Option<bool>,
    pub status: RunStatus,
    pub last_error: Option<String>,
    pub last_error_class: Option<String>,
    pub last_error_code: Option<String>,
    pub usage_limit_reset_at: Option<String>,
    pub pending_runtime_request: Option<PendingRuntimeRequest>,
    pub pending_guest_message_count: Option<u64>,
    pub latest_visible_message: Option<Value>,
    pub latest_user_message_at: Option<Ms>,
    pub latest_user_authored_message_at: Option<Option<Ms>>,
    pub has_actionable_proposed_plan: bool,
    pub pending_background_tasks: Vec<PendingBackgroundTask>,
    pub running_subagent_count: Option<u64>,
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
    pub active_order_at: Option<Option<Ms>>,
    pub tags: Option<Vec<String>>,
    pub group: Option<ThreadGroup>,
    pub last_visited_at: Option<Option<Ms>>,
    pub opens: Option<Value>,
    pub title_regeneration: Option<TitleRegeneration>,
    pub deleted_at: Option<Ms>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SettledOverride {
    Settled,
    Active,
}

impl ThreadShell {
    pub fn decode(value: &Value) -> Decoded<Self> {
        let obj = object(value, "thread")?;
        let ts = "an ISO time";
        Ok(Self {
            id: req(obj, "id", string, "a thread id")?,
            project_id: req(obj, "projectId", string, "a project id")?,
            title: req(obj, "title", string, "a string")?,
            created_by: opt(obj, "createdBy", string, "an actor")?,
            creation_source: opt(obj, "creationSource", string, "a creation source")?,
            provider_instance_id: req(obj, "providerInstanceId", string, "an instance id")?,
            model_selection: {
                let selection = object(
                    obj.get("modelSelection").unwrap_or(&Value::Null),
                    "modelSelection",
                )?;
                ModelSelection {
                    instance_id: req(selection, "instanceId", string, "an instance id")?,
                    model: req(selection, "model", string, "a model")?,
                }
            },
            runtime_mode: req(obj, "runtimeMode", string, "a runtime mode")?,
            interaction_mode: req(obj, "interactionMode", string, "an interaction mode")?,
            branch: opt(obj, "branch", string, "a branch")?,
            worktree_path: opt(obj, "worktreePath", string, "a path")?,
            linked_pull_request: opt(obj, "linkedPullRequest", any, "a pull request")?,
            pull_requests: opt(obj, "pullRequests", array, "an array")?,
            branch_pull_request: opt(obj, "branchPullRequest", any, "a pull request")?,
            issues: opt(obj, "issues", array, "an array")?,
            lineage: Lineage::decode(obj.get("lineage").unwrap_or(&Value::Null))?,
            forked_from: opt(obj, "forkedFrom", any, "a fork origin")?,
            active_provider_thread_id: opt(obj, "activeProviderThreadId", string, "an id")?,
            link_origin: opt(obj, "linkOrigin", any, "a link origin")?,
            delegated_from: match obj.get("delegatedFrom") {
                None | Some(Value::Null) => None,
                Some(value) => {
                    let from = object(value, "delegatedFrom")?;
                    Some(DelegatedFrom {
                        environment_id: req(from, "environmentId", string, "an id")?,
                        thread_id: req(from, "threadId", string, "an id")?,
                        title: req(from, "title", string, "a string")?,
                    })
                }
            },
            workflow_run: opt(obj, "workflowRun", any, "a workflow origin")?,
            handoff: match obj.get("handoff") {
                None | Some(Value::Null) => None,
                Some(value) => {
                    let handoff = object(value, "handoff")?;
                    Some(Handoff {
                        state: match req(handoff, "state", string, "a handoff state")?.as_str() {
                            "pending" => HandoffState::Pending,
                            "departing" => HandoffState::Departing,
                            "departed" => HandoffState::Departed,
                            "failed" => HandoffState::Failed,
                            _ => HandoffState::Other,
                        },
                        environment_id: req(handoff, "environmentId", string, "an id")?,
                        thread_id: opt(handoff, "threadId", string, "an id")?,
                        label: opt(handoff, "label", string, "a string")?.unwrap_or_default(),
                        raw: value.clone(),
                    })
                }
            },
            latest_run_id: opt(obj, "latestRunId", string, "a run id")?,
            latest_run_requested_at: opt(obj, "latestRunRequestedAt", timestamp, ts)?,
            latest_run_started_at: opt(obj, "latestRunStartedAt", timestamp, ts)?,
            latest_run_completed_at: tri(obj, "latestRunCompletedAt", timestamp, ts)?,
            active_run_id: opt(obj, "activeRunId", string, "a run id")?,
            activity_run_started_at: tri(obj, "activityRunStartedAt", timestamp, ts)?,
            activity_run_status: tri(obj, "activityRunStatus", run_status, "a run status")?,
            blocked_on_thread_wait: opt(obj, "blockedOnThreadWait", boolean, "a boolean")?,
            status: req(obj, "status", run_status, "a thread status")?,
            last_error: opt(obj, "lastError", string, "a string")?,
            last_error_class: opt(obj, "lastErrorClass", string, "a failure class")?,
            last_error_code: opt(obj, "lastErrorCode", string, "a string")?,
            usage_limit_reset_at: opt(obj, "usageLimitResetAt", string, "a time")?,
            pending_runtime_request: match obj.get("pendingRuntimeRequest") {
                None | Some(Value::Null) => None,
                Some(value) => {
                    let request = object(value, "pendingRuntimeRequest")?;
                    Some(PendingRuntimeRequest {
                        id: req(request, "id", string, "a request id")?,
                        kind: req(request, "kind", string, "a request kind")?,
                        created_at: req(request, "createdAt", timestamp, ts)?,
                        blocking: opt(request, "blocking", boolean, "a boolean")?,
                        user_only: opt(request, "userOnly", boolean, "a boolean")?,
                    })
                }
            },
            pending_guest_message_count: opt(obj, "pendingGuestMessageCount", count, "a count")?,
            latest_visible_message: opt(obj, "latestVisibleMessage", any, "a message")?,
            latest_user_message_at: opt(obj, "latestUserMessageAt", timestamp, ts)?,
            latest_user_authored_message_at: tri(
                obj,
                "latestUserAuthoredMessageAt",
                timestamp,
                ts,
            )?,
            has_actionable_proposed_plan: req(
                obj,
                "hasActionableProposedPlan",
                boolean,
                "a boolean",
            )?,
            pending_background_tasks: match obj.get("pendingBackgroundTasks") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(tasks)) => tasks
                    .iter()
                    .map(PendingBackgroundTask::decode)
                    .collect::<Decoded<_>>()?,
                Some(_) => return error("pendingBackgroundTasks", "an array"),
            },
            running_subagent_count: opt(obj, "runningSubagentCount", count, "a count")?,
            provider_instance_history: opt(obj, "providerInstanceHistory", strings, "ids")?
                .unwrap_or_default(),
            goal: match obj.get("goal") {
                None | Some(Value::Null) => None,
                Some(value) => {
                    let goal = object(value, "goal")?;
                    Some(ProviderGoal {
                        objective: req(goal, "objective", string, "a string")?,
                        status: req(goal, "status", string, "a goal status")?,
                    })
                }
            },
            item_count: req(obj, "itemCount", count, "a count")?,
            visible_item_count: req(obj, "visibleItemCount", count, "a count")?,
            created_at: req(obj, "createdAt", timestamp, ts)?,
            updated_at: req(obj, "updatedAt", timestamp, ts)?,
            archived_at: opt(obj, "archivedAt", timestamp, ts)?,
            settled_override: opt(
                obj,
                "settledOverride",
                |value| match value.as_str()? {
                    "settled" => Some(SettledOverride::Settled),
                    "active" => Some(SettledOverride::Active),
                    _ => None,
                },
                "settled or active",
            )?,
            settled_at: opt(obj, "settledAt", timestamp, ts)?,
            unsettled_at: opt(obj, "unsettledAt", timestamp, ts)?,
            snoozed_until: opt(obj, "snoozedUntil", timestamp, ts)?,
            snoozed_at: opt(obj, "snoozedAt", timestamp, ts)?,
            limit_recovery: opt(obj, "limitRecovery", any, "a limit recovery")?,
            pinned_at: opt(obj, "pinnedAt", timestamp, ts)?,
            auto_settle_disabled_at: opt(obj, "autoSettleDisabledAt", timestamp, ts)?,
            pin_order_key: opt(obj, "pinOrderKey", string, "a key")?,
            active_order_key: opt(obj, "activeOrderKey", string, "a key")?,
            active_order_at: tri(obj, "activeOrderAt", timestamp, ts)?,
            tags: opt(obj, "tags", strings, "tags")?,
            group: match obj.get("group") {
                None | Some(Value::Null) => None,
                Some(value) => {
                    let group = object(value, "group")?;
                    Some(ThreadGroup {
                        id: req(group, "id", string, "a group id")?,
                        name: req(group, "name", string, "a group name")?,
                    })
                }
            },
            last_visited_at: tri(obj, "lastVisitedAt", timestamp, ts)?,
            opens: opt(obj, "opens", any, "opens")?,
            title_regeneration: match obj.get("titleRegeneration") {
                None | Some(Value::Null) => None,
                Some(value) => {
                    let regeneration = object(value, "titleRegeneration")?;
                    Some(TitleRegeneration {
                        request_id: req(regeneration, "requestId", string, "an id")?,
                        started_at: req(regeneration, "startedAt", timestamp, ts)?,
                    })
                }
            },
            deleted_at: opt(obj, "deletedAt", timestamp, ts)?,
            raw: value.clone(),
        })
    }

    pub fn key(&self, environment_id: &str) -> String {
        thread_key(environment_id, &self.id)
    }

    pub fn is_provider_native_subagent(&self) -> bool {
        self.lineage.is_subagent() && self.creation_source.as_deref() == Some("provider")
    }
}

/// `entities.ts` `threadKey`.
pub fn thread_key(environment_id: &str, thread_id: &str) -> String {
    format!("{environment_id}\u{0}{thread_id}")
}

/// `environment/scoped.ts` `scopedThreadKey`, also `scopedProjectKey`.
pub fn scoped_key(environment_id: &str, local_id: &str) -> String {
    format!("{environment_id}:{local_id}")
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Project {
    pub raw: Value,
    pub id: String,
    pub title: String,
    pub workspace_root: String,
    pub repository_identity: Option<Value>,
}

impl Project {
    pub fn decode(value: &Value) -> Decoded<Self> {
        let obj = object(value, "project")?;
        Ok(Self {
            id: req(obj, "id", string, "a project id")?,
            title: req(obj, "title", string, "a string")?,
            workspace_root: req(obj, "workspaceRoot", string, "a path")?,
            repository_identity: opt(obj, "repositoryIdentity", any, "an identity")?,
            raw: value.clone(),
        })
    }

    pub(crate) fn with_repository_identity(&self, identity: Option<Value>) -> Self {
        let mut raw = self.raw.clone();
        if let Some(obj) = raw.as_object_mut() {
            obj.insert(
                "repositoryIdentity".to_owned(),
                identity.clone().unwrap_or(Value::Null),
            );
        }
        Self {
            raw,
            repository_identity: identity,
            ..self.clone()
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OlderSettledCount {
    pub project_id: String,
    pub count: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OlderSettled {
    pub before: String,
    pub as_of_sequence: u64,
    pub counts: Vec<OlderSettledCount>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ShellSnapshot {
    pub schema_version: u64,
    pub snapshot_sequence: u64,
    pub projects: Vec<Project>,
    pub threads: Vec<ThreadShell>,
    pub archived_threads: Vec<ThreadShell>,
    pub older_settled: Option<OlderSettled>,
}

impl ShellSnapshot {
    pub fn decode(value: &Value) -> Decoded<Self> {
        let obj = object(value, "snapshot")?;
        let rows = |key: &str| -> Decoded<Vec<ThreadShell>> {
            match obj.get(key) {
                Some(Value::Array(rows)) => rows.iter().map(ThreadShell::decode).collect(),
                _ => error(key, "an array"),
            }
        };
        Ok(Self {
            schema_version: req(obj, "schemaVersion", count, "a version")?,
            snapshot_sequence: req(obj, "snapshotSequence", count, "a sequence")?,
            projects: match obj.get("projects") {
                Some(Value::Array(rows)) => {
                    rows.iter().map(Project::decode).collect::<Decoded<_>>()?
                }
                _ => return error("projects", "an array"),
            },
            threads: rows("threads")?,
            archived_threads: rows("archivedThreads")?,
            older_settled: match obj.get("olderSettled") {
                None => None,
                Some(value) => {
                    let older = object(value, "olderSettled")?;
                    Some(OlderSettled {
                        before: req(older, "before", string, "a time")?,
                        as_of_sequence: req(older, "asOfSequence", count, "a sequence")?,
                        counts: match older.get("counts") {
                            Some(Value::Array(counts)) => counts
                                .iter()
                                .map(|entry| {
                                    let entry = object(entry, "counts[]")?;
                                    Ok(OlderSettledCount {
                                        project_id: req(entry, "projectId", string, "an id")?,
                                        count: req(entry, "count", count, "a count")?,
                                    })
                                })
                                .collect::<Decoded<_>>()?,
                            _ => return error("counts", "an array"),
                        },
                    })
                }
            },
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location {
    Active,
    Archive,
}

#[derive(Clone, Debug, PartialEq)]
pub enum ShellStreamEvent {
    Cursor {
        sequence: u64,
    },
    ProjectUpdated {
        sequence: u64,
        project: Project,
    },
    ProjectRemoved {
        sequence: u64,
        project_id: String,
    },
    ThreadUpdated {
        sequence: u64,
        location: Location,
        thread: Box<ThreadShell>,
    },
    ThreadPatched {
        sequence: u64,
        location: Location,
        thread_id: String,
        patch: Map<String, Value>,
    },
    ThreadRemoved {
        sequence: u64,
        location: Location,
        thread_id: String,
    },
}

impl ShellStreamEvent {
    pub fn sequence(&self) -> u64 {
        match self {
            Self::Cursor { sequence }
            | Self::ProjectUpdated { sequence, .. }
            | Self::ProjectRemoved { sequence, .. }
            | Self::ThreadUpdated { sequence, .. }
            | Self::ThreadPatched { sequence, .. }
            | Self::ThreadRemoved { sequence, .. } => *sequence,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub enum ShellStreamItem {
    Synchronized {
        through_sequence: Option<u64>,
    },
    SnapshotRequired,
    Snapshot {
        snapshot: Box<ShellSnapshot>,
        resolved_repository_identity_roots: Option<Vec<String>>,
    },
    Event(ShellStreamEvent),
}

impl ShellStreamItem {
    /// Decodes an `orchestration.subscribeShell` item in its plain (non-compact) wire form.
    pub fn decode(value: &Value) -> Decoded<Self> {
        let obj = object(value, "item")?;
        if obj.get("compactShell") == Some(&Value::Bool(true))
            || obj.get("idTable") == Some(&Value::Bool(true))
        {
            return Err(DecodeError(
                "the compact shell wire form is not supported".to_owned(),
            ));
        }
        let kind = req(obj, "kind", string, "an item kind")?;
        let sequence = || req(obj, "sequence", count, "a sequence");
        let location = || {
            req(
                obj,
                "location",
                |value| match value.as_str()? {
                    "active" => Some(Location::Active),
                    "archive" => Some(Location::Archive),
                    _ => None,
                },
                "active or archive",
            )
        };
        Ok(match kind.as_str() {
            "synchronized" => Self::Synchronized {
                through_sequence: opt(obj, "throughSequence", count, "a sequence")?,
            },
            "snapshot-required" => Self::SnapshotRequired,
            "snapshot" => Self::Snapshot {
                snapshot: Box::new(ShellSnapshot::decode(
                    obj.get("snapshot").unwrap_or(&Value::Null),
                )?),
                resolved_repository_identity_roots: opt(
                    obj,
                    "resolvedRepositoryIdentityRoots",
                    strings,
                    "roots",
                )?,
            },
            "cursor" => Self::Event(ShellStreamEvent::Cursor {
                sequence: sequence()?,
            }),
            "project.updated" => Self::Event(ShellStreamEvent::ProjectUpdated {
                sequence: sequence()?,
                project: Project::decode(obj.get("project").unwrap_or(&Value::Null))?,
            }),
            "project.removed" => Self::Event(ShellStreamEvent::ProjectRemoved {
                sequence: sequence()?,
                project_id: req(obj, "projectId", string, "a project id")?,
            }),
            "thread.updated" => Self::Event(ShellStreamEvent::ThreadUpdated {
                sequence: sequence()?,
                location: location()?,
                thread: Box::new(ThreadShell::decode(
                    obj.get("thread").unwrap_or(&Value::Null),
                )?),
            }),
            "thread.patched" => Self::Event(ShellStreamEvent::ThreadPatched {
                sequence: sequence()?,
                location: location()?,
                thread_id: req(obj, "threadId", string, "a thread id")?,
                patch: object(obj.get("patch").unwrap_or(&Value::Null), "patch")?.clone(),
            }),
            "thread.removed" => Self::Event(ShellStreamEvent::ThreadRemoved {
                sequence: sequence()?,
                location: location()?,
                thread_id: req(obj, "threadId", string, "a thread id")?,
            }),
            other => return Err(DecodeError(format!("unknown shell item kind {other}"))),
        })
    }
}
