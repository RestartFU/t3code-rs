use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::json::{
    arr, i, id, is_true, iso_of, kind, ordinal, present, run_id, s, status, trimmed,
};
use crate::projection::{ProjectedRow, ThreadProjection};
use crate::tools::{
    classify_tool_activity, collect_tool_file_paths, format_read_tool_label,
    format_search_tool_label, format_tokens, ToolActivityAction,
};
use crate::visibility::is_work_active;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolLifecycleStatus {
    Idle,
    InProgress,
    Completed,
    Failed,
    Declined,
    Stopped,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    Thinking,
    Tool,
    Info,
    Error,
}

/// `WorkLogEntry`: one tool call, thought or notice.
#[derive(Clone, Debug, PartialEq)]
pub struct WorkLogEntry {
    pub id: String,
    pub created_at: String,
    pub run_id: Option<String>,
    pub label: String,
    pub detail: Option<String>,
    pub command: Option<String>,
    pub changed_files: Option<Vec<String>>,
    pub tone: Tone,
    pub tool_title: Option<String>,
    pub item_type: Option<String>,
    pub tool_lifecycle_status: Option<ToolLifecycleStatus>,
    pub source_activity_kind: Option<&'static str>,
    pub question_answer: Option<Value>,
    pub tool_data: Option<Value>,
    pub tool_source: Option<Value>,
    pub tool_icon: Option<Value>,
    pub viewed_image_path: Option<String>,
    /// The turn item (`structuredPayload`).
    pub item: Option<Value>,
    pub projected: Option<ProjectedRow>,
}

impl WorkLogEntry {
    pub fn item_type_is(&self, value: &str) -> bool {
        self.item_type.as_deref() == Some(value)
    }

    pub fn projected_item(&self) -> Option<&Value> {
        self.projected.as_ref().map(|row| &row.item)
    }

    pub fn tool_source_key(&self) -> Option<&str> {
        self.tool_source
            .as_ref()
            .and_then(|source| s(source, "key"))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

/// `ChatMessage`.
#[derive(Clone, Debug, PartialEq)]
pub struct ChatMessage {
    pub id: String,
    pub role: Role,
    pub text: String,
    pub attachments: Vec<Value>,
    pub run_id: Option<String>,
    pub streaming: bool,
    pub created_by: Option<String>,
    pub creation_source: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    pub input_intent: Option<String>,
    pub context: Option<Value>,
    pub scheduled_task_id: Option<String>,
    pub sender_thread_id: Option<String>,
    pub idle_compaction: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ProposedPlan {
    pub id: String,
    pub run_id: Option<String>,
    pub plan_markdown: String,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TimelineAttempt {
    pub id: String,
    pub run_id: String,
    pub status: String,
    pub completed_at: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
#[allow(clippy::large_enum_variant)]
pub enum TimelineEntryKind {
    Message {
        message: ChatMessage,
        projected: Option<ProjectedRow>,
    },
    ProposedPlan(ProposedPlan),
    Work(WorkLogEntry),
    Event(ProjectedRow),
}

/// `TimelineEntry` (`session-logic.ts`).
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineEntry {
    pub id: String,
    pub created_at: String,
    pub kind: TimelineEntryKind,
    pub attempt: Option<TimelineAttempt>,
    pub history_ordinal: Option<i64>,
}

impl TimelineEntry {
    pub fn message(&self) -> Option<&ChatMessage> {
        match &self.kind {
            TimelineEntryKind::Message { message, .. } => Some(message),
            _ => None,
        }
    }

    pub fn work(&self) -> Option<&WorkLogEntry> {
        match &self.kind {
            TimelineEntryKind::Work(entry) => Some(entry),
            _ => None,
        }
    }

    pub fn event(&self) -> Option<&ProjectedRow> {
        match &self.kind {
            TimelineEntryKind::Event(row) => Some(row),
            _ => None,
        }
    }

    pub fn message_projected(&self) -> Option<&ProjectedRow> {
        match &self.kind {
            TimelineEntryKind::Message { projected, .. } => projected.as_ref(),
            _ => None,
        }
    }

    pub fn is_message_from(&self, role: Role) -> bool {
        self.message().is_some_and(|message| message.role == role)
    }

    pub fn event_item_type(&self) -> Option<&str> {
        self.event().map(|row| kind(&row.item))
    }
}

pub fn projected_item_created_at(item: &Value) -> String {
    iso_of(item, "startedAt")
        .or_else(|| iso_of(item, "updatedAt"))
        .unwrap_or_default()
}

fn projected_work_entry_status(item: &Value) -> Option<ToolLifecycleStatus> {
    Some(match status(item) {
        "pending" | "running" | "waiting" => ToolLifecycleStatus::InProgress,
        "completed" => ToolLifecycleStatus::Completed,
        "idle" => ToolLifecycleStatus::Idle,
        "failed" => ToolLifecycleStatus::Failed,
        "cancelled" | "interrupted" => {
            if s(item, "toolNonExecutionKind") == Some("declined") {
                ToolLifecycleStatus::Declined
            } else {
                ToolLifecycleStatus::Stopped
            }
        }
        _ => return None,
    })
}

fn projected_work_entry_tone(item: &Value) -> Tone {
    match kind(item) {
        "reasoning" => Tone::Thinking,
        "command_execution" | "file_change" | "file_search" | "web_search" | "dynamic_tool"
        | "subagent" | "thread_created" | "user_input_request" | "approval_request" => Tone::Tool,
        _ => Tone::Info,
    }
}

fn retry_progress(retry: &Value) -> String {
    let attempt = i(retry, "attempt").unwrap_or(0);
    match i(retry, "maxAttempts") {
        Some(max) => format!("{attempt}/{max}"),
        None => attempt.to_string(),
    }
}

fn provider_error_presentation(item: &Value) -> (String, String) {
    let failure = item.get("failure").unwrap_or(&Value::Null);
    let usage_limit = s(failure, "class") == Some("usage_limit");
    let message = s(failure, "message").unwrap_or("").to_owned();
    let Some(retry) = item.get("retry").filter(|r| r.is_object()) else {
        let label = if usage_limit {
            "Usage limit reached".to_owned()
        } else {
            trimmed(s(item, "title"))
                .unwrap_or("Provider error")
                .to_owned()
        };
        return (label, message);
    };
    let progress = retry_progress(retry);
    let label = match status(item) {
        "running" => format!("Retrying provider ({progress})"),
        "completed" => format!("Provider recovered ({progress} retries)"),
        "failed" if usage_limit => format!("Usage limit reached after {progress} retries"),
        "failed" => format!("Provider error after {progress} retries"),
        _ => format!("Provider retry stopped ({progress})"),
    };
    let delay = i(retry, "retryDelayMs").filter(|ms| status(item) == "running" && *ms > 0);
    let retry_delay = match delay {
        Some(ms) if ms < 1_000 => format!(" Retrying in {ms}ms."),
        Some(ms) => {
            let seconds = format!("{:.1}", ms as f64 / 1_000.0);
            format!(
                " Retrying in {}s.",
                seconds.strip_suffix(".0").unwrap_or(&seconds)
            )
        }
        None => String::new(),
    };
    (label, format!("{message}{retry_delay}"))
}

/// `contextCompactionTokenCounts`: (before, after).
pub fn context_compaction_token_counts(item: &Value) -> Option<(String, String)> {
    if status(item) == "running" {
        return None;
    }
    let before = item.get("beforeTokenCount").and_then(Value::as_f64)?;
    let after = item.get("afterTokenCount").and_then(Value::as_f64)?;
    Some((format_tokens(before), format_tokens(after)))
}

/// `contextCompactionLabel`.
pub fn context_compaction_label(item: &Value) -> String {
    match status(item) {
        "failed" => return "Context compaction failed".to_owned(),
        "cancelled" | "interrupted" => return "Context compaction stopped".to_owned(),
        status if is_work_active(status) => return "Compacting context".to_owned(),
        _ => {}
    }
    match context_compaction_token_counts(item) {
        Some((before, after)) => format!("Context compacted {before} → {after} tokens"),
        None => "Context compacted".to_owned(),
    }
}

fn tool_source_of(item: &Value) -> Option<Value> {
    let source = item.get("toolSource")?;
    let valid = trimmed(s(source, "key")).is_some()
        && trimmed(s(source, "name")).is_some()
        && matches!(
            s(source, "kind"),
            Some("browser" | "computer" | "integration")
        );
    valid.then(|| source.clone())
}

fn tool_icon_of(item: &Value) -> Option<Value> {
    item.get("toolIcon")
        .filter(|icon| matches!(s(icon, "_tag"), Some("website" | "native-app")))
        .cloned()
}

fn joined_patterns(item: &Value) -> Option<String> {
    let patterns: Vec<&str> = arr(item, "patterns")
        .iter()
        .filter_map(Value::as_str)
        .collect();
    (!patterns.is_empty()).then(|| patterns.join(", "))
}

/// `projectedWorkEntry`.
pub fn projected_work_entry(row: &ProjectedRow) -> WorkLogEntry {
    let item = &row.item;
    let title = trimmed(s(item, "title")).map(str::to_owned);
    let mut entry = WorkLogEntry {
        id: id(item).unwrap_or("").to_owned(),
        created_at: projected_item_created_at(item),
        run_id: run_id(item).map(str::to_owned),
        label: String::new(),
        detail: None,
        command: None,
        changed_files: None,
        tone: projected_work_entry_tone(item),
        tool_title: None,
        item_type: Some(kind(item).to_owned()),
        tool_lifecycle_status: projected_work_entry_status(item),
        source_activity_kind: None,
        question_answer: None,
        tool_data: None,
        tool_source: tool_source_of(item),
        tool_icon: tool_icon_of(item),
        viewed_image_path: trimmed(s(item, "viewedImagePath")).map(str::to_owned),
        item: Some(item.clone()),
        projected: Some(row.clone()),
    };
    let or_title = |fallback: String| title.clone().unwrap_or(fallback);
    match kind(item) {
        "thread_created" => entry.label = "Created thread".to_owned(),
        "compaction" => {
            entry.label = context_compaction_label(item);
            entry.source_activity_kind = Some("context-compaction");
            entry.detail = trimmed_nonempty(s(item, "summary"));
        }
        "reasoning" => {
            entry.label = or_title("Thinking".to_owned());
            entry.detail = trimmed_nonempty(s(item, "text"));
        }
        "command_execution" => {
            entry.label = or_title("Ran command".to_owned());
            entry.command = s(item, "input").map(str::to_owned);
            entry.tool_title = Some(or_title("Command".to_owned()));
            entry.tool_data = Some(item.clone());
        }
        "file_change" => {
            let changes = arr(item, "changes");
            entry.label = or_title(if changes.len() > 1 {
                format!("Changed {} files", changes.len())
            } else {
                format!("Changed {}", s(item, "fileName").unwrap_or(""))
            });
            entry.changed_files = Some(if changes.is_empty() {
                vec![s(item, "fileName").unwrap_or("").to_owned()]
            } else {
                changes
                    .iter()
                    .map(|change| s(change, "path").unwrap_or("").to_owned())
                    .collect()
            });
            entry.tool_title = Some(or_title("File change".to_owned()));
            entry.tool_data = Some(item.clone());
        }
        "file_search" => {
            entry.label = title
                .clone()
                .or_else(|| format_search_tool_label(item.as_object()))
                .unwrap_or_else(|| "Searched files".to_owned());
            entry.detail = trimmed_nonempty(s(item, "pattern"));
            entry.tool_title = Some(or_title("File search".to_owned()));
            entry.tool_data = Some(item.clone());
        }
        "web_search" => {
            entry.label = or_title("Searched the web".to_owned());
            entry.detail = joined_patterns(item);
            entry.tool_title = Some(or_title("Web search".to_owned()));
            entry.tool_data = Some(item.clone());
        }
        "checkpoint" => {
            entry.label = or_title("Checkpoint captured".to_owned());
            entry.changed_files = Some(
                arr(item, "files")
                    .iter()
                    .map(|file| s(file, "path").unwrap_or("").to_owned())
                    .collect(),
            );
            entry.tool_data = Some(item.clone());
        }
        "system_notice" => {
            entry.label = s(item, "message").unwrap_or("").to_owned();
            if s(item, "level") != Some("info") {
                entry.source_activity_kind = Some("runtime.warning");
            }
        }
        "error" => {
            let (label, detail) = provider_error_presentation(item);
            entry.label = label;
            entry.detail = Some(detail);
            let usage_limit = item
                .get("failure")
                .is_some_and(|failure| s(failure, "class") == Some("usage_limit"));
            if usage_limit && status(item) != "completed" {
                entry.source_activity_kind = Some("runtime.warning");
            } else if !present(item, "retry") {
                entry.source_activity_kind = Some("runtime.error");
            }
            entry.tool_data = Some(item.clone());
        }
        "dynamic_tool" => {
            let input = item.get("input").cloned().unwrap_or(Value::Null);
            let tool_name = s(item, "toolName");
            let mut data = serde_json::Map::new();
            if let Some(name) = tool_name {
                data.insert("toolName".into(), Value::from(name));
            }
            data.insert("input".into(), input.clone());
            let classified = classify_tool_activity(Some("dynamic_tool_call"), None, Some(&data));
            let read_path = collect_tool_file_paths(&serde_json::json!({ "input": input }))
                .into_iter()
                .next();
            let mut input_only = serde_json::Map::new();
            input_only.insert("input".into(), input.clone());
            entry.label = title.clone().unwrap_or_else(|| match classified {
                ToolActivityAction::Read => {
                    format_read_tool_label(read_path.as_deref().unwrap_or(""), 0)
                }
                ToolActivityAction::Search => format_search_tool_label(Some(&input_only))
                    .or_else(|| tool_name.map(str::to_owned))
                    .unwrap_or_else(|| "Tool call".to_owned()),
                _ => tool_name.unwrap_or("Tool call").to_owned(),
            });
            entry.tool_title = Some(
                title
                    .clone()
                    .or_else(|| tool_name.map(str::to_owned))
                    .unwrap_or_else(|| "Tool".to_owned()),
            );
            entry.tool_data = Some(serde_json::json!({
                "input": input,
                "output": item.get("output").cloned().unwrap_or(Value::Null),
            }));
        }
        "todo_list" => {
            let steps = arr(item, "steps");
            let done = steps
                .iter()
                .filter(|step| status(step) == "completed")
                .count();
            let current = steps
                .iter()
                .find(|step| status(step) == "running")
                .or_else(|| steps.iter().find(|step| status(step) == "pending"));
            entry.label = match current {
                Some(step) => format!(
                    "Tasks {done}/{} · {}",
                    steps.len(),
                    s(step, "text").unwrap_or("")
                ),
                None => format!("Tasks {done}/{}", steps.len()),
            };
        }
        "approval_request" => {
            entry.label = or_title("Approval requested".to_owned());
            entry.detail = s(item, "prompt")
                .or_else(|| s(item, "requestKind"))
                .map(str::to_owned);
            entry.tool_data = Some(item.clone());
        }
        "user_input_request" => {
            let answer = item.get("questionAnswer").filter(|v| !v.is_null()).cloned();
            entry.label = or_title(if answer.is_some() {
                "Answered questions".to_owned()
            } else {
                "Input requested".to_owned()
            });
            entry.question_answer = answer;
            entry.tool_data = Some(item.clone());
        }
        other => {
            entry.label = or_title(other.replace('_', " "));
            entry.tool_data = Some(item.clone());
        }
    }
    entry
}

fn trimmed_nonempty(value: Option<&str>) -> Option<String> {
    value.filter(|s| !s.is_empty()).map(str::to_owned)
}

const WORKSPACE_PREPARATION_INPUT: &str = "Preparing workspace";

pub fn turn_item_is_workspace_preparation(item: &Value) -> bool {
    (kind(item) == "command_execution" && s(item, "input") == Some(WORKSPACE_PREPARATION_INPUT))
        || (status(item) == "cancelled"
            && (matches!(kind(item), "run_interrupt_request" | "run_interrupt_result")
                || (kind(item) == "error"
                    && item
                        .get("failure")
                        .is_some_and(|f| s(f, "code") == Some("workspace_preparation_failed")))))
}

pub fn turn_item_is_withdrawn_reply(item: &Value) -> bool {
    kind(item) == "assistant_message"
        && status(item) == "cancelled"
        && s(item, "text").unwrap_or("").is_empty()
        && arr(item, "attachments").is_empty()
}

const STANDALONE_ITEM_TYPES: &[&str] = &[
    "fork",
    "handoff",
    "run_interrupt_request",
    "run_interrupt_result",
    "secret_request",
    "feedback_request",
    "handoff_request",
    "link_request",
    "subagent",
];

const PERSISTENT_RESOURCE_ITEM_TYPES: &[&str] = &[
    "fork",
    "thread_created",
    "secret_request",
    "feedback_request",
    "handoff_request",
    "link_request",
];

pub fn timeline_entry_is_persistent_resource_card(entry: &TimelineEntry) -> bool {
    entry
        .event_item_type()
        .is_some_and(|t| PERSISTENT_RESOURCE_ITEM_TYPES.contains(&t))
}

fn opt_string(item: &Value, key: &str) -> Option<String> {
    s(item, key).map(str::to_owned)
}

fn chat_message(item: &Value, created_at: &str) -> ChatMessage {
    let user = kind(item) == "user_message";
    ChatMessage {
        id: s(item, "messageId").unwrap_or("").to_owned(),
        role: if user { Role::User } else { Role::Assistant },
        text: s(item, "text").unwrap_or("").to_owned(),
        attachments: arr(item, "attachments").to_vec(),
        run_id: run_id(item).map(str::to_owned),
        streaming: !user && is_true(item, "streaming"),
        created_by: user.then(|| opt_string(item, "createdBy")).flatten(),
        creation_source: user.then(|| opt_string(item, "creationSource")).flatten(),
        created_at: created_at.to_owned(),
        updated_at: iso_of(item, "updatedAt").unwrap_or_default(),
        input_intent: user.then(|| opt_string(item, "inputIntent")).flatten(),
        context: user
            .then(|| item.get("context").filter(|v| !v.is_null()).cloned())
            .flatten(),
        scheduled_task_id: user.then(|| opt_string(item, "scheduledTaskId")).flatten(),
        sender_thread_id: user.then(|| opt_string(item, "senderThreadId")).flatten(),
        idle_compaction: user.then(|| opt_string(item, "idleCompaction")).flatten(),
    }
}

struct AttemptResolver<'a> {
    by_root: HashMap<&'a str, &'a Value>,
    nodes: HashMap<&'a str, &'a Value>,
}

impl<'a> AttemptResolver<'a> {
    fn new(attempts: &'a [Value], nodes: &'a [Value]) -> Self {
        Self {
            by_root: attempts
                .iter()
                .filter_map(|attempt| s(attempt, "rootNodeId").map(|root| (root, attempt)))
                .collect(),
            nodes: nodes
                .iter()
                .filter_map(|node| id(node).map(|id| (id, node)))
                .collect(),
        }
    }

    fn resolve(&self, item: &Value) -> Option<TimelineAttempt> {
        let run = run_id(item)?;
        let mut node_id = s(item, "nodeId");
        let mut visited = HashSet::new();
        while let Some(current) = node_id {
            if !visited.insert(current) {
                break;
            }
            if let Some(attempt) = self.by_root.get(current).filter(|a| run_id(a) == Some(run)) {
                return Some(timeline_attempt(attempt));
            }
            let node = self.nodes.get(current)?;
            if let Some(attempt) = s(node, "rootNodeId")
                .and_then(|root| self.by_root.get(root))
                .filter(|a| run_id(a) == Some(run))
            {
                return Some(timeline_attempt(attempt));
            }
            node_id = s(node, "parentNodeId");
        }
        None
    }
}

fn timeline_attempt(attempt: &Value) -> TimelineAttempt {
    TimelineAttempt {
        id: id(attempt).unwrap_or("").to_owned(),
        run_id: run_id(attempt).unwrap_or("").to_owned(),
        status: status(attempt).to_owned(),
        completed_at: iso_of(attempt, "completedAt"),
    }
}

/// `deriveTimelineEntriesFromVisibleTurnItems`, for the committed rows of a projection.
pub fn derive_timeline_entries(projection: &ThreadProjection) -> Vec<TimelineEntry> {
    let resolver = AttemptResolver::new(&projection.attempts, &projection.nodes);
    let plan_by_id: HashMap<&str, &Value> = projection
        .plans
        .iter()
        .filter_map(|plan| id(plan).map(|id| (id, plan)))
        .collect();
    let folded_answer_runs: HashMap<String, Option<&str>> = projection
        .visible_turn_items
        .iter()
        .filter(|row| kind(&row.item) == "user_input_request")
        .filter_map(|row| {
            let answer = row.item.get("questionAnswer").filter(|v| !v.is_null())?;
            Some((
                format!("async-answer:{}", s(answer, "requestId").unwrap_or("")),
                run_id(&row.item),
            ))
        })
        .collect();
    let mut entries = Vec::new();
    for row in &projection.visible_turn_items {
        let item = &row.item;
        if turn_item_is_workspace_preparation(item) && !present(item, "deferredWork") {
            continue;
        }
        if kind(item) == "checkpoint" || turn_item_is_withdrawn_reply(item) {
            continue;
        }
        if kind(item) == "user_message" {
            if s(item, "inputIntent") == Some("queued_turn") && status(item) == "pending" {
                continue;
            }
            if let Some(answer_run) = folded_answer_runs.get(s(item, "messageId").unwrap_or("")) {
                if *answer_run == run_id(item) {
                    continue;
                }
            }
        }
        let created_at = projected_item_created_at(item);
        let attempt = resolver.resolve(item);
        let item_id = id(item).unwrap_or("").to_owned();
        let push = |entries: &mut Vec<TimelineEntry>,
                    id: String,
                    kind: TimelineEntryKind,
                    history_ordinal: Option<i64>| {
            entries.push(TimelineEntry {
                id,
                created_at: created_at.clone(),
                kind,
                attempt: attempt.clone(),
                history_ordinal,
            });
        };
        match kind(item) {
            "notification" => {
                let entry = WorkLogEntry {
                    id: item_id.clone(),
                    created_at: created_at.clone(),
                    run_id: run_id(item).map(str::to_owned),
                    label: s(item, "summary").unwrap_or("").to_owned(),
                    detail: None,
                    command: None,
                    changed_files: None,
                    tone: Tone::Info,
                    tool_title: None,
                    item_type: Some("notification".to_owned()),
                    tool_lifecycle_status: None,
                    source_activity_kind: None,
                    question_answer: None,
                    tool_data: None,
                    tool_source: None,
                    tool_icon: None,
                    viewed_image_path: None,
                    item: Some(item.clone()),
                    projected: Some(row.clone()),
                };
                push(&mut entries, item_id, TimelineEntryKind::Work(entry), None);
            }
            "user_message" | "assistant_message" => {
                let message = chat_message(item, &created_at);
                push(
                    &mut entries,
                    message.id.clone(),
                    TimelineEntryKind::Message {
                        message,
                        projected: Some(row.clone()),
                    },
                    None,
                );
            }
            "proposed_plan" => {
                let plan_id = s(item, "planId").unwrap_or("");
                let plan_status = plan_by_id
                    .get(plan_id)
                    .filter(|plan| s(plan, "kind") == Some("proposed_plan"))
                    .map_or("active", |plan| status(plan));
                let plan = ProposedPlan {
                    id: plan_id.to_owned(),
                    run_id: run_id(item).map(str::to_owned),
                    plan_markdown: s(item, "markdown").unwrap_or("").to_owned(),
                    status: plan_status.to_owned(),
                    created_at: created_at.clone(),
                    updated_at: iso_of(item, "updatedAt").unwrap_or_default(),
                };
                push(
                    &mut entries,
                    item_id,
                    TimelineEntryKind::ProposedPlan(plan),
                    Some(ordinal(item)),
                );
            }
            t if STANDALONE_ITEM_TYPES.contains(&t) => {
                push(
                    &mut entries,
                    item_id,
                    TimelineEntryKind::Event(row.clone()),
                    None,
                );
            }
            _ => {
                push(
                    &mut entries,
                    item_id,
                    TimelineEntryKind::Work(projected_work_entry(row)),
                    None,
                );
            }
        }
    }
    entries
}
