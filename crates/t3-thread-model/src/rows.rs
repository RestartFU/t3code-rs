use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::entries::{
    context_compaction_token_counts, ChatMessage, ProposedPlan, Role, TimelineEntry,
    TimelineEntryKind, ToolLifecycleStatus, WorkLogEntry,
};
use crate::folds::{
    default_fold_run_id, derive_active_visual_response_run_ids,
    derive_fold_retained_assistant_entry_ids, derive_in_flight_steer_answer_ids,
    derive_standalone_trailing_work_entry_ids, derive_superseded_attempt_folds,
    derive_terminal_assistant_message_ids, derive_turn_folds, derive_unsettled_run_id,
    failed_timeline_run_ids, group_timeline_entries_by_turn, is_live_subagent_item,
    is_steer_message, last_response_boundary_index, live_subagent_card_entry_ids,
    retained_assistant_reply_entry_ids, running_subagents_at_run_tail,
    separate_subagent_wake_run_ids, timeline_entry_is_compaction, timeline_entry_run_id,
    timeline_entry_starts_response, waiting_on_subagents_label, without_superseded_blank_replies,
    LatestRun, TurnFoldInput, INLINE_AGENT_LIMIT,
};
use crate::json::{kind, run_id, s, status};
use crate::presentation::{
    single_tool_call_label, summarize_tool_group, tool_group_action, tool_group_summary_kind,
    work_entry_display_indicates_tool_failure, work_entry_hidden_by_tool_call_visibility,
    work_entry_indicates_tool_success, work_entry_is_active_turn_activity,
    work_entry_is_visible_in_group, work_log_entry_is_tool_like, ToolCallVisibility,
    ToolGroupAction,
};
use crate::projection::ProjectedRow;
use crate::visibility::is_work_active;

pub const LIVE_ACTIVITY_ROW_ID: &str = "live-activity-row";
pub const WORKING_INDICATOR_ROW_ID: &str = "working-indicator-row";

/// Everything `deriveMessagesTimelineRows` reads. The `expanded_*` sets are the UI's disclosure state.
#[derive(Clone, Debug, Default)]
pub struct TimelineRowsInput {
    pub timeline_entries: Vec<TimelineEntry>,
    pub pending_approval_request_ids: HashSet<String>,
    pub latest_run: Option<LatestRun>,
    pub running_run_id: Option<String>,
    pub expanded_run_ids: HashSet<String>,
    /// Child thread ids of subagents waiting on an approval or user input.
    pub subagent_request_thread_ids: HashSet<String>,
    pub expanded_attempt_ids: HashSet<String>,
    pub expanded_work_group_ids: HashSet<String>,
    pub is_working: bool,
    pub runless_work_active: bool,
    pub active_turn_started_at: Option<String>,
    pub tool_call_visibility: ToolCallVisibility,
    pub revealed_message_id: Option<String>,
    /// Times the working row's label.
    pub now_ms: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkingAgents {
    pub running: usize,
    pub group_id: String,
    pub expanded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AgentDisclosure {
    pub group_id: String,
    pub count: usize,
    pub expanded: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CompactionRow {
    pub label: String,
    pub token_counts: Option<(String, String)>,
    pub active: bool,
    /// Replaces "Context compacted" when T3 Code compacted without being asked.
    pub title: Option<String>,
    pub compacted: bool,
    pub failed: bool,
    pub failure: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct MessageRow {
    pub message: ChatMessage,
    pub projected: Option<ProjectedRow>,
    pub show_assistant_meta: bool,
    pub assistant_meta_below: bool,
    pub suppress_empty_response: bool,
    pub show_assistant_copy_button: bool,
    pub assistant_copy_streaming: bool,
    pub grouped_with_next: bool,
    pub grouped_with_previous: bool,
    pub continues_steer: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RowContent {
    /// One work entry, a group shown inline, or (`is_expanded_tool_group`) an opened group's details.
    Work {
        entries: Vec<WorkLogEntry>,
        is_expanded_tool_group: bool,
        display_label: Option<String>,
    },
    /// The running tool group; label it with `live_work_entry_label(entry, root, active)`.
    WorkLive {
        entry: Box<WorkLogEntry>,
        entries: Vec<WorkLogEntry>,
        group_id: String,
        expanded: bool,
        active: bool,
        thought: Option<Box<WorkLogEntry>>,
    },
    /// "Working for 12s", or "Working..." before the turn has a start time.
    Working {
        label: String,
        agents: Option<WorkingAgents>,
        compacting: bool,
    },
    /// "Thinking", or `label` while the run only waits on subagents.
    Thinking {
        label: Option<String>,
        group_id: Option<String>,
        expanded: bool,
    },
    /// A collapsed tool group: "Ran 2 commands and read 3 files".
    WorkToggle {
        run_id: Option<String>,
        group_id: String,
        hidden_count: usize,
        expanded: bool,
        summary: String,
        summary_kind: &'static str,
        tool_icon: Option<Value>,
        tool_source_key: Option<String>,
        has_failure: bool,
    },
    /// "Worked for 12s" over a settled turn's folded work.
    TurnFold {
        run_id: String,
        label: String,
        expanded: bool,
        agents_running: Option<usize>,
        deferred_work_item_ids: Vec<String>,
    },
    /// "Superseded attempt" over an attempt a steer replaced.
    AttemptFold {
        run_id: String,
        attempt_id: String,
        label: String,
        expanded: bool,
        deferred_work_item_ids: Vec<String>,
    },
    ContextCompaction(CompactionRow),
    Message(Box<MessageRow>),
    /// The footer (copy button, meta) of an assistant reply, below its run's trailing tool rows.
    AssistantMeta {
        message: Box<ChatMessage>,
        projected: Option<ProjectedRow>,
        show_assistant_copy_button: bool,
        assistant_copy_streaming: bool,
    },
    /// A card: subagents, interrupts, forks, handoffs, requests.
    Event {
        projected: ProjectedRow,
        subagents: Vec<ProjectedRow>,
        agent_disclosure: Option<AgentDisclosure>,
        resource_summary: bool,
    },
    ProposedPlan(ProposedPlan),
}

/// `MessagesTimelineRow`.
#[derive(Clone, Debug, PartialEq)]
pub struct TimelineRow {
    pub id: String,
    pub created_at: Option<String>,
    pub content: RowContent,
    pub continues_work_log: bool,
    pub history_end_ordinal: Option<i64>,
}

impl TimelineRow {
    fn new(id: impl Into<String>, created_at: Option<String>, content: RowContent) -> Self {
        Self {
            id: id.into(),
            created_at,
            content,
            continues_work_log: false,
            history_end_ordinal: None,
        }
    }

    fn with_ordinal(mut self, ordinal: Option<i64>) -> Self {
        self.history_end_ordinal = ordinal;
        self
    }

    pub fn kind(&self) -> &'static str {
        match &self.content {
            RowContent::Work { .. } => "work",
            RowContent::WorkLive { .. } => "work-live",
            RowContent::Working { .. } => "working",
            RowContent::Thinking { .. } => "thinking",
            RowContent::WorkToggle { .. } => "work-toggle",
            RowContent::TurnFold { .. } => "turn-fold",
            RowContent::AttemptFold { .. } => "attempt-fold",
            RowContent::ContextCompaction(_) => "context-compaction",
            RowContent::Message(_) => "message",
            RowContent::AssistantMeta { .. } => "assistant-meta",
            RowContent::Event { .. } => "event",
            RowContent::ProposedPlan(_) => "proposed-plan",
        }
    }

    /// `timelineRowHistoryEndOrdinal`.
    pub fn history_end_ordinal(&self) -> Option<i64> {
        match &self.content {
            RowContent::Message(row) => row.projected.as_ref().map(ProjectedRow::ordinal),
            RowContent::Event {
                projected,
                subagents,
                ..
            } => Some(subagents.last().unwrap_or(projected).ordinal()),
            RowContent::Work { entries, .. } | RowContent::WorkLive { entries, .. } => entries
                .iter()
                .rev()
                .find_map(|entry| entry.projected.as_ref())
                .map(ProjectedRow::ordinal),
            _ => self.history_end_ordinal,
        }
    }
}

/// The working row's label: "Working for 1m", or "Working..." before the turn has a start time.
pub fn working_row_label(created_at: Option<&str>, now_ms: i64) -> String {
    match created_at.and_then(t3_shell_model::iso::parse) {
        Some(started) => format!(
            "Working for {}",
            crate::tools::format_working_duration_label(now_ms - started)
        ),
        None => "Working...".to_owned(),
    }
}

fn work_group_id(entry_id: &str) -> String {
    format!("work-group:{entry_id}")
}

fn expanded_work_group_row(
    group_id: &str,
    created_at: &str,
    entries: Vec<WorkLogEntry>,
) -> TimelineRow {
    TimelineRow::new(
        format!("{group_id}:details"),
        Some(created_at.to_owned()),
        RowContent::Work {
            entries,
            is_expanded_tool_group: true,
            display_label: None,
        },
    )
}

fn entry_history_ordinal(entry: Option<&TimelineEntry>) -> Option<i64> {
    let entry = entry?;
    match &entry.kind {
        TimelineEntryKind::Work(work) => work.projected.as_ref().map(ProjectedRow::ordinal),
        TimelineEntryKind::Message { projected, .. } => {
            projected.as_ref().map(ProjectedRow::ordinal)
        }
        TimelineEntryKind::Event(row) => Some(row.ordinal()),
        _ => entry.history_ordinal,
    }
}

const IDLE_COMPACTION_TEXT: &str = "/compact";

pub fn is_compaction_command_message(message: &ChatMessage) -> bool {
    message.role == Role::User
        && message.text.trim().to_lowercase() == IDLE_COMPACTION_TEXT
        && message.attachments.is_empty()
}

pub fn idle_compaction_of(message: &ChatMessage) -> Option<String> {
    if !is_compaction_command_message(message) {
        return None;
    }
    if let Some(reason) = &message.idle_compaction {
        return Some(reason.clone());
    }
    (message.created_by.as_deref() == Some("agent")
        && message.creation_source.as_deref() == Some("server"))
    .then(|| "beforeCacheExpires".to_owned())
}

fn idle_compaction_title(reason: &str) -> &'static str {
    if reason == "onReturn" {
        "Context compacted before sending"
    } else {
        "Auto-compacted before cache expiry"
    }
}

fn idle_compacting_label(reason: &str) -> &'static str {
    if reason == "onReturn" {
        "Compacting…"
    } else {
        "Compacting before the cache expires…"
    }
}

fn resume_question_age(question: &str) -> Option<String> {
    let rest = question.strip_prefix("This session is ")?;
    let (age, rest) = rest.split_once(" old and uses ")?;
    let valid_age = match age.split_once("h ") {
        Some((hours, minutes)) => {
            !hours.is_empty()
                && hours.chars().all(|c| c.is_ascii_digit())
                && minutes
                    .strip_suffix('m')
                    .is_some_and(|m| !m.is_empty() && m.chars().all(|c| c.is_ascii_digit()))
        }
        None => age
            .strip_suffix('m')
            .is_some_and(|m| !m.is_empty() && m.chars().all(|c| c.is_ascii_digit())),
    };
    let tokens = rest.strip_suffix(" tokens. Compact it before continuing?")?;
    let mut groups = tokens.split(',');
    let first = groups.next()?;
    let valid_tokens = (1..=3).contains(&first.len())
        && first.chars().all(|c| c.is_ascii_digit())
        && groups.all(|g| g.len() == 3 && g.chars().all(|c| c.is_ascii_digit()));
    (valid_age && valid_tokens).then(|| age.to_owned())
}

/// `claudeResumeCompactionAge`.
pub fn claude_resume_compaction_age(question_answer: &Value) -> Option<String> {
    let answers = question_answer.get("answers")?.as_object()?;
    for (question_id, answer) in answers {
        let text = question_answer
            .get("questionTextById")
            .and_then(|map| s(map, question_id))
            .unwrap_or(question_id);
        let Some(age) = resume_question_age(text) else {
            continue;
        };
        let chosen = match answer {
            Value::Array(values) => values
                .iter()
                .any(|v| v.as_str() == Some("Compact and continue")),
            other => other.as_str() == Some("Compact and continue"),
        };
        if chosen {
            return Some(age);
        }
    }
    None
}

fn work_shown_as_final_answer_only(entry: &TimelineEntry, pending: &HashSet<String>) -> bool {
    match &entry.kind {
        TimelineEntryKind::Event(row) => kind(&row.item) != "subagent",
        TimelineEntryKind::Work(work) => {
            work.projected_item().is_some_and(|item| {
                kind(item) == "approval_request"
                    && s(item, "requestId").is_some_and(|r| pending.contains(r))
            }) || work.question_answer.is_some()
                || timeline_entry_is_compaction(entry)
                || timeline_entry_starts_response(entry)
                || work.tone == crate::entries::Tone::Error
                || work.source_activity_kind == Some("runtime.error")
                || (work.item_type_is("error")
                    && work.tool_lifecycle_status != Some(ToolLifecycleStatus::Completed))
        }
        _ => true,
    }
}

fn settle_superseded_reasoning(entries: Vec<TimelineEntry>) -> Vec<TimelineEntry> {
    let last = entries.len().saturating_sub(1);
    entries
        .into_iter()
        .enumerate()
        .map(|(index, mut entry)| {
            if index != last {
                if let TimelineEntryKind::Work(work) = &mut entry.kind {
                    if work.item_type_is("reasoning")
                        && work.tool_lifecycle_status == Some(ToolLifecycleStatus::InProgress)
                    {
                        work.tool_lifecycle_status = Some(ToolLifecycleStatus::Completed);
                    }
                }
            }
            entry
        })
        .collect()
}

/// `timelineRowEntries`: the entries after tool call visibility.
fn timeline_row_entries(input: &TimelineRowsInput) -> Vec<TimelineEntry> {
    let entries = without_superseded_blank_replies(input.timeline_entries.clone());
    let shown = match input.tool_call_visibility {
        ToolCallVisibility::ShowAll => entries,
        ToolCallVisibility::Zen => {
            let answering =
                input.is_working && !input.latest_run.as_ref().is_some_and(|r| r.turn_ended);
            let answering_run = if answering {
                derive_unsettled_run_id(input.latest_run.as_ref(), input.running_run_id.as_deref())
            } else {
                None
            };
            let answering_from = if answering {
                last_response_boundary_index(&entries).map_or(0, |i| i + 1)
            } else {
                entries.len()
            };
            let terminal = derive_terminal_assistant_message_ids(&entries);
            let steer_answers = derive_in_flight_steer_answer_ids(&entries);
            let retained = retained_assistant_reply_entry_ids(&entries);
            let fold_retained = derive_fold_retained_assistant_entry_ids(&entries, &HashSet::new());
            let keep: Vec<bool> = entries
                .iter()
                .enumerate()
                .map(|(index, entry)| match entry.message() {
                    None => {
                        work_shown_as_final_answer_only(entry, &input.pending_approval_request_ids)
                    }
                    Some(message) => {
                        message.role != Role::Assistant
                            || input.revealed_message_id.as_deref() == Some(message.id.as_str())
                            || steer_answers.contains(&message.id)
                            || retained.contains(&entry.id)
                            || ((terminal.contains(&message.id)
                                || fold_retained.contains(&entry.id))
                                && index < answering_from
                                && (answering_run.is_none() || message.run_id != answering_run))
                    }
                })
                .collect();
            entries
                .into_iter()
                .zip(keep)
                .filter_map(|(entry, keep)| keep.then_some(entry))
                .collect()
        }
        visibility => entries
            .into_iter()
            .filter(|entry| match entry.work() {
                None => true,
                Some(work) => {
                    !work_entry_hidden_by_tool_call_visibility(work, visibility)
                        || work
                            .projected_item()
                            .and_then(|item| item.get("deferredWork"))
                            .is_some_and(|d| d.get("deferredTurn") == Some(&Value::Bool(true)))
                }
            })
            .collect(),
    };
    settle_superseded_reasoning(shown)
}

fn is_standalone_work(
    work: &WorkLogEntry,
    is_pending_approval: &dyn Fn(&WorkLogEntry) -> bool,
) -> bool {
    is_pending_approval(work)
        || (work.item_type_is("error")
            && work.tool_lifecycle_status == Some(ToolLifecycleStatus::Failed))
        || work.tone == crate::entries::Tone::Error
        || work.source_activity_kind == Some("runtime.error")
        || work.item_type_is("system_notice")
        || work.item_type_is("notification")
        || work.item_type_is("todo_list")
        || work.question_answer.is_some()
}

/// `deriveMessagesTimelineRows`: the chat timeline's rows, in order.
pub fn derive_messages_timeline_rows(input: &TimelineRowsInput) -> Vec<TimelineRow> {
    let entries = timeline_row_entries(input);
    let latest_run = input.latest_run.as_ref();
    let pending = &input.pending_approval_request_ids;
    let is_pending_approval = |work: &WorkLogEntry| {
        work.projected_item().is_some_and(|item| {
            kind(item) == "approval_request"
                && s(item, "requestId").is_some_and(|r| pending.contains(r))
        })
    };
    let unsettled = derive_unsettled_run_id(latest_run, input.running_run_id.as_deref());
    let mut rows: Vec<TimelineRow> = Vec::new();
    let terminal_ids = derive_terminal_assistant_message_ids(&entries);
    let failed_run_ids = failed_timeline_run_ids(&entries, latest_run);
    let live_subagent_ids = live_subagent_card_entry_ids(&entries);
    let retained_reply_ids = retained_assistant_reply_entry_ids(&entries);
    let superseded_folds = derive_superseded_attempt_folds(
        &entries,
        &failed_run_ids,
        &live_subagent_ids,
        &retained_reply_ids,
    );
    let superseded_work_item_ids: HashSet<String> = superseded_folds
        .values()
        .flat_map(|fold| fold.deferred_work_item_ids.iter().cloned())
        .collect();
    let active_runs =
        derive_active_visual_response_run_ids(&entries, unsettled.as_deref(), input.is_working);
    let runless_work_active = input.is_working && input.runless_work_active;
    let separate_wakes = separate_subagent_wake_run_ids(latest_run, &active_runs);
    let turn_groups = (input.tool_call_visibility != ToolCallVisibility::Zen)
        .then(|| group_timeline_entries_by_turn(&entries, &default_fold_run_id, &separate_wakes));
    let folds = match &turn_groups {
        None => HashMap::new(),
        Some(groups) => {
            let mut retained = retained_reply_ids.clone();
            retained.extend(derive_fold_retained_assistant_entry_ids(
                &input.timeline_entries,
                &separate_wakes,
            ));
            derive_turn_folds(TurnFoldInput {
                entries: &entries,
                groups,
                terminal_ids: &terminal_ids,
                latest_run,
                unfolded: &active_runs,
                runless_work_active,
                live_subagent_ids: &live_subagent_ids,
                retained_reply_ids: &retained,
            })
        }
    };
    let standalone_trailing = match &turn_groups {
        None => HashSet::new(),
        Some(groups) => derive_standalone_trailing_work_entry_ids(
            &entries,
            groups,
            &terminal_ids,
            &active_runs,
            runless_work_active,
        ),
    };
    let entry_by_id: HashMap<&str, &TimelineEntry> =
        entries.iter().map(|e| (e.id.as_str(), e)).collect();
    let mut collapsed: HashSet<String> = turn_groups
        .as_ref()
        .map(|g| g.completed_wake_ids.clone())
        .unwrap_or_default();
    let mut collapsed_fold_members: HashSet<String> = HashSet::new();
    for fold in folds.values() {
        if !input.expanded_run_ids.contains(&fold.run_id) {
            collapsed.extend(fold.hidden_entry_ids.iter().cloned());
            collapsed_fold_members.extend(fold.entry_ids.iter().cloned());
        }
    }
    let mut collapsed_superseded: HashSet<String> = HashSet::new();
    for fold in superseded_folds.values() {
        if !input.expanded_attempt_ids.contains(&fold.attempt_id) {
            collapsed_superseded.extend(fold.hidden_entry_ids.iter().cloned());
        }
    }
    if !pending.is_empty() {
        for entry in &entries {
            if entry.work().is_some_and(is_pending_approval) {
                collapsed.remove(&entry.id);
                collapsed_superseded.remove(&entry.id);
            }
        }
    }
    let run_is_active_response = |run: Option<&str>| match run {
        None => runless_work_active,
        Some(run) => active_runs.contains(run),
    };
    let work_in_active_run = |work: &WorkLogEntry| {
        input.is_working
            && work.tool_lifecycle_status == Some(ToolLifecycleStatus::InProgress)
            && match work.run_id.as_deref() {
                None => runless_work_active,
                Some(run) => Some(run) == unsettled.as_deref(),
            }
    };
    let active_turn_header_index = if input.is_working {
        last_response_boundary_index(&entries).map_or(0, |i| i + 1)
    } else {
        entries.len()
    };

    let mut agent_disclosures: HashMap<String, AgentDisclosure> = HashMap::new();
    let mut agents_by_run: HashMap<String, usize> = HashMap::new();
    let mut working_agents: Option<WorkingAgents> = None;
    if let Some(groups) = &turn_groups {
        for (run, group) in &groups.groups {
            let active = input.is_working
                && (Some(run) == unsettled.as_ref()
                    || (runless_work_active && Some(run) == groups.runless_key.as_ref()));
            let mut agent_ids: Vec<&str> = Vec::new();
            let mut running: Vec<String> = Vec::new();
            let mut settled: Vec<String> = Vec::new();
            let mut live = 0;
            for &index in &group.entries {
                let entry = &entries[index];
                let Some(row) = entry.event().filter(|row| kind(&row.item) == "subagent") else {
                    continue;
                };
                let item = &row.item;
                agent_ids.push(&entry.id);
                let is_live = is_live_subagent_item(item);
                if is_live {
                    live += 1;
                }
                if matches!(status(item), "failed" | "waiting")
                    || s(item, "childThreadId")
                        .filter(|c| !c.is_empty())
                        .is_some_and(|child| input.subagent_request_thread_ids.contains(child))
                {
                    collapsed.remove(&entry.id);
                    collapsed_superseded.remove(&entry.id);
                    continue;
                }
                if !collapsed.contains(&entry.id) && !collapsed_superseded.contains(&entry.id) {
                    if is_live {
                        running.push(entry.id.clone());
                    } else {
                        settled.push(entry.id.clone());
                    }
                }
            }
            if agent_ids.is_empty() {
                continue;
            }
            let group_id = format!("collapsed-work:{run}");
            let group_collapsed = active && input.expanded_work_group_ids.contains(&group_id);
            if active {
                working_agents = Some(WorkingAgents {
                    running: live,
                    group_id,
                    expanded: !group_collapsed,
                });
            } else {
                agents_by_run.insert(run.clone(), live);
            }
            let shown = running.len() + settled.len();
            let list_id = format!("agents:{run}");
            let expanded = input.expanded_work_group_ids.contains(&list_id);
            if group_collapsed || (shown > INLINE_AGENT_LIMIT && !expanded) {
                let skip = if group_collapsed {
                    0
                } else {
                    INLINE_AGENT_LIMIT
                };
                for id in running.iter().chain(settled.iter()).skip(skip) {
                    collapsed.insert(id.clone());
                }
            }
            if !group_collapsed && shown > INLINE_AGENT_LIMIT {
                if let Some(last) = agent_ids
                    .iter()
                    .rev()
                    .find(|id| !collapsed.contains(**id) && !collapsed_superseded.contains(**id))
                {
                    agent_disclosures.insert(
                        (*last).to_owned(),
                        AgentDisclosure {
                            group_id: list_id,
                            count: shown - INLINE_AGENT_LIMIT,
                            expanded,
                        },
                    );
                }
            }
            if group_collapsed {
                for &index in &group.entries {
                    let entry = &entries[index];
                    if let Some(work) = entry.work() {
                        if !work_shown_as_final_answer_only(entry, pending)
                            && !work_entry_display_indicates_tool_failure(work)
                        {
                            collapsed.insert(entry.id.clone());
                        }
                    }
                }
            }
        }
    }

    let hidden_deferred_anchor = |work: &WorkLogEntry| {
        !matches!(
            input.tool_call_visibility,
            ToolCallVisibility::ShowAll | ToolCallVisibility::Zen
        ) && work_entry_hidden_by_tool_call_visibility(work, input.tool_call_visibility)
    };

    let mut active_tool_entries: Vec<usize> = Vec::new();
    if input.is_working
        && working_agents.as_ref().is_none_or(|a| a.expanded)
        && (unsettled.is_some() || runless_work_active)
    {
        let mut tail_attempt: Option<Option<&str>> = None;
        for index in (active_turn_header_index..entries.len()).rev() {
            let entry = &entries[index];
            let Some(work) = entry.work() else {
                break;
            };
            if hidden_deferred_anchor(work)
                || work.tone == crate::entries::Tone::Error
                || work.source_activity_kind == Some("runtime.error")
                || work.item_type_is("system_notice")
                || work.item_type_is("notification")
                || work.item_type_is("todo_list")
                || work.question_answer.is_some()
                || is_pending_approval(work)
                || !run_is_active_response(work.run_id.as_deref())
                || work.source_activity_kind == Some("context-compaction")
                || collapsed.contains(&entry.id)
                || collapsed_superseded.contains(&entry.id)
                || folds.contains_key(&entry.id)
                || superseded_folds.contains_key(&entry.id)
            {
                break;
            }
            let attempt = entry.attempt.as_ref().map(|a| a.id.as_str());
            match tail_attempt {
                None => tail_attempt = Some(attempt),
                Some(tail) if tail != attempt => break,
                _ => {}
            }
            active_tool_entries.push(index);
        }
    }
    active_tool_entries.reverse();
    let visible_active: Vec<usize> = active_tool_entries
        .iter()
        .copied()
        .filter(|&i| {
            entries[i]
                .work()
                .is_some_and(|w| work_entry_is_visible_in_group(w, true))
        })
        .collect();
    let work_at = |i: usize| entries[i].work().expect("work entry");
    let active_anchor = active_tool_entries.first().copied();
    let latest_visible = visible_active.last().copied();
    let latest_running = visible_active
        .iter()
        .rev()
        .copied()
        .find(|&i| work_entry_is_active_turn_activity(work_at(i)));
    let latest_keeps_live = latest_running.is_some()
        || latest_visible
            .is_some_and(|i| work_entry_indicates_tool_success(work_at(i)) && pending.is_empty());
    let latest_failed = latest_running.is_none()
        && latest_visible.is_some_and(|i| {
            work_at(i).tool_lifecycle_status != Some(ToolLifecycleStatus::Declined)
                && work_entry_display_indicates_tool_failure(work_at(i))
        });
    let latest_thought = visible_active.iter().rev().copied().find(|&i| {
        let work = work_at(i);
        work.item_type_is("reasoning")
            && work.detail.as_deref().is_some_and(|d| !d.trim().is_empty())
    });
    let active_placement_id = latest_visible.map(|i| entries[i].id.clone());
    let active_work_row: Option<TimelineRow> = match (active_anchor, latest_visible) {
        (Some(anchor), Some(latest)) if !latest_failed => {
            let anchor_entry = &entries[anchor];
            let group_id = work_group_id(&anchor_entry.id);
            Some(TimelineRow::new(
                if latest_keeps_live {
                    LIVE_ACTIVITY_ROW_ID.to_owned()
                } else {
                    format!("work-live:{}", anchor_entry.id)
                },
                Some(anchor_entry.created_at.clone()),
                RowContent::WorkLive {
                    entry: Box::new(work_at(latest_running.unwrap_or(latest)).clone()),
                    entries: visible_active.iter().map(|&i| work_at(i).clone()).collect(),
                    expanded: input.expanded_work_group_ids.contains(&group_id),
                    group_id,
                    active: latest_keeps_live,
                    thought: latest_thought.map(|i| Box::new(work_at(i).clone())),
                },
            ))
        }
        _ => None,
    };
    let active_work_entry_ids: HashSet<String> = if active_work_row.is_some() || latest_failed {
        active_tool_entries
            .iter()
            .map(|&i| entries[i].id.clone())
            .collect()
    } else {
        HashSet::new()
    };

    let mut compaction_runs: HashMap<String, Option<String>> = HashMap::new();
    let mut compacted_runs: HashSet<String> = HashSet::new();
    let mut pending_resume_age: HashMap<String, String> = HashMap::new();
    let mut resume_age_by_entry: HashMap<String, String> = HashMap::new();
    for entry in &entries {
        match &entry.kind {
            TimelineEntryKind::Message { message, .. }
                if message.run_id.is_some() && is_compaction_command_message(message) =>
            {
                compaction_runs.insert(
                    message.run_id.clone().unwrap_or_default(),
                    idle_compaction_of(message),
                );
            }
            TimelineEntryKind::Work(work)
                if work.run_id.as_deref().is_some_and(|r| !r.is_empty()) =>
            {
                let run = work.run_id.clone().unwrap_or_default();
                if timeline_entry_is_compaction(entry) {
                    compacted_runs.insert(run.clone());
                    if let Some(age) = pending_resume_age.remove(&run) {
                        resume_age_by_entry.insert(entry.id.clone(), age);
                    }
                }
                if let Some(age) = work
                    .question_answer
                    .as_ref()
                    .and_then(claude_resume_compaction_age)
                {
                    pending_resume_age.insert(run, age);
                }
            }
            _ => {}
        }
    }
    let compaction_title = |run: Option<&str>, entry_id: &str| -> Option<String> {
        let run = run?;
        if let Some(Some(reason)) = compaction_runs.get(run) {
            return Some(idle_compaction_title(reason).to_owned());
        }
        resume_age_by_entry
            .get(entry_id)
            .map(|age| format!("Context compacted after {age} idle"))
    };
    let active_compaction_entry = entries.iter().find(|entry| {
        timeline_entry_is_compaction(entry) && entry.work().is_some_and(work_in_active_run)
    });
    let active_run_is_compaction = input.is_working
        && unsettled
            .as_ref()
            .is_some_and(|run| compaction_runs.contains_key(run));
    let compaction_run_finished = active_run_is_compaction
        && unsettled
            .as_ref()
            .is_some_and(|run| compacted_runs.contains(run))
        && active_compaction_entry.is_none();
    let compaction_only_run_finished = compaction_run_finished
        && !entries.iter().any(|entry| {
            timeline_entry_run_id(entry) == unsettled.as_deref()
                && !timeline_entry_is_compaction(entry)
                && !entry.message().is_some_and(is_compaction_command_message)
        });
    let running_compaction_run = if active_run_is_compaction && !compaction_run_finished {
        unsettled.clone()
    } else {
        None
    };
    let compacts_on_return = running_compaction_run
        .as_ref()
        .is_some_and(|run| compaction_runs.get(run).and_then(Option::as_deref) == Some("onReturn"));
    let resume_compaction_entry = active_compaction_entry.filter(|entry| {
        entry.work().is_some_and(|w| w.run_id.is_some())
            && resume_age_by_entry.contains_key(&entry.id)
    });
    let active_compaction_run: Option<String> = if compacts_on_return {
        running_compaction_run.clone()
    } else {
        resume_compaction_entry
            .and_then(|e| e.work())
            .and_then(|w| w.run_id.clone())
    };
    let ended_run = latest_run
        .filter(|run| run.turn_ended)
        .map(|run| run.run_id.as_str());
    let zen_answer_landed = input.tool_call_visibility == ToolCallVisibility::Zen
        && ended_run.is_some()
        && entries
            .iter()
            .rposition(|entry| timeline_entry_run_id(entry) == ended_run)
            .is_some_and(|i| i >= active_turn_header_index);
    let working_row_suppressed = compaction_only_run_finished
        || zen_answer_landed
        || (running_compaction_run.is_some() && active_compaction_run.is_none());
    let working_row = || -> Option<TimelineRow> {
        if working_row_suppressed {
            return None;
        }
        let created_at = (if compacts_on_return {
            None
        } else {
            resume_compaction_entry.map(|e| e.created_at.clone())
        })
        .or_else(|| input.active_turn_started_at.clone());
        Some(TimelineRow::new(
            WORKING_INDICATOR_ROW_ID,
            created_at.clone(),
            RowContent::Working {
                label: working_row_label(created_at.as_deref(), input.now_ms),
                agents: working_agents.clone(),
                compacting: active_compaction_run.is_some(),
            },
        ))
    };
    let mut has_activity_row = false;
    let has_active_compaction =
        active_compaction_entry.is_some() || (active_run_is_compaction && !compaction_run_finished);

    let mut index = 0;
    while index < entries.len() {
        let entry = &entries[index];
        if input.is_working && index == active_turn_header_index {
            rows.extend(working_row());
        }
        if active_placement_id.as_deref() == Some(entry.id.as_str()) {
            if let Some(row) = &active_work_row {
                rows.push(row.clone());
                if let RowContent::WorkLive {
                    active,
                    expanded,
                    group_id,
                    entries: grouped,
                    ..
                } = &row.content
                {
                    has_activity_row |= *active;
                    if *expanded {
                        rows.push(expanded_work_group_row(
                            group_id,
                            row.created_at.as_deref().unwrap_or(""),
                            grouped.clone(),
                        ));
                    }
                }
            }
        }
        if let Some(fold) = folds.get(&entry.id) {
            let expanded = input.expanded_run_ids.contains(&fold.run_id);
            let deferred: Vec<String> = fold
                .entry_ids
                .iter()
                .filter_map(|id| {
                    let row = entry_by_id.get(id.as_str())?.work()?.projected.as_ref()?;
                    row.item.get("deferredWork").filter(|d| !d.is_null())?;
                    (!superseded_work_item_ids.contains(&row.source_item_id))
                        .then(|| row.source_item_id.clone())
                })
                .collect();
            let ordinal = if expanded {
                entry_history_ordinal(Some(entry))
            } else {
                entry_history_ordinal(
                    fold.hidden_entry_ids
                        .last()
                        .and_then(|id| entry_by_id.get(id.as_str()).copied()),
                )
            };
            rows.push(
                TimelineRow::new(
                    format!("turn-fold:{}", fold.run_id),
                    Some(fold.created_at.clone()),
                    RowContent::TurnFold {
                        run_id: fold.run_id.clone(),
                        label: fold.label.clone(),
                        expanded,
                        agents_running: agents_by_run.get(&fold.run_id).copied(),
                        deferred_work_item_ids: deferred,
                    },
                )
                .with_ordinal(ordinal),
            );
        }
        if let Some(row) = entry.event() {
            let item_kind = kind(&row.item);
            let stopped_compaction = item_kind == "run_interrupt_result"
                && run_id(&row.item).is_some_and(|run| {
                    compaction_runs.contains_key(run) && compacted_runs.contains(run)
                });
            if item_kind == "run_interrupt_request" || stopped_compaction {
                index += 1;
                continue;
            }
        }
        if collapsed.contains(&entry.id) || entry.work().is_some_and(hidden_deferred_anchor) {
            index += 1;
            continue;
        }
        if let Some(fold) = superseded_folds.get(&entry.id) {
            let expanded = input.expanded_attempt_ids.contains(&fold.attempt_id);
            let ordinal = if expanded {
                entry_history_ordinal(Some(entry))
            } else {
                entry_history_ordinal(
                    fold.hidden_entry_ids
                        .last()
                        .and_then(|id| entry_by_id.get(id.as_str()).copied()),
                )
            };
            rows.push(
                TimelineRow::new(
                    format!("attempt-fold:{}", fold.attempt_id),
                    Some(fold.created_at.clone()),
                    RowContent::AttemptFold {
                        run_id: fold.run_id.clone(),
                        attempt_id: fold.attempt_id.clone(),
                        label: "Superseded attempt".to_owned(),
                        expanded,
                        deferred_work_item_ids: fold.deferred_work_item_ids.clone(),
                    },
                )
                .with_ordinal(ordinal),
            );
        }
        if collapsed_superseded.contains(&entry.id) || active_work_entry_ids.contains(&entry.id) {
            index += 1;
            continue;
        }
        match &entry.kind {
            TimelineEntryKind::Work(work)
                if work.source_activity_kind == Some("context-compaction") =>
            {
                let active = work_in_active_run(work);
                if active && active_compaction_run.is_some() && work.run_id == active_compaction_run
                {
                    index += 1;
                    continue;
                }
                let item = work.item.as_ref().filter(|item| kind(item) == "compaction");
                let run = work.run_id.as_deref();
                let title = compaction_title(run, &entry.id);
                let reason = run.and_then(|r| compaction_runs.get(r).cloned().flatten());
                let failed = item.is_some_and(|item| status(item) == "failed");
                let failure = item
                    .filter(|_| failed)
                    .and_then(|item| s(item, "summary"))
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(str::to_owned);
                let compacted = !(active && reason.is_some())
                    && item.is_some_and(|item| {
                        !matches!(status(item), "failed" | "cancelled" | "interrupted")
                            && !is_work_active(status(item))
                    });
                rows.push(
                    TimelineRow::new(
                        entry.id.clone(),
                        Some(entry.created_at.clone()),
                        RowContent::ContextCompaction(CompactionRow {
                            label: match (&reason, active) {
                                (Some(reason), true) => idle_compacting_label(reason).to_owned(),
                                _ => work.label.clone(),
                            },
                            token_counts: item.and_then(context_compaction_token_counts),
                            active,
                            title,
                            compacted,
                            failed,
                            failure,
                        }),
                    )
                    .with_ordinal(entry_history_ordinal(Some(entry))),
                );
                index += 1;
                continue;
            }
            TimelineEntryKind::Work(work)
                if work
                    .run_id
                    .as_ref()
                    .is_some_and(|run| compacted_runs.contains(run))
                    && work
                        .question_answer
                        .as_ref()
                        .and_then(claude_resume_compaction_age)
                        .is_some() =>
            {
                index += 1;
                continue;
            }
            TimelineEntryKind::Work(work) => {
                if is_standalone_work(work, &is_pending_approval) {
                    rows.push(TimelineRow::new(
                        entry.id.clone(),
                        Some(entry.created_at.clone()),
                        RowContent::Work {
                            entries: vec![work.clone()],
                            is_expanded_tool_group: false,
                            display_label: None,
                        },
                    ));
                    index += 1;
                    continue;
                }
                let mut grouped = vec![work];
                let mut cursor = index + 1;
                if !standalone_trailing.contains(&entry.id) {
                    while let Some(next) = entries.get(cursor) {
                        let Some(next_work) = next.work() else {
                            break;
                        };
                        if standalone_trailing.contains(&next.id)
                            || hidden_deferred_anchor(next_work)
                            || next_work.source_activity_kind == Some("context-compaction")
                            || is_standalone_work(next_work, &is_pending_approval)
                            || active_work_entry_ids.contains(&next.id)
                            || collapsed.contains(&next.id)
                            || collapsed_superseded.contains(&next.id)
                            || folds.contains_key(&next.id)
                            || superseded_folds.contains_key(&next.id)
                            || next_work.run_id != work.run_id
                            || next.attempt.as_ref().map(|a| &a.id)
                                != entry.attempt.as_ref().map(|a| &a.id)
                        {
                            break;
                        }
                        grouped.push(next_work);
                        cursor += 1;
                    }
                }
                let visible: Vec<WorkLogEntry> = grouped
                    .into_iter()
                    .filter(|w| {
                        work_entry_is_visible_in_group(
                            w,
                            work_in_active_run(w)
                                || (w.tool_lifecycle_status
                                    == Some(ToolLifecycleStatus::InProgress)
                                    && w.run_id.as_ref().is_some_and(|run| {
                                        Some(run) != unsettled.as_ref()
                                            && failed_run_ids.contains(run)
                                    })),
                        )
                    })
                    .cloned()
                    .collect();
                if !visible.is_empty() {
                    let in_progress: Vec<&WorkLogEntry> =
                        visible.iter().filter(|w| work_in_active_run(w)).collect();
                    let group_id = work_group_id(&entry.id);
                    let expanded = input.expanded_work_group_ids.contains(&group_id);
                    if let Some(latest) = in_progress.last() {
                        rows.push(TimelineRow::new(
                            format!("work-live:{}", entry.id),
                            Some(entry.created_at.clone()),
                            RowContent::WorkLive {
                                entry: Box::new((*latest).clone()),
                                entries: visible.clone(),
                                group_id: group_id.clone(),
                                expanded,
                                active: true,
                                thought: None,
                            },
                        ));
                        has_activity_row = true;
                        if expanded {
                            rows.push(expanded_work_group_row(
                                &group_id,
                                &entry.created_at,
                                visible,
                            ));
                        }
                    } else if visible.len() == 1 && work_log_entry_is_tool_like(&visible[0]) {
                        let display_label =
                            if tool_group_action(&visible[0]) == ToolGroupAction::Edit {
                                Some(summarize_tool_group(&visible).0)
                            } else {
                                single_tool_call_label(&visible[0])
                            };
                        rows.push(TimelineRow::new(
                            entry.id.clone(),
                            Some(entry.created_at.clone()),
                            RowContent::Work {
                                entries: visible,
                                is_expanded_tool_group: false,
                                display_label,
                            },
                        ));
                    } else {
                        let primary_source = visible.iter().find(|w| w.tool_source.is_some());
                        let primary_key = primary_source
                            .and_then(|w| w.tool_source_key())
                            .map(str::to_owned);
                        let primary_icon = primary_key.as_ref().and_then(|key| {
                            visible
                                .iter()
                                .find(|w| {
                                    w.tool_source_key() == Some(key.as_str())
                                        && w.tool_icon.is_some()
                                })
                                .and_then(|w| w.tool_icon.clone())
                                .or_else(|| {
                                    primary_source
                                        .and_then(|w| w.tool_source.as_ref()?.get("icon").cloned())
                                })
                        });
                        let tool_icon = primary_icon
                            .or_else(|| visible.iter().rev().find_map(|w| w.tool_icon.clone()));
                        let latest_tool = visible
                            .iter()
                            .rev()
                            .find(|w| work_log_entry_is_tool_like(w));
                        let summary =
                            if visible.len() == 1 && !work_log_entry_is_tool_like(&visible[0]) {
                                visible[0].label.clone()
                            } else {
                                summarize_tool_group(&visible).0
                            };
                        rows.push(
                            TimelineRow::new(
                                format!("work-toggle:{}", entry.id),
                                Some(entry.created_at.clone()),
                                RowContent::WorkToggle {
                                    run_id: work.run_id.clone(),
                                    group_id: group_id.clone(),
                                    hidden_count: visible.len(),
                                    expanded,
                                    summary,
                                    summary_kind: tool_group_summary_kind(&visible),
                                    tool_icon,
                                    tool_source_key: primary_key,
                                    has_failure: latest_tool
                                        .is_some_and(work_entry_display_indicates_tool_failure),
                                },
                            )
                            .with_ordinal(
                                visible
                                    .last()
                                    .and_then(|w| w.projected.as_ref())
                                    .map(ProjectedRow::ordinal),
                            ),
                        );
                        if expanded {
                            rows.push(expanded_work_group_row(
                                &group_id,
                                &entry.created_at,
                                visible,
                            ));
                        }
                    }
                }
                index = cursor;
                continue;
            }
            TimelineEntryKind::ProposedPlan(plan) => {
                rows.push(
                    TimelineRow::new(
                        entry.id.clone(),
                        Some(entry.created_at.clone()),
                        RowContent::ProposedPlan(plan.clone()),
                    )
                    .with_ordinal(entry.history_ordinal),
                );
            }
            TimelineEntryKind::Event(projected) => {
                let merged = match rows.last_mut() {
                    Some(TimelineRow {
                        content:
                            RowContent::Event {
                                projected: previous,
                                subagents,
                                agent_disclosure,
                                ..
                            },
                        ..
                    }) if kind(&projected.item) == "subagent"
                        && kind(&previous.item) == "subagent"
                        && run_id(&previous.item) == run_id(&projected.item)
                        && s(&previous.item, "providerTurnId")
                            == s(&projected.item, "providerTurnId") =>
                    {
                        if subagents.is_empty() {
                            subagents.push(previous.clone());
                        }
                        subagents.push(projected.clone());
                        *agent_disclosure = agent_disclosures.get(&entry.id).cloned();
                        true
                    }
                    _ => false,
                };
                if !merged {
                    rows.push(TimelineRow::new(
                        entry.id.clone(),
                        Some(entry.created_at.clone()),
                        RowContent::Event {
                            projected: projected.clone(),
                            subagents: Vec::new(),
                            agent_disclosure: agent_disclosures.get(&entry.id).cloned(),
                            resource_summary: false,
                        },
                    ));
                }
            }
            TimelineEntryKind::Message { message, projected } => {
                if let Some(run) = message
                    .run_id
                    .as_ref()
                    .filter(|_| is_compaction_command_message(message))
                {
                    if !compacted_runs.contains(run) && Some(run) != active_compaction_run.as_ref()
                    {
                        let pending_run = Some(run) == running_compaction_run.as_ref();
                        let reason = compaction_runs.get(run).cloned().flatten();
                        rows.push(
                            TimelineRow::new(
                                format!("compaction:{run}"),
                                Some(entry.created_at.clone()),
                                RowContent::ContextCompaction(CompactionRow {
                                    label: if pending_run {
                                        reason
                                            .as_deref()
                                            .map_or("Compacting context", idle_compacting_label)
                                            .to_owned()
                                    } else {
                                        "Context compaction".to_owned()
                                    },
                                    token_counts: None,
                                    active: pending_run,
                                    title: None,
                                    compacted: false,
                                    failed: false,
                                    failure: None,
                                }),
                            )
                            .with_ordinal(entry_history_ordinal(Some(entry))),
                        );
                    }
                    index += 1;
                    continue;
                }
                let in_progress = message.role == Role::Assistant
                    && run_is_active_response(message.run_id.as_deref());
                let show_meta = message.role == Role::Assistant
                    && terminal_ids.contains(&message.id)
                    && !in_progress;
                rows.push(TimelineRow::new(
                    entry.id.clone(),
                    Some(entry.created_at.clone()),
                    RowContent::Message(Box::new(MessageRow {
                        message: message.clone(),
                        projected: projected.clone(),
                        show_assistant_meta: show_meta,
                        assistant_meta_below: false,
                        suppress_empty_response: false,
                        show_assistant_copy_button: show_meta,
                        assistant_copy_streaming: message.streaming || in_progress,
                        grouped_with_next: false,
                        grouped_with_previous: false,
                        continues_steer: false,
                    })),
                ));
            }
        }
        index += 1;
    }

    let reply_streaming = entries
        .last()
        .and_then(TimelineEntry::message)
        .is_some_and(|m| m.role == Role::Assistant && m.streaming);
    let has_working_row = rows
        .iter()
        .any(|row| matches!(row.content, RowContent::Working { .. }));
    if input.is_working && !has_working_row && active_turn_header_index == entries.len() {
        rows.extend(working_row());
    }
    if input.is_working
        && !latest_run.is_some_and(|run| run.turn_ended)
        && working_agents.as_ref().is_none_or(|a| a.expanded)
        && !reply_streaming
        && !has_active_compaction
        && !compaction_only_run_finished
        && (latest_failed || (!has_activity_row && pending.is_empty()))
    {
        match active_anchor.filter(|_| latest_failed) {
            Some(anchor) => {
                let anchor_entry = &entries[anchor];
                let group_id = work_group_id(&anchor_entry.id);
                let expanded = input.expanded_work_group_ids.contains(&group_id);
                rows.push(TimelineRow::new(
                    LIVE_ACTIVITY_ROW_ID,
                    input.active_turn_started_at.clone(),
                    RowContent::Thinking {
                        label: None,
                        group_id: Some(group_id.clone()),
                        expanded,
                    },
                ));
                if expanded {
                    rows.push(expanded_work_group_row(
                        &group_id,
                        &anchor_entry.created_at,
                        visible_active.iter().map(|&i| work_at(i).clone()).collect(),
                    ));
                }
            }
            None => {
                let waiting_on = unsettled.as_deref().map_or(0, |run| {
                    running_subagents_at_run_tail(&input.timeline_entries, run)
                });
                rows.push(TimelineRow::new(
                    LIVE_ACTIVITY_ROW_ID,
                    input.active_turn_started_at.clone(),
                    RowContent::Thinking {
                        label: (waiting_on > 0).then(|| waiting_on_subagents_label(waiting_on)),
                        group_id: None,
                        expanded: false,
                    },
                ));
            }
        }
    }

    let rows = attach_trailing_tool_groups_to_assistant(attach_created_thread_summaries(
        rows,
        &entries,
        &collapsed_fold_members,
    ));
    finish_rows(rows)
}

fn row_is_work_log(row: Option<&TimelineRow>) -> bool {
    row.is_some_and(|row| match &row.content {
        RowContent::Work { .. }
        | RowContent::WorkToggle { .. }
        | RowContent::WorkLive { .. }
        | RowContent::Thinking { .. } => true,
        RowContent::Event { projected, .. } => {
            matches!(kind(&projected.item), "run_interrupt_result" | "subagent")
        }
        _ => false,
    })
}

fn legacy_automation_prefix(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("[Triggered by schedule task: ") else {
        return false;
    };
    let line_end = rest.find(['\r', '\n']).unwrap_or(rest.len());
    let line = &rest[..line_end];
    if line.len() < 2 || !line.ends_with(']') {
        return false;
    }
    let after = &rest[line_end..];
    let after = after.strip_prefix('\r').unwrap_or(after);
    let Some(after) = after.strip_prefix('\n') else {
        return false;
    };
    let after = after.strip_prefix('\r').unwrap_or(after);
    after.starts_with('\n')
}

fn legacy_automation_message_id(id: &str) -> bool {
    let Some(rest) = id.strip_prefix("scheduled-task-message:") else {
        return false;
    };
    let Some((head, mode)) = rest.rsplit_once(':') else {
        return false;
    };
    let Some((task, counter)) = head.rsplit_once(':') else {
        return false;
    };
    matches!(mode, "scheduled" | "manual")
        && !task.is_empty()
        && !counter.is_empty()
        && counter.chars().all(|c| c.is_ascii_digit())
}

/// Whether `resolveUserMessagePresentation` gives the message no attribution: the user typed it.
pub fn is_own_user_message(message: &ChatMessage) -> bool {
    message.role == Role::User
        && message
            .context
            .as_ref()
            .and_then(|c| c.get("guest"))
            .is_none_or(Value::is_null)
        && message.scheduled_task_id.is_none()
        && !(legacy_automation_prefix(&message.text) && legacy_automation_message_id(&message.id))
        && message.created_by.as_deref() != Some("agent")
}

fn own_user_message(row: Option<&TimelineRow>) -> Option<&ChatMessage> {
    match row.map(|row| &row.content) {
        Some(RowContent::Message(message)) if is_own_user_message(&message.message) => {
            Some(&message.message)
        }
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct UserMessageGrouping {
    next: bool,
    previous: bool,
    steer: bool,
}

fn finish_rows(mut rows: Vec<TimelineRow>) -> Vec<TimelineRow> {
    let flags: Vec<(bool, Option<UserMessageGrouping>)> = (0..rows.len())
        .map(|index| {
            let row = rows.get(index);
            if row_is_work_log(row) && row_is_work_log(rows.get(index + 1)) {
                return (true, None);
            }
            let Some(message) = own_user_message(row) else {
                return (false, None);
            };
            let previous = index
                .checked_sub(1)
                .and_then(|i| own_user_message(rows.get(i)));
            let next = own_user_message(rows.get(index + 1)).is_some();
            let continues_steer =
                previous.is_some_and(|p| is_steer_message(message) && is_steer_message(p));
            if !next && previous.is_none() {
                return (false, None);
            }
            (
                false,
                Some(UserMessageGrouping {
                    next,
                    previous: previous.is_some(),
                    steer: continues_steer,
                }),
            )
        })
        .collect();
    for (row, (continues, grouping)) in rows.iter_mut().zip(flags) {
        row.continues_work_log = continues;
        if let (Some(grouping), RowContent::Message(message)) = (grouping, &mut row.content) {
            message.grouped_with_next = grouping.next;
            message.grouped_with_previous = grouping.previous;
            message.continues_steer = grouping.steer;
        }
    }
    rows
}

fn attach_created_thread_summaries(
    rows: Vec<TimelineRow>,
    entries: &[TimelineEntry],
    collapsed_fold_members: &HashSet<String>,
) -> Vec<TimelineRow> {
    let mut created_by_run: HashMap<String, Vec<TimelineRow>> = HashMap::new();
    for entry in entries {
        let projected = match &entry.kind {
            TimelineEntryKind::Work(work) => work.projected.as_ref(),
            TimelineEntryKind::Event(row) => Some(row),
            _ => None,
        };
        let Some(projected) = projected.filter(|row| kind(&row.item) == "thread_created") else {
            continue;
        };
        let Some(run) = run_id(&projected.item).filter(|r| !r.is_empty()) else {
            continue;
        };
        created_by_run
            .entry(run.to_owned())
            .or_default()
            .push(TimelineRow::new(
                format!("summary:{}", entry.id),
                Some(entry.created_at.clone()),
                RowContent::Event {
                    projected: projected.clone(),
                    subagents: Vec::new(),
                    agent_disclosure: None,
                    resource_summary: true,
                },
            ));
    }
    if created_by_run.is_empty() {
        return rows;
    }
    let mut terminal_index: HashMap<String, usize> = HashMap::new();
    for (index, row) in rows.iter().enumerate() {
        if let RowContent::Message(message) = &row.content {
            if let Some(run) = message
                .message
                .run_id
                .as_ref()
                .filter(|_| message.show_assistant_meta)
            {
                terminal_index.insert(run.clone(), index);
            }
        }
    }
    let mut result = Vec::with_capacity(rows.len());
    for (index, row) in rows.into_iter().enumerate() {
        if let RowContent::Event { projected, .. } = &row.content {
            if kind(&projected.item) == "thread_created" {
                let terminal = run_id(&projected.item).and_then(|run| terminal_index.get(run));
                if terminal.is_some_and(|&t| collapsed_fold_members.contains(&row.id) || index > t)
                {
                    continue;
                }
            }
        }
        let summaries = match &row.content {
            RowContent::Message(message) if message.show_assistant_meta => message
                .message
                .run_id
                .as_ref()
                .and_then(|run| created_by_run.get(run))
                .cloned()
                .unwrap_or_default(),
            _ => Vec::new(),
        };
        result.push(row);
        result.extend(summaries);
    }
    result
}

fn attach_trailing_tool_groups_to_assistant(rows: Vec<TimelineRow>) -> Vec<TimelineRow> {
    let mut without_meta: HashSet<String> = HashSet::new();
    let mut meta_after: HashMap<usize, TimelineRow> = HashMap::new();
    for (message_index, row) in rows.iter().enumerate() {
        let RowContent::Message(message) = &row.content else {
            continue;
        };
        let Some(run) = message.message.run_id.as_deref() else {
            continue;
        };
        if message.message.role != Role::Assistant || !message.show_assistant_meta {
            continue;
        }
        let mut last_trailing: Option<usize> = None;
        let mut has_trailing = false;
        for (index, candidate) in rows.iter().enumerate().skip(message_index + 1) {
            match &candidate.content {
                RowContent::Message(_) => break,
                RowContent::WorkToggle {
                    run_id: Some(r), ..
                } if r == run => {
                    has_trailing = true;
                    last_trailing = Some(index);
                }
                RowContent::Event {
                    projected,
                    resource_summary,
                    ..
                } if (*resource_summary || kind(&projected.item) == "run_interrupt_result")
                    && run_id(&projected.item) == Some(run) =>
                {
                    has_trailing = true;
                    last_trailing = Some(index);
                }
                RowContent::Work {
                    entries,
                    is_expanded_tool_group,
                    ..
                } if entries.iter().any(|e| e.run_id.as_deref() == Some(run)) => {
                    if !is_expanded_tool_group
                        && entries.iter().any(|e| {
                            work_log_entry_is_tool_like(e)
                                || e.projected_item().is_some_and(|item| {
                                    kind(item) == "error" && status(item) == "failed"
                                })
                        })
                    {
                        has_trailing = true;
                    }
                    if has_trailing {
                        last_trailing = Some(index);
                    }
                }
                _ => {}
            }
        }
        let Some(last) = last_trailing else {
            continue;
        };
        without_meta.insert(row.id.clone());
        meta_after.insert(
            last,
            TimelineRow::new(
                format!("assistant-meta:{}", message.message.id),
                rows[last]
                    .created_at
                    .clone()
                    .or_else(|| Some(message.message.updated_at.clone())),
                RowContent::AssistantMeta {
                    message: Box::new(message.message.clone()),
                    projected: message.projected.clone(),
                    show_assistant_copy_button: message.show_assistant_copy_button,
                    assistant_copy_streaming: message.assistant_copy_streaming,
                },
            ),
        );
    }
    if meta_after.is_empty() {
        return rows;
    }
    let mut result = Vec::with_capacity(rows.len() + meta_after.len());
    for (index, mut row) in rows.into_iter().enumerate() {
        if without_meta.contains(&row.id) {
            if let RowContent::Message(message) = &mut row.content {
                message.show_assistant_meta = false;
                message.show_assistant_copy_button = false;
                message.assistant_meta_below = true;
            }
        }
        result.push(row);
        if let Some(meta) = meta_after.remove(&index) {
            result.push(meta);
        }
    }
    result
}
