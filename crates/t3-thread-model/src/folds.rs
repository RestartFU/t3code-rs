use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::entries::{
    timeline_entry_is_persistent_resource_card, ChatMessage, Role, TimelineEntry, TimelineEntryKind,
};
use crate::json::{arr, iso_of, kind, ms, run_id, s, status};
use crate::presentation::work_entry_is_foldable_trailing_activity;
use crate::tools::{format_duration, looks_like_interim_narration};
use crate::visibility::is_work_active;

/// `TimelineLatestRun`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LatestRun {
    pub run_id: String,
    pub status: String,
    pub requested_at: Option<String>,
    pub started_at: Option<String>,
    pub completed_at: Option<String>,
    pub turn_ended: bool,
}

pub(crate) const INLINE_AGENT_LIMIT: usize = 3;

fn parse(iso: &str) -> Option<i64> {
    t3_shell_model::iso::parse(iso)
}

pub(crate) fn compute_elapsed_ms(start: &str, end: &str) -> Option<i64> {
    Some((parse(end)? - parse(start)?).max(0))
}

pub(crate) fn max_iso(a: Option<String>, b: Option<String>) -> Option<String> {
    match (a, b) {
        (None, b) => b,
        (a, None) => a,
        (Some(a), Some(b)) => match (parse(&a), parse(&b)) {
            (None, _) => Some(b),
            (_, None) => Some(a),
            (Some(a_ms), Some(b_ms)) => Some(if b_ms > a_ms { b } else { a }),
        },
    }
}

pub fn timeline_entry_run_id(entry: &TimelineEntry) -> Option<&str> {
    match &entry.kind {
        TimelineEntryKind::Message { message, .. } => (message.role == Role::Assistant)
            .then_some(message.run_id.as_deref())
            .flatten(),
        TimelineEntryKind::ProposedPlan(plan) => plan.run_id.as_deref(),
        TimelineEntryKind::Work(work) => work.run_id.as_deref(),
        TimelineEntryKind::Event(_) => None,
    }
}

pub(crate) fn is_steer_message(message: &ChatMessage) -> bool {
    matches!(
        message.input_intent.as_deref(),
        Some("steer" | "promoted_queued_to_steer")
    )
}

pub(crate) fn timeline_entry_is_steer(entry: &TimelineEntry) -> bool {
    entry
        .message()
        .is_some_and(|message| message.role == Role::User && is_steer_message(message))
}

pub fn timeline_entry_starts_response(entry: &TimelineEntry) -> bool {
    (entry.is_message_from(Role::User) && !timeline_entry_is_steer(entry))
        || entry
            .work()
            .is_some_and(|work| work.item_type_is("notification"))
}

pub(crate) fn timeline_entry_end(entry: &TimelineEntry) -> String {
    if let Some(message) = entry.message() {
        return message.updated_at.clone();
    }
    let item = entry.work().and_then(|work| work.projected_item());
    match item {
        Some(item) if matches!(status(item), "interrupted" | "cancelled") => {
            match iso_of(item, "completedAt") {
                Some(completed) => max_iso(Some(entry.created_at.clone()), Some(completed))
                    .unwrap_or_else(|| entry.created_at.clone()),
                None => entry.created_at.clone(),
            }
        }
        _ => entry.created_at.clone(),
    }
}

pub(crate) fn timeline_entry_is_compaction(entry: &TimelineEntry) -> bool {
    entry
        .work()
        .is_some_and(|work| work.source_activity_kind == Some("context-compaction"))
}

fn response_boundary_run_id(entry: &TimelineEntry) -> Option<&str> {
    match &entry.kind {
        TimelineEntryKind::Message { message, .. } => message.run_id.as_deref(),
        TimelineEntryKind::Work(work) => work.run_id.as_deref(),
        _ => None,
    }
}

pub(crate) fn last_response_boundary_index(entries: &[TimelineEntry]) -> Option<usize> {
    entries.iter().rposition(timeline_entry_starts_response)
}

pub(crate) fn derive_active_visual_response_run_ids(
    entries: &[TimelineEntry],
    unsettled_run_id: Option<&str>,
    is_working: bool,
) -> HashSet<String> {
    let mut run_ids = HashSet::new();
    let Some(unsettled) = unsettled_run_id else {
        return run_ids;
    };
    run_ids.insert(unsettled.to_owned());
    if !is_working {
        return run_ids;
    }
    let start = last_response_boundary_index(entries).map_or(0, |i| i + 1);
    for entry in &entries[start..] {
        if let Some(run) = timeline_entry_run_id(entry) {
            run_ids.insert(run.to_owned());
        }
    }
    run_ids
}

pub(crate) fn timeline_entry_failed_item(entry: &TimelineEntry) -> Option<&Value> {
    let item = match &entry.kind {
        TimelineEntryKind::Event(row) => Some(&row.item),
        TimelineEntryKind::Work(work) => work.projected_item(),
        _ => None,
    }?;
    (kind(item) == "error" && status(item) == "failed" && s(item, "parentItemId").is_none())
        .then_some(item)
}

pub(crate) fn failed_timeline_run_ids(
    entries: &[TimelineEntry],
    latest_run: Option<&LatestRun>,
) -> HashSet<String> {
    let mut failed = HashSet::new();
    if let Some(run) = latest_run.filter(|run| run.status == "failed") {
        failed.insert(run.run_id.clone());
    }
    for entry in entries {
        if let Some(run) = timeline_entry_failed_item(entry).and_then(run_id) {
            failed.insert(run.to_owned());
        }
    }
    failed
}

pub(crate) fn is_blank_settled_reply(message: &ChatMessage) -> bool {
    message.role == Role::Assistant
        && !message.streaming
        && message.attachments.is_empty()
        && message.text.trim().is_empty()
}

pub(crate) fn without_superseded_blank_replies(entries: Vec<TimelineEntry>) -> Vec<TimelineEntry> {
    let is_blank = |entry: &TimelineEntry| entry.message().is_some_and(is_blank_settled_reply);
    if !entries.iter().any(is_blank) {
        return entries;
    }
    let answered: HashSet<String> = entries
        .iter()
        .filter_map(|entry| {
            let message = entry.message()?;
            (message.role == Role::Assistant && !is_blank(entry)).then_some(message.run_id.clone()?)
        })
        .collect();
    entries
        .into_iter()
        .filter(|entry| match entry.message() {
            Some(message) => {
                !message
                    .run_id
                    .as_ref()
                    .is_some_and(|run| answered.contains(run))
                    || !is_blank(entry)
            }
            None => true,
        })
        .collect()
}

pub(crate) fn derive_terminal_assistant_message_ids(entries: &[TimelineEntry]) -> HashSet<String> {
    let mut last: Vec<(String, String)> = Vec::new();
    let mut null_turn_index = 0;
    for entry in entries {
        let Some(message) = entry.message() else {
            continue;
        };
        if message.role == Role::User {
            null_turn_index += 1;
            continue;
        }
        if entry.message_projected().is_some_and(|row| {
            kind(&row.item) == "assistant_message" && s(&row.item, "delivery") == Some("async")
        }) {
            continue;
        }
        let key = match &message.run_id {
            Some(run) => format!("turn:{run}"),
            None => format!("unkeyed:{null_turn_index}"),
        };
        match last.iter_mut().find(|(k, _)| *k == key) {
            Some(slot) => slot.1 = message.id.clone(),
            None => last.push((key, message.id.clone())),
        }
    }
    last.into_iter().map(|(_, id)| id).collect()
}

pub(crate) fn derive_unsettled_run_id(
    latest_run: Option<&LatestRun>,
    running_run_id: Option<&str>,
) -> Option<String> {
    if let Some(running) = running_run_id {
        return Some(running.to_owned());
    }
    let run = latest_run?;
    let settled = run.completed_at.is_some()
        && !matches!(run.status.as_str(), "running" | "starting" | "waiting");
    (!settled).then(|| run.run_id.clone())
}

pub(crate) fn is_live_subagent_item(item: &Value) -> bool {
    kind(item) == "subagent" && is_work_active(status(item))
}

pub(crate) fn live_subagent_card_entry_ids(entries: &[TimelineEntry]) -> HashSet<String> {
    let mut visible = HashSet::new();
    let mut batch: Vec<&TimelineEntry> = Vec::new();
    let flush = |batch: &mut Vec<&TimelineEntry>, visible: &mut HashSet<String>| {
        if !batch.is_empty()
            && batch.len() <= INLINE_AGENT_LIMIT
            && batch.iter().any(|entry| {
                entry
                    .event()
                    .is_some_and(|row| is_live_subagent_item(&row.item))
            })
        {
            visible.extend(batch.iter().map(|entry| entry.id.clone()));
        }
        batch.clear();
    };
    for entry in entries {
        let Some(row) = entry.event().filter(|row| kind(&row.item) == "subagent") else {
            flush(&mut batch, &mut visible);
            continue;
        };
        if let Some(previous) = batch.last().and_then(|e| e.event()) {
            if run_id(&previous.item) != run_id(&row.item)
                || s(&previous.item, "providerTurnId") != s(&row.item, "providerTurnId")
            {
                flush(&mut batch, &mut visible);
            }
        }
        batch.push(entry);
    }
    flush(&mut batch, &mut visible);
    visible
}

fn timeline_entry_fold_run_id(entry: &TimelineEntry, runless_key: Option<&str>) -> Option<String> {
    match &entry.kind {
        TimelineEntryKind::Work(work) if work.item_type_is("system_notice") => None,
        TimelineEntryKind::Message { message, .. } if message.role == Role::Assistant => message
            .run_id
            .clone()
            .or_else(|| runless_key.map(str::to_owned)),
        TimelineEntryKind::Work(work) => work
            .run_id
            .clone()
            .or_else(|| runless_key.map(str::to_owned)),
        TimelineEntryKind::Event(row)
            if timeline_entry_is_persistent_resource_card(entry)
                || kind(&row.item) == "subagent" =>
        {
            run_id(&row.item).or(runless_key).map(str::to_owned)
        }
        _ => None,
    }
}

#[derive(Default)]
struct SubagentWakeMatcher {
    tasks: HashMap<String, String>,
    threads: HashMap<String, String>,
}

impl SubagentWakeMatcher {
    fn record(&mut self, item: &Value, run: &str) {
        if kind(item) != "subagent" {
            return;
        }
        self.tasks.insert(
            s(item, "subagentId").unwrap_or("").to_owned(),
            run.to_owned(),
        );
        if let Some(child) = s(item, "childThreadId") {
            self.threads.insert(child.to_owned(), run.to_owned());
        }
    }

    fn matches(&self, item: Option<&Value>, run: &str) -> bool {
        let Some(item) = item.filter(|item| kind(item) == "notification") else {
            return false;
        };
        if matches!(s(item, "outcome"), Some("updated" | "unknown")) {
            return false;
        }
        let source = item.get("source").unwrap_or(&Value::Null);
        match s(source, "kind") {
            Some("delegated_task") => {
                let ids = arr(source, "taskIds");
                !ids.is_empty()
                    && ids.iter().all(|task| {
                        task.as_str()
                            .and_then(|t| self.tasks.get(t))
                            .map(String::as_str)
                            == Some(run)
                    })
            }
            Some("subagent") => {
                let source_run = s(item, "sourceRunId").map(str::to_owned).or_else(|| {
                    s(source, "childThreadId")
                        .filter(|c| !c.is_empty())
                        .and_then(|child| self.threads.get(child).cloned())
                });
                source_run.as_deref() == Some(run)
            }
            _ => false,
        }
    }
}

pub(crate) struct TurnGroup {
    pub entries: Vec<usize>,
    pub start_boundary: Option<String>,
    pub anchor_entry_id: String,
    /// (index into `entries`, index of the steer in the timeline).
    pub steer_segments: Vec<(usize, usize)>,
}

pub(crate) struct TurnGroups {
    pub groups: Vec<(String, TurnGroup)>,
    pub runless_key: Option<String>,
    pub completed_wake_ids: HashSet<String>,
}

impl TurnGroups {
    fn index_of(&self, run: &str) -> Option<usize> {
        self.groups.iter().position(|(key, _)| key == run)
    }
}

type FoldRunIdFn = dyn Fn(&TimelineEntry, Option<&str>, Option<&str>) -> Option<String>;

pub(crate) fn group_timeline_entries_by_turn(
    entries: &[TimelineEntry],
    fold_run_id: &FoldRunIdFn,
    separate_wake_run_ids: &HashSet<String>,
) -> TurnGroups {
    let mut prompt_index_by_run: HashMap<&str, usize> = HashMap::new();
    for (index, entry) in entries.iter().enumerate() {
        if !timeline_entry_starts_response(entry) {
            continue;
        }
        if let Some(run) = response_boundary_run_id(entry) {
            prompt_index_by_run.entry(run).or_insert(index);
        }
    }
    let mut result = TurnGroups {
        groups: Vec::new(),
        runless_key: None,
        completed_wake_ids: HashSet::new(),
    };
    let mut response_key: Option<String> = None;
    let mut pending_boundary: Option<(String, String)> = None;
    let mut wake_target: HashMap<String, String> = HashMap::new();
    let mut wakes = SubagentWakeMatcher::default();
    let mut previous_key: Option<String> = None;
    for (index, entry) in entries.iter().enumerate() {
        let wake = entry
            .work()
            .filter(|work| work.item_type_is("notification"));
        let wake_matches = match (&previous_key, wake.and_then(|w| w.run_id.as_deref())) {
            (Some(previous), Some(wake_run)) => {
                wake_run != previous
                    && !separate_wake_run_ids.contains(wake_run)
                    && wakes.matches(wake.and_then(|w| w.projected_item()), previous)
            }
            _ => false,
        };
        if wake_matches {
            let previous = previous_key.clone().unwrap_or_default();
            let wake = wake.expect("matched wake");
            wake_target.insert(wake.run_id.clone().unwrap_or_default(), previous);
            if let Some(item) = wake.projected_item() {
                if kind(item) == "notification"
                    && s(item, "outcome") == Some("completed")
                    && item.get("source").and_then(|src| s(src, "kind")) == Some("delegated_task")
                {
                    result.completed_wake_ids.insert(entry.id.clone());
                }
            }
        } else if timeline_entry_starts_response(entry) {
            pending_boundary = entries
                .get(index + 1)
                .map(|next| (entry.created_at.clone(), next.id.clone()));
            let boundary = response_boundary_run_id(entry);
            result.runless_key = match boundary {
                None => Some(format!("runless:{}", entry.id)),
                Some(_) => None,
            };
            response_key = boundary
                .map(str::to_owned)
                .or_else(|| result.runless_key.clone());
            previous_key = response_key.clone();
            continue;
        }
        if let Some(message) = entry.message().filter(|_| timeline_entry_is_steer(entry)) {
            let own = message.run_id.clone().or_else(|| response_key.clone());
            let steer_run = own.map(|own| wake_target.get(&own).cloned().unwrap_or(own));
            if let Some(group) = steer_run
                .and_then(|run| result.index_of(&run))
                .map(|i| &mut result.groups[i].1)
            {
                if !group.entries.is_empty() {
                    if group
                        .steer_segments
                        .last()
                        .is_some_and(|(start, _)| *start == group.entries.len())
                    {
                        group.steer_segments.pop();
                    }
                    group.steer_segments.push((group.entries.len(), index));
                }
            }
            continue;
        }
        let Some(own) = fold_run_id(
            entry,
            result.runless_key.as_deref(),
            response_key.as_deref(),
        ) else {
            continue;
        };
        let resolved = match &response_key {
            Some(key)
                if prompt_index_by_run
                    .get(own.as_str())
                    .is_some_and(|&p| p > index) =>
            {
                key.clone()
            }
            _ => own,
        };
        let run = wake_target.get(&resolved).cloned().unwrap_or(resolved);
        if let Some(row) = entry.event() {
            wakes.record(&row.item, &run);
        }
        previous_key = Some(run.clone());
        let group_index = match result.index_of(&run) {
            Some(i) => i,
            None => {
                let (start_boundary, anchor) = match pending_boundary.take() {
                    Some((created, anchor)) => (Some(created), anchor),
                    None => (None, entry.id.clone()),
                };
                result.groups.push((
                    run.clone(),
                    TurnGroup {
                        entries: Vec::new(),
                        start_boundary,
                        anchor_entry_id: anchor,
                        steer_segments: Vec::new(),
                    },
                ));
                result.groups.len() - 1
            }
        };
        result.groups[group_index].1.entries.push(index);
    }
    result
}

pub(crate) fn default_fold_run_id(
    entry: &TimelineEntry,
    runless: Option<&str>,
    _response: Option<&str>,
) -> Option<String> {
    timeline_entry_fold_run_id(entry, runless)
}

fn turn_group_is_streaming(entries: &[TimelineEntry], group: &TurnGroup) -> bool {
    group.entries.iter().any(|&i| {
        entries[i]
            .message()
            .is_some_and(|message| message.streaming)
    })
}

enum FoldReply {
    Assistant {
        id: String,
        text: String,
        phase: Option<String>,
        is_async: bool,
    },
    Steer,
    QuestionAnswer,
    InteractivePause,
    Reasoning,
    Work {
        tool_name: Option<String>,
    },
}

impl FoldReply {
    fn is_async_reply(&self) -> bool {
        matches!(self, FoldReply::Assistant { is_async: true, .. })
    }
}

const INTERACTIVE_REQUEST_TYPES: &[&str] = &[
    "user_input_request",
    "approval_request",
    "secret_request",
    "link_request",
    "feedback_request",
    "handoff_request",
];

fn turn_item_fold_reply(item: Option<&Value>) -> FoldReply {
    match item {
        Some(item) if kind(item) == "reasoning" => FoldReply::Reasoning,
        Some(item) if INTERACTIVE_REQUEST_TYPES.contains(&kind(item)) => {
            FoldReply::InteractivePause
        }
        _ => FoldReply::Work {
            tool_name: item
                .filter(|item| kind(item) == "dynamic_tool")
                .and_then(|item| s(item, "toolName"))
                .map(str::to_owned),
        },
    }
}

fn timeline_entry_fold_reply(entry: &TimelineEntry) -> Option<FoldReply> {
    match &entry.kind {
        TimelineEntryKind::Message { message, projected } if message.role == Role::Assistant => {
            if is_blank_settled_reply(message) {
                return None;
            }
            let item = projected
                .as_ref()
                .map(|row| &row.item)
                .filter(|item| kind(item) == "assistant_message");
            Some(FoldReply::Assistant {
                id: entry.id.clone(),
                text: message.text.clone(),
                phase: item.and_then(|item| s(item, "phase")).map(str::to_owned),
                is_async: item.and_then(|item| s(item, "delivery")) == Some("async"),
            })
        }
        TimelineEntryKind::Work(work) => Some(if work.question_answer.is_some() {
            FoldReply::QuestionAnswer
        } else if work.item_type_is("reasoning") {
            FoldReply::Reasoning
        } else {
            turn_item_fold_reply(work.projected_item())
        }),
        TimelineEntryKind::Event(row) => Some(turn_item_fold_reply(Some(&row.item))),
        _ => Some(turn_item_fold_reply(None)),
    }
}

fn tool_name_matches(entry: &FoldReply, names: &[&str]) -> bool {
    let FoldReply::Work {
        tool_name: Some(name),
    } = entry
    else {
        return false;
    };
    let lower = name.to_lowercase();
    names.iter().any(|candidate| {
        lower == *candidate
            || lower
                .strip_suffix(candidate)
                .is_some_and(|head| head.ends_with(['.', '_', ':', '/', '-']))
    })
}

const QUESTION_TOOLS: &[&str] = &["askuserquestion", "ask_question"];
const INTERACTIVE_PAUSE_TOOLS: &[&str] = &["askuserquestion", "ask_question", "request_secret"];
const HOUSEKEEPING_TOOLS: &[&str] = &[
    "watch_pull_request",
    "unwatch_pull_request",
    "link_pull_request",
    "link_pull_requests",
    "link_issue",
    "t3_background_wait",
    "taskstop",
    "manage_task",
    "t3_preview_close",
    "preview_close",
    "device_close",
    "t3_thread_organize",
];

fn reply_before(
    entries: &[FoldReply],
    index: usize,
    mut skip: impl FnMut(&FoldReply) -> bool,
) -> Option<&FoldReply> {
    for entry in entries[..index].iter().rev() {
        if matches!(entry, FoldReply::Reasoning) || skip(entry) {
            continue;
        }
        return matches!(entry, FoldReply::Assistant { .. }).then_some(entry);
    }
    None
}

fn has_rich_structure(text: &str) -> bool {
    text.lines().any(|line| {
        let hashes = line.chars().take_while(|c| *c == '#').count();
        let heading = (1..=6).contains(&hashes)
            && line[hashes..].starts_with(char::is_whitespace)
            && line[hashes..].trim_start().chars().next().is_some();
        let trimmed_end = line.trim_end();
        heading
            || line.starts_with("```")
            || (line.starts_with('|')
                && trimmed_end.len() >= 3
                && trimmed_end.ends_with('|')
                && line.len() > 1)
    })
}

fn list_item_count(text: &str) -> usize {
    text.lines()
        .filter(|line| {
            let line = line.trim_start();
            let rest = if let Some(rest) = line.strip_prefix(['-', '*', '+']) {
                rest
            } else {
                let digits = line.chars().take_while(char::is_ascii_digit).count();
                match line[digits..].strip_prefix('.') {
                    Some(rest) if digits > 0 => rest,
                    _ => return false,
                }
            };
            let trimmed = rest.trim_start();
            trimmed.len() < rest.len() && trimmed.chars().next().is_some_and(|c| !c.is_whitespace())
        })
        .count()
}

fn is_short_interim_narration(text: &str) -> bool {
    text.encode_utf16().count() < 320
        && !text.contains("\n\n")
        && !has_rich_structure(text)
        && list_item_count(text) == 0
        && looks_like_interim_narration(text)
}

fn is_thin_reply(text: &str) -> bool {
    text.encode_utf16().count() <= 260 && !has_rich_structure(text) && list_item_count(text) < 2
}

fn select_retained_turn_fold_assistant_ids(entries: &[FoldReply]) -> HashSet<String> {
    let mut retained = HashSet::new();
    for (index, entry) in entries.iter().enumerate() {
        if let FoldReply::Assistant {
            id, is_async: true, ..
        } = entry
        {
            retained.insert(id.clone());
            continue;
        }
        if matches!(entry, FoldReply::QuestionAnswer) {
            let reply = reply_before(entries, index, |skipped| {
                skipped.is_async_reply() || tool_name_matches(skipped, QUESTION_TOOLS)
            });
            if let Some(FoldReply::Assistant { id, phase, .. }) = reply {
                if phase.as_deref() != Some("commentary") {
                    retained.insert(id.clone());
                }
            }
        }
        if matches!(entry, FoldReply::Steer) {
            let mut crossed_pause = false;
            let reply = reply_before(entries, index, |skipped| {
                if skipped.is_async_reply() {
                    return true;
                }
                let pause = matches!(
                    skipped,
                    FoldReply::InteractivePause | FoldReply::QuestionAnswer
                ) || tool_name_matches(skipped, INTERACTIVE_PAUSE_TOOLS);
                crossed_pause |= pause;
                pause
            });
            let Some(FoldReply::Assistant {
                id, text, phase, ..
            }) = reply
            else {
                continue;
            };
            if phase.as_deref() == Some("commentary") {
                continue;
            }
            let text = text.trim();
            if crossed_pause
                || (text.encode_utf16().count() >= 120 && !is_short_interim_narration(text))
            {
                retained.insert(id.clone());
            }
        }
    }
    let Some(terminal_index) = entries.iter().rposition(|entry| {
        matches!(
            entry,
            FoldReply::Assistant {
                is_async: false,
                ..
            }
        )
    }) else {
        return retained;
    };
    let FoldReply::Assistant {
        text: terminal_text,
        ..
    } = &entries[terminal_index]
    else {
        return retained;
    };
    let terminal_text = terminal_text.trim();
    if !is_thin_reply(terminal_text) {
        return retained;
    }
    let mut housekeeping = 0;
    let reply = reply_before(entries, terminal_index, |skipped| {
        if let FoldReply::Assistant { text, is_async, .. } = skipped {
            return *is_async || text.trim().encode_utf16().count() < 180;
        }
        if !tool_name_matches(skipped, HOUSEKEEPING_TOOLS) {
            return false;
        }
        housekeeping += 1;
        housekeeping <= 4
    });
    if let Some(FoldReply::Assistant {
        id,
        text,
        phase: None,
        ..
    }) = reply
    {
        let text = text.trim();
        if text.encode_utf16().count() as f64 >= terminal_text.encode_utf16().count() as f64 * 1.5
            && !is_short_interim_narration(text)
        {
            retained.insert(id.clone());
        }
    }
    retained
}

pub(crate) fn derive_fold_retained_assistant_entry_ids(
    entries: &[TimelineEntry],
    separate_wake_run_ids: &HashSet<String>,
) -> HashSet<String> {
    let fold = |entry: &TimelineEntry, runless: Option<&str>, response: Option<&str>| {
        timeline_entry_fold_run_id(entry, runless).or_else(|| match entry.kind {
            TimelineEntryKind::Work(_) | TimelineEntryKind::Message { .. } => None,
            _ => response.map(str::to_owned),
        })
    };
    let groups = group_timeline_entries_by_turn(entries, &fold, separate_wake_run_ids);
    let mut retained = HashSet::new();
    for (_, group) in &groups.groups {
        if turn_group_is_streaming(entries, group) {
            continue;
        }
        let steer_starts: HashSet<usize> = group
            .steer_segments
            .iter()
            .map(|(start, _)| *start)
            .collect();
        let mut replies = Vec::new();
        for index in 0..=group.entries.len() {
            if steer_starts.contains(&index) {
                replies.push(FoldReply::Steer);
            }
            if let Some(reply) = group
                .entries
                .get(index)
                .and_then(|&i| timeline_entry_fold_reply(&entries[i]))
            {
                replies.push(reply);
            }
        }
        retained.extend(select_retained_turn_fold_assistant_ids(&replies));
    }
    retained
}

pub(crate) fn derive_standalone_trailing_work_entry_ids(
    entries: &[TimelineEntry],
    groups: &TurnGroups,
    terminal_ids: &HashSet<String>,
    unfolded: &HashSet<String>,
    runless_work_active: bool,
) -> HashSet<String> {
    let mut standalone = HashSet::new();
    for (run, group) in &groups.groups {
        if unfolded.contains(run)
            || (runless_work_active && Some(run) == groups.runless_key.as_ref())
            || turn_group_is_streaming(entries, group)
        {
            continue;
        }
        let Some(terminal) = group.entries.iter().rposition(|&i| {
            entries[i]
                .message()
                .is_some_and(|m| terminal_ids.contains(&m.id))
        }) else {
            continue;
        };
        for &i in &group.entries[terminal + 1..] {
            let entry = &entries[i];
            if let Some(work) = entry.work() {
                if !timeline_entry_is_compaction(entry)
                    && !work_entry_is_foldable_trailing_activity(work)
                {
                    standalone.insert(entry.id.clone());
                }
            }
        }
    }
    standalone
}

pub(crate) fn separate_subagent_wake_run_ids(
    latest_run: Option<&LatestRun>,
    unfolded: &HashSet<String>,
) -> HashSet<String> {
    let mut ids = unfolded.clone();
    if let Some(run) = latest_run.filter(|run| run.status != "completed") {
        ids.insert(run.run_id.clone());
    }
    ids
}

pub(crate) struct TurnFold {
    pub run_id: String,
    pub created_at: String,
    pub hidden_entry_ids: Vec<String>,
    pub entry_ids: Vec<String>,
    pub label: String,
}

pub(crate) struct TurnFoldInput<'a> {
    pub entries: &'a [TimelineEntry],
    pub groups: &'a TurnGroups,
    pub terminal_ids: &'a HashSet<String>,
    pub latest_run: Option<&'a LatestRun>,
    pub unfolded: &'a HashSet<String>,
    pub runless_work_active: bool,
    pub live_subagent_ids: &'a HashSet<String>,
    pub retained_reply_ids: &'a HashSet<String>,
}

pub(crate) fn derive_turn_folds(input: TurnFoldInput<'_>) -> HashMap<String, TurnFold> {
    let entries = input.entries;
    let mut interrupted: HashSet<&str> = HashSet::new();
    let mut stopped_at: HashMap<&str, String> = HashMap::new();
    for entry in entries {
        let Some(row) = entry.event() else {
            continue;
        };
        let item_kind = kind(&row.item);
        let Some(run) = run_id(&row.item)
            .filter(|_| matches!(item_kind, "run_interrupt_request" | "run_interrupt_result"))
        else {
            continue;
        };
        interrupted.insert(run);
        if item_kind == "run_interrupt_result" {
            let next = max_iso(stopped_at.get(run).cloned(), Some(entry.created_at.clone()))
                .unwrap_or_else(|| entry.created_at.clone());
            stopped_at.insert(run, next);
        }
    }
    let mut folds = HashMap::new();
    for (run, group) in &input.groups.groups {
        if input.unfolded.contains(run)
            || (interrupted.contains(run.as_str())
                && input.latest_run.is_none_or(|latest| latest.run_id == *run))
            || (input.runless_work_active && Some(run) == input.groups.runless_key.as_ref())
            || turn_group_is_streaming(entries, group)
        {
            continue;
        }
        let terminal_pos = group.entries.iter().rposition(|&i| {
            entries[i]
                .message()
                .is_some_and(|m| input.terminal_ids.contains(&m.id))
        });
        let terminal_index = terminal_pos.unwrap_or(group.entries.len());
        let visible_compaction = group
            .entries
            .iter()
            .rev()
            .find(|&&i| timeline_entry_is_compaction(&entries[i]))
            .map(|&i| entries[i].id.as_str());
        let mut hidden: Vec<String> = Vec::new();
        for (position, &i) in group.entries.iter().enumerate() {
            if Some(position) == terminal_pos {
                continue;
            }
            let entry = &entries[i];
            let is_compaction = timeline_entry_is_compaction(entry);
            let foldable_trailing = entry
                .work()
                .is_some_and(work_entry_is_foldable_trailing_activity);
            if !is_compaction && position > terminal_index && !foldable_trailing {
                continue;
            }
            if Some(entry.id.as_str()) == visible_compaction
                || timeline_entry_is_persistent_resource_card(entry)
                || input.live_subagent_ids.contains(&entry.id)
                || input.retained_reply_ids.contains(&entry.id)
                || timeline_entry_failed_item(entry).is_some()
            {
                continue;
            }
            if let Some(work) = entry.work() {
                if work.item_type_is("notification") && work.run_id.as_deref() == Some(run.as_str())
                {
                    continue;
                }
                if work.question_answer.is_some() {
                    continue;
                }
            }
            hidden.push(entry.id.clone());
        }
        if hidden.is_empty() {
            continue;
        }
        let hidden_set: HashSet<&str> = hidden.iter().map(String::as_str).collect();
        let hides_work = |indices: &[usize]| {
            indices.iter().any(|&i| {
                hidden_set.contains(entries[i].id.as_str())
                    && !timeline_entry_is_compaction(&entries[i])
            })
        };
        if !hides_work(&group.entries) {
            continue;
        }
        let (Some(&first), Some(&last)) = (group.entries.first(), group.entries.last()) else {
            continue;
        };
        let stopped_turn = interrupted.contains(run.as_str())
            || input
                .latest_run
                .is_some_and(|latest| latest.run_id == *run && latest.status == "interrupted");
        let late_subagents: HashSet<usize> = group
            .entries
            .iter()
            .enumerate()
            .filter(|(position, &i)| {
                *position > terminal_index && entries[i].event_item_type() == Some("subagent")
            })
            .map(|(_, &i)| i)
            .collect();
        let last_turn_entry = group
            .entries
            .iter()
            .rev()
            .find(|i| !late_subagents.contains(i))
            .copied()
            .unwrap_or(last);
        let stopped = stopped_at.get(run.as_str()).cloned();
        let last_work_end = timeline_entry_end(&entries[last_turn_entry]);
        let last_entry_end =
            max_iso(Some(last_work_end.clone()), stopped.clone()).unwrap_or(last_work_end);
        let latest_match = input.latest_run.filter(|latest| latest.run_id == *run);
        let elapsed = match latest_match
            .and_then(|l| Some((l.started_at.as_deref()?, l.completed_at.as_deref()?)))
        {
            Some((start, end)) => compute_elapsed_ms(start, end),
            None => {
                let terminal_updated = terminal_pos
                    .and_then(|p| entries[group.entries[p]].message())
                    .map(|m| m.updated_at.clone());
                let end = max_iso(terminal_updated, Some(last_entry_end.clone()))
                    .unwrap_or(last_entry_end.clone());
                compute_elapsed_ms(
                    group
                        .start_boundary
                        .as_deref()
                        .unwrap_or(&entries[first].created_at),
                    &end,
                )
            }
        };
        let duration = elapsed.map(|ms| format_duration(ms as f64));
        let label = match (stopped_turn, duration) {
            (true, Some(d)) => format!("You stopped after {d}"),
            (true, None) => "You stopped this response".to_owned(),
            (false, Some(d)) => format!("Worked for {d}"),
            (false, None) => "Worked".to_owned(),
        };
        let segment_hidden = |indices: &[usize]| -> Vec<String> {
            indices
                .iter()
                .filter(|&&i| hidden_set.contains(entries[i].id.as_str()))
                .map(|&i| entries[i].id.clone())
                .collect()
        };
        let first_end = group
            .steer_segments
            .first()
            .map_or(group.entries.len(), |(start, _)| *start);
        let first_segment = &group.entries[..first_end];
        folds.insert(
            group.anchor_entry_id.clone(),
            TurnFold {
                run_id: run.clone(),
                created_at: group
                    .start_boundary
                    .clone()
                    .unwrap_or_else(|| entries[first].created_at.clone()),
                hidden_entry_ids: segment_hidden(first_segment),
                entry_ids: first_segment
                    .iter()
                    .map(|&i| entries[i].id.clone())
                    .collect(),
                label,
            },
        );
        for (segment, &(start, steer_index)) in group.steer_segments.iter().enumerate() {
            let end = group
                .steer_segments
                .get(segment + 1)
                .map_or(group.entries.len(), |(s, _)| *s);
            let indices = &group.entries[start..end];
            let Some(&anchor) = indices.first() else {
                continue;
            };
            if !hides_work(indices) {
                continue;
            }
            let steer = &entries[steer_index];
            let initial = if segment == group.steer_segments.len() - 1 {
                stopped.clone()
            } else {
                None
            };
            let end_at = indices
                .iter()
                .filter(|i| !late_subagents.contains(i))
                .map(|&i| timeline_entry_end(&entries[i]))
                .fold(initial, |acc, value| max_iso(acc, Some(value)))
                .unwrap_or_else(|| steer.created_at.clone());
            let segment_ms = compute_elapsed_ms(&steer.created_at, &end_at);
            folds.insert(
                entries[anchor].id.clone(),
                TurnFold {
                    run_id: format!("{run}:steer:{}", steer.id),
                    created_at: steer.created_at.clone(),
                    hidden_entry_ids: segment_hidden(indices),
                    entry_ids: indices.iter().map(|&i| entries[i].id.clone()).collect(),
                    label: match segment_ms {
                        Some(ms) => format!("Continued for {}", format_duration(ms as f64)),
                        None => "Continued".to_owned(),
                    },
                },
            );
        }
    }
    folds
}

pub(crate) fn retained_assistant_reply_entry_ids(entries: &[TimelineEntry]) -> HashSet<String> {
    let mut replies = HashSet::new();
    let mut last_output: Vec<(String, usize)> = Vec::new();
    for (index, entry) in entries.iter().enumerate() {
        if entry.message_projected().is_some_and(|row| {
            kind(&row.item) == "assistant_message" && s(&row.item, "phase") == Some("final_answer")
        }) {
            replies.insert(entry.id.clone());
        }
        let Some(attempt) = entry.attempt.as_ref().filter(|a| a.status == "superseded") else {
            continue;
        };
        let skip = match &entry.kind {
            TimelineEntryKind::Message { message, .. } => message.role == Role::User,
            TimelineEntryKind::Work(work) => {
                work.item_type_is("system_notice") || work.item_type_is("notification")
            }
            _ => true,
        };
        if skip {
            continue;
        }
        let previous = last_output
            .iter()
            .find(|(id, _)| *id == attempt.id)
            .map(|(_, i)| &entries[*i]);
        let deferred_end = previous
            .and_then(TimelineEntry::work)
            .and_then(|w| w.projected_item())
            .and_then(|item| item.get("deferredWork"))
            .and_then(|d| crate::json::i(d, "lastOrdinal"));
        let ordinal = match &entry.kind {
            TimelineEntryKind::Work(work) => work.projected_item().map(crate::json::ordinal),
            TimelineEntryKind::Message { projected, .. } => projected
                .as_ref()
                .map(|row| crate::json::ordinal(&row.item)),
            _ => None,
        };
        if let (Some(end), Some(ordinal)) = (deferred_end, ordinal) {
            if end > ordinal {
                continue;
            }
        }
        match last_output.iter_mut().find(|(id, _)| *id == attempt.id) {
            Some(slot) => slot.1 = index,
            None => last_output.push((attempt.id.clone(), index)),
        }
    }
    for (_, index) in last_output {
        let entry = &entries[index];
        let TimelineEntryKind::Message { message, projected } = &entry.kind else {
            continue;
        };
        let Some(item) = projected.as_ref().map(|row| &row.item) else {
            continue;
        };
        let superseded_at = entry
            .attempt
            .as_ref()
            .and_then(|a| a.completed_at.as_deref())
            .and_then(parse);
        if !message.streaming
            && kind(item) == "assistant_message"
            && item.get("phase").is_none_or(Value::is_null)
            && status(item) == "completed"
        {
            if let (Some(completed), Some(superseded)) = (ms(item, "completedAt"), superseded_at) {
                if completed < superseded {
                    replies.insert(entry.id.clone());
                }
            }
        }
    }
    replies
}

pub(crate) struct SupersededAttemptFold {
    pub deferred_work_item_ids: Vec<String>,
    pub run_id: String,
    pub attempt_id: String,
    pub created_at: String,
    pub hidden_entry_ids: Vec<String>,
}

pub(crate) fn derive_superseded_attempt_folds(
    entries: &[TimelineEntry],
    unfolded: &HashSet<String>,
    live_subagent_ids: &HashSet<String>,
    retained_reply_ids: &HashSet<String>,
) -> HashMap<String, SupersededAttemptFold> {
    let retained_attempts: HashSet<&str> = entries
        .iter()
        .filter(|entry| retained_reply_ids.contains(&entry.id))
        .filter_map(|entry| entry.attempt.as_ref().map(|a| a.id.as_str()))
        .collect();
    let mut by_attempt: Vec<(String, Vec<&TimelineEntry>)> = Vec::new();
    for entry in entries {
        let Some(attempt) = entry.attempt.as_ref().filter(|a| a.status == "superseded") else {
            continue;
        };
        if retained_attempts.contains(attempt.id.as_str())
            || unfolded.contains(&attempt.run_id)
            || entry.is_message_from(Role::User)
            || entry.event_item_type() == Some("handoff")
            || timeline_entry_is_persistent_resource_card(entry)
            || live_subagent_ids.contains(&entry.id)
            || entry
                .work()
                .is_some_and(|w| w.item_type_is("system_notice"))
        {
            continue;
        }
        match by_attempt.iter_mut().find(|(id, _)| *id == attempt.id) {
            Some((_, list)) => list.push(entry),
            None => by_attempt.push((attempt.id.clone(), vec![entry])),
        }
    }
    let mut folds = HashMap::new();
    for (_, list) in by_attempt {
        let first = list[0];
        let Some(attempt) = &first.attempt else {
            continue;
        };
        folds.insert(
            first.id.clone(),
            SupersededAttemptFold {
                deferred_work_item_ids: list
                    .iter()
                    .filter_map(|entry| {
                        let row = entry.work()?.projected.as_ref()?;
                        row.item.get("deferredWork").filter(|d| !d.is_null())?;
                        Some(row.source_item_id.clone())
                    })
                    .collect(),
                run_id: attempt.run_id.clone(),
                attempt_id: attempt.id.clone(),
                created_at: first.created_at.clone(),
                hidden_entry_ids: list.iter().map(|entry| entry.id.clone()).collect(),
            },
        );
    }
    folds
}

pub(crate) fn derive_in_flight_steer_answer_ids(entries: &[TimelineEntry]) -> HashSet<String> {
    let mut ids = HashSet::new();
    let mut awaiting = false;
    let mut candidate: Option<String> = None;
    for entry in entries {
        if entry.work().is_some_and(|w| w.item_type_is("reasoning")) {
            continue;
        }
        let reply = entry.message().filter(|m| m.role == Role::Assistant);
        if let (Some(c), Some(_)) = (&candidate, reply) {
            ids.insert(c.clone());
        }
        candidate = None;
        if timeline_entry_is_steer(entry) {
            awaiting = true;
        } else if entry.is_message_from(Role::User) {
            awaiting = false;
        } else if let Some(reply) = reply.filter(|_| awaiting) {
            candidate = Some(reply.id.clone());
            awaiting = false;
        }
    }
    ids
}

pub(crate) fn running_subagents_at_run_tail(entries: &[TimelineEntry], run: &str) -> usize {
    let mut running = 0;
    for entry in entries.iter().rev() {
        if let Some(message) = entry.message() {
            if message.role == Role::Assistant
                && !message.streaming
                && message.run_id.as_deref() == Some(run)
            {
                continue;
            }
        }
        let Some(row) = entry.event() else {
            break;
        };
        if kind(&row.item) != "subagent" || run_id(&row.item) != Some(run) {
            break;
        }
        if is_live_subagent_item(&row.item) {
            running += 1;
        }
    }
    running
}

pub(crate) fn waiting_on_subagents_label(count: usize) -> String {
    if count == 1 {
        "Waiting on a subagent".to_owned()
    } else {
        format!("Waiting on {count} subagents")
    }
}
