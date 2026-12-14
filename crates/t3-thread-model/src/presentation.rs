use std::collections::HashSet;

use serde_json::{Map, Value};

use crate::entries::{Tone, ToolLifecycleStatus, WorkLogEntry};
use crate::json::{i, kind, s};
use crate::tools::{
    classify_tool_activity, collect_tool_file_paths, dynamic_tool_title, format_read_tool_label,
    format_search_tool_label, tool_output_indicates_failure, ToolActivityAction,
};

const TOOL_LIFECYCLE_ITEM_TYPES: &[&str] = &[
    "command_execution",
    "file_change",
    "mcp_tool_call",
    "dynamic_tool_call",
    "collab_agent_tool_call",
    "web_search",
    "image_view",
];

/// `workLogEntryIsToolLike` (`session-logic.ts`).
pub fn work_log_entry_is_tool_like(entry: &WorkLogEntry) -> bool {
    matches!(entry.tone, Tone::Tool | Tone::Thinking | Tone::Error) || entry.command.is_some()
}

fn presentation_is_tool_like(entry: &WorkLogEntry) -> bool {
    matches!(entry.tone, Tone::Tool | Tone::Thinking | Tone::Error)
        || entry
            .command
            .as_deref()
            .is_some_and(|c| !c.trim().is_empty())
        || entry
            .item_type
            .as_deref()
            .is_some_and(|t| TOOL_LIFECYCLE_ITEM_TYPES.contains(&t))
}

fn indicates_failure(entry: &WorkLogEntry, include_command: bool) -> bool {
    if entry.tone == Tone::Error
        || matches!(
            entry.tool_lifecycle_status,
            Some(ToolLifecycleStatus::Failed | ToolLifecycleStatus::Declined)
        )
    {
        return true;
    }
    if !presentation_is_tool_like(entry) || entry.item_type_is("reasoning") {
        return false;
    }
    if let Some(item) = entry
        .item
        .as_ref()
        .filter(|item| kind(item) == "command_execution")
    {
        if let Some(code) = i(item, "exitCode") {
            return code != 0;
        }
        if item.get("outputIndicatesFailure").and_then(Value::as_bool) == Some(true) {
            return true;
        }
        if let Some(output) = s(item, "output").filter(|o| !o.is_empty()) {
            let head =
                String::from_utf16_lossy(&output.encode_utf16().take(32_768).collect::<Vec<u16>>());
            if tool_output_indicates_failure(&head) {
                return true;
            }
        }
    }
    let output = if include_command {
        [entry.detail.as_deref(), entry.command.as_deref()]
            .into_iter()
            .flatten()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    } else {
        entry.detail.clone().unwrap_or_default()
    };
    !output.is_empty() && tool_output_indicates_failure(&output)
}

pub fn work_entry_indicates_tool_failure(entry: &WorkLogEntry) -> bool {
    indicates_failure(entry, true)
}

pub fn work_entry_display_indicates_tool_failure(entry: &WorkLogEntry) -> bool {
    indicates_failure(entry, false)
}

pub fn work_entry_indicates_tool_success(entry: &WorkLogEntry) -> bool {
    if !work_log_entry_is_tool_like(entry)
        || work_entry_indicates_tool_failure(entry)
        || (entry.tone == Tone::Thinking && !entry.item_type_is("reasoning"))
    {
        return false;
    }
    !matches!(
        entry.tool_lifecycle_status,
        Some(
            ToolLifecycleStatus::Failed
                | ToolLifecycleStatus::Declined
                | ToolLifecycleStatus::InProgress
                | ToolLifecycleStatus::Stopped
                | ToolLifecycleStatus::Idle
        )
    )
}

pub fn work_entry_indicates_tool_neutral_status(entry: &WorkLogEntry) -> bool {
    work_log_entry_is_tool_like(entry)
        && !work_entry_indicates_tool_failure(entry)
        && !work_entry_indicates_tool_success(entry)
}

pub fn work_entry_is_foldable_trailing_activity(entry: &WorkLogEntry) -> bool {
    entry.tool_lifecycle_status != Some(ToolLifecycleStatus::InProgress)
        && !work_entry_display_indicates_tool_failure(entry)
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ToolCallVisibility {
    #[default]
    ShowAll,
    HideSuccessful,
    HideAll,
    Zen,
}

const HIDEABLE_TOOL_CALL_ITEM_TYPES: &[&str] = &[
    "command_execution",
    "file_change",
    "file_search",
    "web_search",
    "dynamic_tool",
];

pub fn work_entry_hidden_by_tool_call_visibility(
    entry: &WorkLogEntry,
    visibility: ToolCallVisibility,
) -> bool {
    if visibility == ToolCallVisibility::ShowAll
        || !entry
            .item_type
            .as_deref()
            .is_some_and(|t| HIDEABLE_TOOL_CALL_ITEM_TYPES.contains(&t))
    {
        return false;
    }
    if visibility != ToolCallVisibility::HideSuccessful {
        return true;
    }
    entry.tool_lifecycle_status == Some(ToolLifecycleStatus::Completed)
        && !work_entry_display_indicates_tool_failure(entry)
}

pub fn normalize_compact_tool_label(value: &str) -> String {
    let trimmed = value.trim_end();
    let lower = trimmed.to_lowercase();
    for suffix in ["completed", "complete"] {
        if lower.ends_with(suffix) {
            let head = &trimmed[..trimmed.len() - suffix.len()];
            if head.len() < trimmed.len() && head.ends_with(char::is_whitespace) {
                return head.trim().to_owned();
            }
        }
    }
    value.trim().to_owned()
}

fn is_local_code_search(entry: &WorkLogEntry) -> bool {
    entry.item_type_is("file_search")
        || (entry.item_type_is("web_search")
            && contains_word(
                &normalize_compact_tool_label(entry.tool_title.as_deref().unwrap_or(&entry.label))
                    .to_lowercase(),
                "grep",
            ))
}

fn contains_word(text: &str, word: &str) -> bool {
    let bytes = text.as_bytes();
    text.match_indices(word).any(|(index, _)| {
        let before = index == 0 || !is_word_byte(bytes[index - 1]);
        let end = index + word.len();
        let after = end >= bytes.len() || !is_word_byte(bytes[end]);
        before && after
    })
}

fn is_word_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ToolGroupAction {
    Read,
    Edit,
    Command,
    ThreadCreate,
    FileSearch,
    CodeSearch,
    Search,
    Other,
    Update,
}

impl ToolGroupAction {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Read => "read",
            Self::Edit => "edit",
            Self::Command => "command",
            Self::ThreadCreate => "thread-create",
            Self::FileSearch => "file-search",
            Self::CodeSearch => "code-search",
            Self::Search => "search",
            Self::Other => "other",
            Self::Update => "update",
        }
    }
}

/// `toolGroupAction`, without T3 MCP tool presentations.
pub fn tool_group_action(entry: &WorkLogEntry) -> ToolGroupAction {
    if entry.item_type_is("thread_created") {
        return ToolGroupAction::ThreadCreate;
    }
    if entry.viewed_image_path.is_some() {
        return ToolGroupAction::Read;
    }
    if entry.item_type_is("approval_request") || entry.item_type_is("user_input_request") {
        return if presentation_is_tool_like(entry) {
            ToolGroupAction::Other
        } else {
            ToolGroupAction::Update
        };
    }
    let item = entry.item.as_ref();
    if let Some(item) = item.filter(|item| kind(item) == "file_search") {
        if let (Some(title), Some(pattern)) = (
            s(item, "title").filter(|t| !t.is_empty()),
            s(item, "pattern").filter(|p| !p.is_empty()),
        ) {
            let mut data = Map::new();
            data.insert("globPattern".into(), Value::from(pattern));
            if let Some(glob_label) = format_search_tool_label(Some(&data)) {
                if title == glob_label || title.starts_with(&format!("{glob_label} in ")) {
                    return ToolGroupAction::FileSearch;
                }
            }
        }
    }
    let mut data = entry
        .tool_data
        .as_ref()
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let tool_name = match item {
        Some(item) if kind(item) == "dynamic_tool" => s(item, "toolName").map(str::to_owned),
        _ => data
            .get("toolName")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| entry.tool_title.clone()),
    };
    if let Some(name) = tool_name.filter(|n| !n.is_empty()) {
        data.insert("toolName".into(), Value::from(name));
    }
    let item_type = match entry.item_type.as_deref() {
        Some(t @ ("command_execution" | "file_change" | "web_search")) => Some(t),
        Some("dynamic_tool") => Some("dynamic_tool_call"),
        _ => None,
    };
    let classified = classify_tool_activity(item_type, None, Some(&data));
    if classified == ToolActivityAction::Read {
        return ToolGroupAction::Read;
    }
    if classified == ToolActivityAction::FileChange || entry.item_type_is("file_change") {
        return ToolGroupAction::Edit;
    }
    if classified == ToolActivityAction::Command
        || entry.item_type_is("command_execution")
        || entry.command.is_some()
    {
        return ToolGroupAction::Command;
    }
    if classified == ToolActivityAction::Search {
        return if entry.item_type_is("web_search") && !is_local_code_search(entry) {
            ToolGroupAction::Search
        } else {
            ToolGroupAction::CodeSearch
        };
    }
    if is_local_code_search(entry) {
        return ToolGroupAction::CodeSearch;
    }
    if entry.item_type_is("web_search") {
        return ToolGroupAction::Search;
    }
    if entry.changed_files.as_ref().is_some_and(|f| !f.is_empty()) {
        return ToolGroupAction::Edit;
    }
    if presentation_is_tool_like(entry) {
        ToolGroupAction::Other
    } else {
        ToolGroupAction::Update
    }
}

fn tool_group_entry_files(action: ToolGroupAction, entry: &WorkLogEntry) -> Vec<String> {
    if action == ToolGroupAction::Edit {
        return entry.changed_files.clone().unwrap_or_default();
    }
    match entry
        .item
        .as_ref()
        .filter(|item| kind(item) == "dynamic_tool")
    {
        Some(item) => collect_tool_file_paths(
            &serde_json::json!({ "input": item.get("input").cloned().unwrap_or(Value::Null) }),
        ),
        None => entry
            .tool_data
            .as_ref()
            .map(collect_tool_file_paths)
            .unwrap_or_default(),
    }
}

fn tool_group_action_count(action: ToolGroupAction, entries: &[&WorkLogEntry]) -> usize {
    if action != ToolGroupAction::Edit && action != ToolGroupAction::Read {
        return entries.len();
    }
    let mut files = HashSet::new();
    let mut without_files = 0;
    for entry in entries {
        let entry_files = tool_group_entry_files(action, entry);
        if entry_files.is_empty() {
            without_files += 1;
        } else {
            files.extend(entry_files);
        }
    }
    files.len() + without_files
}

fn plural(count: usize, one: &str, other: &str) -> String {
    if count == 1 {
        one.replace("{count}", &count.to_string())
    } else {
        other.replace("{count}", &count.to_string())
    }
}

fn tool_group_action_label(action: ToolGroupAction, count: usize) -> String {
    match action {
        ToolGroupAction::Read => plural(count, "Read {count} file", "Read {count} files"),
        ToolGroupAction::Edit => plural(count, "Changed {count} file", "Changed {count} files"),
        ToolGroupAction::Command => plural(count, "Ran {count} command", "Ran {count} commands"),
        ToolGroupAction::ThreadCreate => {
            plural(count, "Created {count} thread", "Created {count} threads")
        }
        ToolGroupAction::Search => plural(
            count,
            "Searched the web {count} time",
            "Searched the web {count} times",
        ),
        ToolGroupAction::FileSearch => "Searched files".to_owned(),
        ToolGroupAction::CodeSearch => plural(
            count,
            "Searched code {count} time",
            "Searched code {count} times",
        ),
        ToolGroupAction::Other => plural(count, "Used {count} tool", "Used {count} tools"),
        ToolGroupAction::Update => {
            plural(count, "Received {count} update", "Received {count} updates")
        }
    }
}

fn join_clauses(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [only] => only.clone(),
        [first, second] => format!("{first} and {second}"),
        [init @ .., last] => format!("{}, and {last}", init.join(", ")),
    }
}

fn summary_action_priority(action: ToolGroupAction) -> u8 {
    match action {
        ToolGroupAction::Command | ToolGroupAction::Edit | ToolGroupAction::ThreadCreate => 0,
        ToolGroupAction::Other | ToolGroupAction::Update => 2,
        _ => 1,
    }
}

fn summarized_steps<'a>(entries: &[&'a WorkLogEntry]) -> Vec<&'a WorkLogEntry> {
    let steps: Vec<&WorkLogEntry> = entries
        .iter()
        .copied()
        .filter(|entry| !entry.item_type_is("approval_request"))
        .collect();
    if steps.is_empty() {
        entries.to_vec()
    } else {
        steps
    }
}

fn lowercase_first(label: &str) -> String {
    let mut chars = label.chars();
    match chars.next() {
        Some(first) => first.to_lowercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// `summarizeToolGroup`: "Ran 2 commands and read 3 files", with whether any step failed.
pub fn summarize_tool_group(entries: &[WorkLogEntry]) -> (String, bool) {
    let tool_entries: Vec<&WorkLogEntry> = entries
        .iter()
        .filter(|e| !e.item_type_is("reasoning"))
        .collect();
    if !entries.is_empty() && tool_entries.is_empty() {
        let summary = if entries.len() == 1 {
            "Thought".to_owned()
        } else {
            format!("Thought (×{})", entries.len())
        };
        return (summary, false);
    }
    let steps = summarized_steps(&tool_entries);
    let mut groups: Vec<(ToolGroupAction, Vec<&WorkLogEntry>)> = Vec::new();
    let mut sources: Vec<(String, Value)> = Vec::new();
    for entry in &steps {
        if let Some(source) = &entry.tool_source {
            let key = s(source, "key").unwrap_or("").to_owned();
            match sources.iter_mut().find(|(k, _)| *k == key) {
                Some(slot) => slot.1 = source.clone(),
                None => sources.push((key, source.clone())),
            }
            continue;
        }
        let action = tool_group_action(entry);
        match groups.iter_mut().find(|(a, _)| *a == action) {
            Some((_, list)) => list.push(entry),
            None => groups.push((action, vec![entry])),
        }
    }
    struct Summary {
        index: usize,
        count: usize,
        priority: u8,
        label: String,
        failed: usize,
    }
    let summaries: Vec<Summary> = groups
        .iter()
        .enumerate()
        .map(|(index, (action, list))| Summary {
            index,
            count: list.len(),
            priority: summary_action_priority(*action),
            label: tool_group_action_label(*action, tool_group_action_count(*action, list)),
            failed: list
                .iter()
                .filter(|e| work_entry_display_indicates_tool_failure(e))
                .count(),
        })
        .collect();
    let mut selected: Vec<&Summary> = summaries.iter().collect();
    selected.sort_by_key(|summary| (summary.priority, summary.index));
    selected.truncate(2);
    selected.sort_by_key(|summary| summary.index);
    let mut labels: Vec<String> = selected
        .iter()
        .map(|summary| summary.label.clone())
        .collect();
    if !sources.is_empty() {
        let mut names: Vec<String> = Vec::new();
        for (_, source) in &sources {
            let name = s(source, "name").unwrap_or("").to_owned();
            if !names.contains(&name) {
                names.push(name);
            }
        }
        let joined = join_clauses(&names);
        let all_integrations = sources
            .iter()
            .all(|(_, source)| s(source, "kind") == Some("integration"));
        labels.insert(
            0,
            if all_integrations {
                if names.len() == 1 {
                    format!("Used {joined} integration")
                } else {
                    format!("Used {joined} integrations")
                }
            } else {
                format!("Used {joined}")
            },
        );
    }
    let sourced = steps
        .iter()
        .filter(|entry| entry.tool_source.is_some())
        .count();
    let remaining =
        steps.len() as i64 - sourced as i64 - selected.iter().map(|s| s.count as i64).sum::<i64>();
    if remaining > 0 {
        let remaining = remaining as usize;
        labels.push(plural(
            remaining,
            "Performed {count} other action",
            "Performed {count} other actions",
        ));
    }
    let sentence: Vec<String> = labels
        .iter()
        .enumerate()
        .map(|(index, label)| {
            if index == 0 {
                label.clone()
            } else {
                lowercase_first(label)
            }
        })
        .collect();
    (
        join_clauses(&sentence),
        summaries.iter().any(|summary| summary.failed > 0),
    )
}

/// `toolGroupSummaryKind`.
pub fn tool_group_summary_kind(entries: &[WorkLogEntry]) -> &'static str {
    let tool_entries: Vec<&WorkLogEntry> = entries
        .iter()
        .filter(|e| !e.item_type_is("reasoning"))
        .collect();
    if !entries.is_empty() && tool_entries.is_empty() {
        return "reasoning";
    }
    let steps = summarized_steps(&tool_entries);
    let mut actions: Vec<ToolGroupAction> = Vec::new();
    for entry in &steps {
        let action = tool_group_action(entry);
        if !actions.contains(&action) {
            actions.push(action);
        }
    }
    if actions.len() != 1 {
        return "mixed";
    }
    if actions[0] != ToolGroupAction::Other {
        return actions[0].as_str();
    }
    let mut kinds: Vec<&'static str> = Vec::new();
    for entry in &steps {
        let fallback = if entry.item_type_is("dynamic_tool") {
            "dynamic-tool"
        } else if entry.item_type_is("subagent") || entry.tone == Tone::Thinking {
            "agent-tool"
        } else if entry.tone == Tone::Tool {
            "tone-tool"
        } else {
            "other"
        };
        if !kinds.contains(&fallback) {
            kinds.push(fallback);
        }
    }
    if kinds.len() == 1 {
        kinds[0]
    } else {
        "mixed"
    }
}

/// `liveActivityToolStatus`.
pub fn live_activity_tool_status(
    status: Option<ToolLifecycleStatus>,
    present_tense: bool,
) -> ToolLifecycleStatus {
    match status {
        Some(
            s @ (ToolLifecycleStatus::Failed
            | ToolLifecycleStatus::Declined
            | ToolLifecycleStatus::Stopped
            | ToolLifecycleStatus::Idle),
        ) => s,
        Some(ToolLifecycleStatus::InProgress) => ToolLifecycleStatus::InProgress,
        _ if present_tense => ToolLifecycleStatus::InProgress,
        _ => ToolLifecycleStatus::Completed,
    }
}

pub fn generic_command_status_label(status: ToolLifecycleStatus) -> &'static str {
    match status {
        ToolLifecycleStatus::InProgress => "Running command",
        ToolLifecycleStatus::Failed => "Failed command",
        ToolLifecycleStatus::Declined => "Declined command",
        ToolLifecycleStatus::Stopped => "Stopped command",
        _ => "Ran command",
    }
}

pub fn commandless_command_label(
    entry: &WorkLogEntry,
    status: ToolLifecycleStatus,
) -> Option<&'static str> {
    if !entry.item_type_is("command_execution")
        || entry
            .command
            .as_deref()
            .is_some_and(|c| !c.trim().is_empty())
    {
        return None;
    }
    let title = match &entry.item {
        Some(item) => s(item, "title").map(str::to_owned),
        None => Some(
            entry
                .tool_title
                .clone()
                .filter(|t| !t.is_empty())
                .unwrap_or_else(|| entry.label.clone()),
        ),
    };
    let title = title.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty());
    match title {
        None => Some(generic_command_status_label(status)),
        Some(title)
            if matches!(
                normalize_compact_tool_label(&title).as_str(),
                "Ran command" | "Run command" | "Command"
            ) =>
        {
            Some(generic_command_status_label(status))
        }
        Some(_) => None,
    }
}

fn collapse_whitespace(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The command as shown; upstream's shell parser that hides wrappers is not ported.
pub fn command_display_text(command: &str) -> String {
    command
        .trim()
        .chars()
        .map(|c| {
            if c.is_control() && c != '\n' && c != '\t' {
                '�'
            } else {
                c
            }
        })
        .collect()
}

/// The program a command runs: its first word's file name.
pub fn command_program_name(command: &str) -> Option<String> {
    let first = command
        .split_whitespace()
        .find(|word| !word.contains('='))?;
    let first = first.trim_matches(|c| c == '"' || c == '\'');
    let name = first.rsplit(['/', '\\']).next().unwrap_or(first);
    (!name.is_empty()).then(|| name.to_owned())
}

pub fn format_workspace_relative_path(path: &str, workspace_root: Option<&str>) -> String {
    let Some(root) = workspace_root
        .map(|r| r.trim_end_matches(['/', '\\']))
        .filter(|r| !r.is_empty())
    else {
        return path.to_owned();
    };
    match path.strip_prefix(root) {
        Some(rest) if rest.starts_with(['/', '\\']) => rest[1..].to_owned(),
        _ => path.to_owned(),
    }
}

fn read_raw_paths(entry: &WorkLogEntry) -> Vec<String> {
    if let Some(changed) = entry.changed_files.as_ref().filter(|c| !c.is_empty()) {
        return changed.clone();
    }
    if let Some(item) = entry
        .item
        .as_ref()
        .filter(|item| kind(item) == "dynamic_tool")
    {
        let paths = collect_tool_file_paths(
            &serde_json::json!({ "input": item.get("input").cloned().unwrap_or(Value::Null) }),
        );
        if !paths.is_empty() {
            return paths;
        }
    }
    entry
        .tool_data
        .as_ref()
        .filter(|d| d.is_object())
        .map(collect_tool_file_paths)
        .unwrap_or_default()
}

fn dynamic_title_of(entry: &WorkLogEntry) -> Option<String> {
    let item = entry
        .item
        .as_ref()
        .filter(|item| kind(item) == "dynamic_tool")?;
    dynamic_tool_title(s(item, "toolName"), item.get("input"), s(item, "title"))
}

/// `workEntryDisplayLabel`.
pub fn work_entry_display_label(entry: &WorkLogEntry, workspace_root: Option<&str>) -> String {
    if entry.item_type_is("system_notice") {
        return entry.label.clone();
    }
    if entry.item_type_is("reasoning") || entry.tone == Tone::Thinking {
        let thought = entry
            .detail
            .as_deref()
            .map(collapse_whitespace)
            .unwrap_or_default();
        return if thought.is_empty() {
            entry.label.clone()
        } else {
            thought
        };
    }
    if let Some(command) = entry.command.as_deref().filter(|c| !c.trim().is_empty()) {
        return command_display_text(command);
    }
    if let Some(label) = commandless_command_label(
        entry,
        live_activity_tool_status(entry.tool_lifecycle_status, false),
    ) {
        return label.to_owned();
    }
    let action = tool_group_action(entry);
    let is_search = matches!(
        action,
        ToolGroupAction::FileSearch | ToolGroupAction::CodeSearch | ToolGroupAction::Search
    );
    if is_search {
        let label = if entry.item_type_is("file_search") {
            Some(entry.label.clone())
        } else {
            format_search_tool_label(entry.tool_data.as_ref().and_then(Value::as_object))
        };
        if let Some(label) = label.filter(|l| !l.is_empty()) {
            return label;
        }
    }
    let read_paths: Vec<String> = if action == ToolGroupAction::Read {
        read_raw_paths(entry)
            .iter()
            .map(|p| format_workspace_relative_path(p, workspace_root))
            .collect()
    } else {
        Vec::new()
    };
    if let Some(first) = read_paths.first().filter(|p| !p.is_empty()) {
        return format_read_tool_label(first, read_paths.len() - 1);
    }
    let provider_retry = entry.projected_item().is_some_and(|item| {
        kind(item) == "error" && item.get("retry").is_some_and(|r| !r.is_null())
    });
    if let Some(title) = dynamic_title_of(entry) {
        return title;
    }
    let compact = entry
        .detail
        .as_deref()
        .map(str::trim)
        .filter(|d| !d.is_empty());
    let detail_is_search_output = is_search && compact.is_some_and(|d| d.contains(['\r', '\n']));
    if let Some(detail) = compact {
        if !provider_retry && action != ToolGroupAction::Read && !detail_is_search_output {
            return detail.to_owned();
        }
    }
    if let Some(files) = entry.changed_files.as_ref().filter(|f| !f.is_empty()) {
        let path = format_workspace_relative_path(&files[0], workspace_root);
        return if files.len() == 1 {
            path
        } else {
            format!("{path} +{} more", files.len() - 1)
        };
    }
    if action == ToolGroupAction::Read && entry.viewed_image_path.is_none() {
        return "Read file".to_owned();
    }
    let heading = normalize_compact_tool_label(
        entry
            .tool_title
            .as_deref()
            .filter(|t| !t.is_empty())
            .unwrap_or(&entry.label),
    );
    let mut chars = heading.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// `liveWorkEntryLabel`: "Running cargo", "Ran git", a thought, or the display label.
pub fn live_work_entry_label(
    entry: &WorkLogEntry,
    workspace_root: Option<&str>,
    active: bool,
) -> String {
    let status = live_activity_tool_status(entry.tool_lifecycle_status, active);
    if entry.item_type_is("reasoning") {
        let thought = entry
            .detail
            .as_deref()
            .map(collapse_whitespace)
            .unwrap_or_default();
        if !thought.is_empty() {
            return thought;
        }
        return if status == ToolLifecycleStatus::InProgress {
            "Thinking".to_owned()
        } else {
            "Thought".to_owned()
        };
    }
    if let Some(command) = entry
        .command
        .as_deref()
        .map(str::trim)
        .filter(|c| !c.is_empty())
    {
        return match command_program_name(command) {
            None => generic_command_status_label(status).to_owned(),
            Some(program) => match status {
                ToolLifecycleStatus::InProgress => format!("Running {program}"),
                ToolLifecycleStatus::Failed => format!("Failed {program}"),
                ToolLifecycleStatus::Declined => format!("Declined {program}"),
                ToolLifecycleStatus::Stopped => format!("Stopped {program}"),
                _ => format!("Ran {program}"),
            },
        };
    }
    commandless_command_label(entry, status)
        .map(str::to_owned)
        .unwrap_or_else(|| work_entry_display_label(entry, workspace_root))
}

/// `singleToolCallLabel`: None leaves the label to `work_entry_display_label`.
pub fn single_tool_call_label(entry: &WorkLogEntry) -> Option<String> {
    if entry.item_type_is("reasoning") {
        let thought = entry
            .detail
            .as_deref()
            .map(collapse_whitespace)
            .unwrap_or_default();
        return Some(if thought.is_empty() {
            "Thought".to_owned()
        } else {
            thought
        });
    }
    if let Some(title) = dynamic_title_of(entry) {
        return Some(title);
    }
    if entry.item_type_is("web_search") {
        return Some(
            entry
                .tool_title
                .clone()
                .unwrap_or_else(|| "Web search".to_owned()),
        );
    }
    None
}

/// `workEntryIsVisibleInGroup`.
pub fn work_entry_is_visible_in_group(
    entry: &WorkLogEntry,
    expanded_tool_group_entry: bool,
) -> bool {
    if entry.item_type_is("reasoning") {
        return entry
            .detail
            .as_deref()
            .is_some_and(|d| !d.trim().is_empty())
            || entry.projected_item().is_some_and(|item| {
                kind(item) == "reasoning"
                    && item.get("textOmitted").and_then(Value::as_bool) == Some(true)
            });
    }
    (expanded_tool_group_entry
        && (entry.tool_lifecycle_status == Some(ToolLifecycleStatus::InProgress)
            || entry.source_activity_kind == Some("task.progress")))
        || entry.tool_lifecycle_status == Some(ToolLifecycleStatus::Stopped)
        || !work_entry_indicates_tool_neutral_status(entry)
}

pub(crate) fn work_entry_is_active_turn_activity(entry: &WorkLogEntry) -> bool {
    entry.tool_lifecycle_status == Some(ToolLifecycleStatus::InProgress)
        || (entry.tool_lifecycle_status.is_none()
            && (entry.source_activity_kind == Some("task.progress")
                || work_log_entry_is_tool_like(entry)))
}
