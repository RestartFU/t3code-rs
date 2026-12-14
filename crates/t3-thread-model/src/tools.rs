use serde_json::{Map, Value};

fn as_record(value: Option<&Value>) -> Option<&Map<String, Value>> {
    value.and_then(Value::as_object)
}

fn trimmed_str(value: Option<&Value>) -> Option<&str> {
    value
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolActivityAction {
    Command,
    Read,
    FileChange,
    Search,
    Other,
}

fn tool_name_token(value: Option<&str>) -> Option<String> {
    let trimmed = value.map(str::trim).filter(|s| !s.is_empty())?;
    if trimmed.contains("__") || trimmed.contains('.') || trimmed.contains('/') {
        return None;
    }
    Some(
        trimmed
            .chars()
            .filter(|c| !matches!(c, '_' | '-') && !c.is_whitespace())
            .collect::<String>()
            .to_lowercase(),
    )
}

/// `classifyToolActivity`.
pub fn classify_tool_activity(
    item_type: Option<&str>,
    request_kind: Option<&str>,
    data: Option<&Map<String, Value>>,
) -> ToolActivityAction {
    let request_kind = request_kind
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase);
    let kind = data
        .and_then(|d| trimmed_str(d.get("kind")))
        .map(str::to_lowercase);
    let tool_name = tool_name_token(data.and_then(|d| {
        trimmed_str(d.get("toolName"))
            .or_else(|| trimmed_str(as_record(d.get("item")).and_then(|i| i.get("tool"))))
    }));
    let request_kind = request_kind.as_deref();
    let kind = kind.as_deref();
    let tool_name = tool_name.as_deref();
    match item_type {
        Some("command_execution") => return ToolActivityAction::Command,
        Some("image_view") => return ToolActivityAction::Read,
        Some("file_change") => return ToolActivityAction::FileChange,
        Some("web_search") => return ToolActivityAction::Search,
        _ => {}
    }
    if request_kind == Some("command") || kind == Some("execute") {
        return ToolActivityAction::Command;
    }
    if request_kind == Some("file-change")
        || matches!(kind, Some("edit" | "move" | "delete" | "write"))
    {
        return ToolActivityAction::FileChange;
    }
    if kind == Some("search") || matches!(tool_name, Some("find" | "grep" | "glob" | "rg" | "ls")) {
        return ToolActivityAction::Search;
    }
    if request_kind == Some("file-read") || kind == Some("read") {
        return ToolActivityAction::Read;
    }
    if matches!(tool_name, Some("terminal" | "bash" | "shell")) {
        return ToolActivityAction::Command;
    }
    if matches!(tool_name, Some("read" | "readfile")) {
        return ToolActivityAction::Read;
    }
    ToolActivityAction::Other
}

const PATH_KEYS: &[&str] = &[
    "path",
    "filePath",
    "file_path",
    "relativePath",
    "filename",
    "fileName",
    "newPath",
    "oldPath",
];

fn collect_paths(value: &Value, paths: &mut Vec<String>, depth: usize) {
    if depth > 4 || paths.len() >= 8 {
        return;
    }
    if let Some(entries) = value.as_array() {
        for entry in entries {
            collect_paths(entry, paths, depth + 1);
            if paths.len() >= 8 {
                return;
            }
        }
        return;
    }
    let Some(record) = value.as_object() else {
        return;
    };
    for key in PATH_KEYS {
        let Some(candidate) = record.get(*key).and_then(Value::as_str) else {
            continue;
        };
        if candidate.trim().is_empty() || paths.iter().any(|p| p == candidate) {
            continue;
        }
        paths.push(candidate.to_owned());
        if paths.len() >= 8 {
            return;
        }
    }
    for nested in [
        "locations",
        "item",
        "input",
        "result",
        "rawInput",
        "data",
        "changes",
    ] {
        if let Some(value) = record.get(nested) {
            collect_paths(value, paths, depth + 1);
            if paths.len() >= 8 {
                return;
            }
        }
    }
}

/// `collectToolFilePaths`: up to 8 distinct paths, at most 4 levels deep.
pub fn collect_tool_file_paths(data: &Value) -> Vec<String> {
    let mut paths = Vec::new();
    collect_paths(data, &mut paths, 0);
    paths
}

const SEARCH_QUERY_KEYS: &[&str] = &["pattern", "query", "searchTerm", "regex", "grep", "needle"];
const SEARCH_GLOB_KEYS: &[&str] = &[
    "glob",
    "globPattern",
    "glob_pattern",
    "include",
    "filePattern",
    "file_pattern",
];
const SEARCH_TARGET_KEYS: &[&str] = &[
    "path",
    "target_directory",
    "targetDirectory",
    "directory",
    "cwd",
    "root",
];

fn first_input_string<'a>(
    record: Option<&'a Map<String, Value>>,
    keys: &[&str],
) -> Option<&'a str> {
    let record = record?;
    keys.iter().find_map(|key| trimmed_str(record.get(*key)))
}

fn search_input_record(data: Option<&Map<String, Value>>) -> Option<&Map<String, Value>> {
    let data = data?;
    [
        data.get("rawInput"),
        data.get("input"),
        as_record(data.get("item")).and_then(|item| item.get("input")),
    ]
    .into_iter()
    .map(as_record)
    .find(|record| record.is_some_and(|r| !r.is_empty()))
    .flatten()
    .or(Some(data))
}

fn search_target_name(value: Option<&str>) -> Option<&str> {
    value?
        .split(['/', '\\'])
        .rfind(|part| !part.is_empty() && *part != ".")
}

/// `formatSearchToolLabel`.
pub fn format_search_tool_label(data: Option<&Map<String, Value>>) -> Option<String> {
    let input = search_input_record(data);
    let query = first_input_string(input, SEARCH_QUERY_KEYS);
    let glob = first_input_string(input, SEARCH_GLOB_KEYS);
    let target = search_target_name(first_input_string(input, SEARCH_TARGET_KEYS));
    match (query, glob, target) {
        (Some(query), _, Some(target)) => Some(format!("Searched {query} in {target}")),
        (None, Some(glob), Some(target)) => Some(format!("Searched files {glob} in {target}")),
        (None, Some(glob), None) => Some(format!("Searched files {glob}")),
        (Some(query), _, None) => Some(format!("Searched {query}")),
        (None, None, Some(target)) => Some(format!("Searched in {target}")),
        (None, None, None) => None,
    }
}

/// `formatReadToolLabel`.
pub fn format_read_tool_label(path: &str, extra_count: usize) -> String {
    let trimmed = path.trim();
    let suffix = if extra_count > 0 {
        format!(" +{extra_count} more")
    } else {
        String::new()
    };
    if trimmed.is_empty() {
        format!("Read file{suffix}")
    } else {
        format!("Read {trimmed}{suffix}")
    }
}

fn is_javascript_repl_tool(tool_name: Option<&str>) -> bool {
    matches!(tool_name, Some("js" | "cua_repl.js" | "node_repl.js"))
}

fn mentions_sky(code: &str) -> bool {
    if code.contains("\"@oai/sky\"") || code.contains("'@oai/sky'") {
        return true;
    }
    let bytes = code.as_bytes();
    code.match_indices("sky").any(|(index, _)| {
        let boundary =
            index == 0 || !(bytes[index - 1].is_ascii_alphanumeric() || bytes[index - 1] == b'_');
        boundary && code[index + 3..].trim_start().starts_with('.')
    })
}

fn dynamic_tool_surface_is_computer(tool_name: Option<&str>, input: Option<&Value>) -> bool {
    if tool_name == Some("cua_repl.js") {
        return true;
    }
    let code = input.and_then(|i| i.get("code")).and_then(Value::as_str);
    is_javascript_repl_tool(tool_name) && code.is_some_and(mentions_sky)
}

/// `dynamicToolTitle`.
pub fn dynamic_tool_title(
    tool_name: Option<&str>,
    input: Option<&Value>,
    retained_title: Option<&str>,
) -> Option<String> {
    if is_javascript_repl_tool(tool_name) {
        let title = retained_title.map(str::trim).filter(|s| !s.is_empty());
        let meaningful = title.filter(|t| {
            let lower = t.to_lowercase();
            lower != "js" && Some(lower.as_str()) != tool_name.map(str::to_lowercase).as_deref()
        });
        let shown = trimmed_str(input.and_then(|i| i.get("title"))).or(meaningful);
        if let Some(shown) = shown {
            return Some(shown.to_owned());
        }
        return Some(if dynamic_tool_surface_is_computer(tool_name, input) {
            "Computer use".to_owned()
        } else {
            "Run JavaScript".to_owned()
        });
    }
    if tool_name == Some("Skill") {
        let name = trimmed_str(input.and_then(|i| i.get("skill")))?;
        return Some(format!("Skill: {name}"));
    }
    None
}

fn nonzero_code_after(rest: &str) -> Option<&str> {
    rest.starts_with(|c: char| ('1'..='9').contains(&c))
        .then(|| rest.trim_start_matches(|c: char| c.is_ascii_digit()))
}

fn reports_nonzero_exit(lower: &str) -> bool {
    let with_code = ["exit with exit code", "exited with exit code"]
        .iter()
        .any(|needle| {
            lower.match_indices(needle).any(|(index, _)| {
                let after = &lower[index + needle.len()..];
                let trimmed = after.trim_start();
                trimmed.len() < after.len() && nonzero_code_after(trimmed).is_some()
            })
        });
    with_code
        || lower.match_indices("exit code").any(|(index, needle)| {
            let after = &lower[index + needle.len()..];
            let trimmed = after.trim_start();
            let rest = match trimmed.strip_prefix(':') {
                Some(after_colon) => after_colon.trim_start(),
                None if trimmed.len() < after.len() => trimmed,
                None => return false,
            };
            nonzero_code_after(rest)
                .is_some_and(|tail| !tail.starts_with(|c: char| c.is_alphanumeric() || c == '_'))
        })
}

/// `toolOutputIndicatesFailure`: some providers report completion when the output describes a failure.
pub fn tool_output_indicates_failure(text: &str) -> bool {
    let lower = text.to_lowercase();
    let hint = [
        "enoent",
        "no such",
        "no files found",
        "not found",
        "commandnotfound",
        "not recognized",
        "cannot find path",
        "cannot be found",
        "exit",
    ]
    .iter()
    .any(|needle| lower.contains(needle));
    if !hint {
        return false;
    }
    [
        "file not found",
        "no files found",
        "enoent",
        "no such file",
        "commandnotfoundexception",
        "command not found",
        "is not recognized as the name of a cmdlet",
        "a parameter cannot be found that matches parameter name",
    ]
    .iter()
    .any(|needle| lower.contains(needle))
        || (lower.contains("cannot find path") && lower.contains("because it does not exist"))
        || (lower.contains("is not recognized") && lower.contains("the term '"))
        || reports_nonzero_exit(&lower)
}

/// `formatDuration` (`orchestrationTimingCopy.ts`).
pub fn format_duration(duration_ms: f64) -> String {
    if !duration_ms.is_finite() || duration_ms < 0.0 {
        return "0ms".to_owned();
    }
    if duration_ms < 1_000.0 {
        return format!("{}ms", js_round(duration_ms).max(1.0) as i64);
    }
    if duration_ms < 10_000.0 {
        let tenths = js_round(duration_ms / 100.0) as i64;
        return if tenths % 10 == 0 {
            format!("{}s", tenths / 10)
        } else {
            format!("{}.{}s", tenths / 10, tenths % 10)
        };
    }
    let total = js_round(duration_ms / 1_000.0) as i64;
    if total < 60 {
        return format!("{total}s");
    }
    let hours = total / 3_600;
    let minutes = (total % 3_600) / 60;
    let seconds = total % 60;
    if hours == 0 {
        return format!("{minutes}m {seconds}s");
    }
    if minutes > 0 {
        return format!("{hours}h {minutes}m {seconds}s");
    }
    if seconds > 0 {
        format!("{hours}h {seconds}s")
    } else {
        format!("{hours}h")
    }
}

/// `formatWorkingDurationLabel` (`models.ts`), for "Working for …".
pub fn format_working_duration_label(duration_ms: i64) -> String {
    let total = duration_ms.max(0) / 1_000;
    if total < 60 {
        return format!("{total}s");
    }
    let minutes = total / 60;
    if minutes < 60 {
        return format!("{minutes}m");
    }
    format!("{}h {}m", minutes / 60, minutes % 60)
}

pub(crate) fn js_round(value: f64) -> f64 {
    (value + 0.5).floor()
}

fn trim_token_number(value: f64) -> String {
    let abs = value.abs();
    let digits = if abs >= 100.0 {
        0
    } else if abs >= 10.0 {
        1
    } else {
        2
    };
    let fixed = format!("{value:.digits$}");
    match fixed.split_once('.') {
        Some((whole, fraction)) if fraction.chars().all(|c| c == '0') => whole.to_owned(),
        _ => fixed,
    }
}

/// `formatTokens`, en-US.
pub fn format_tokens(value: f64) -> String {
    if js_round(value).abs() < 1e3 {
        let rounded = js_round(value) as i64;
        let digits = rounded.unsigned_abs().to_string();
        let mut grouped = String::new();
        for (index, c) in digits.chars().enumerate() {
            if index > 0 && (digits.len() - index).is_multiple_of(3) {
                grouped.push(',');
            }
            grouped.push(c);
        }
        return if rounded < 0 {
            format!("-{grouped}")
        } else {
            grouped
        };
    }
    const SUFFIXES: [&str; 4] = ["K", "M", "B", "T"];
    let mut scaled = value / 1e3;
    let mut unit = 0;
    while trim_token_number(scaled)
        .parse::<f64>()
        .unwrap_or(0.0)
        .abs()
        >= 1e3
        && unit < SUFFIXES.len() - 1
    {
        scaled /= 1e3;
        unit += 1;
    }
    format!("{}{}", trim_token_number(scaled), SUFFIXES[unit])
}

const INTERIM_VERBS: &[&str] = &[
    "check",
    "read",
    "look",
    "inspect",
    "run",
    "search",
    "edit",
    "update",
    "fix",
    "test",
    "verify",
    "start",
    "open",
    "create",
    "write",
    "build",
    "investigate",
    "fetch",
    "pull",
    "push",
    "commit",
    "wait",
    "watch",
    "review",
    "compare",
    "trace",
    "find",
    "grep",
    "scan",
    "query",
    "continue",
    "proceed",
    "try",
    "clean",
    "kill",
    "stop",
];
const INTERIM_PARTICIPLES: &[&str] = &[
    "checking",
    "reading",
    "looking",
    "inspecting",
    "running",
    "searching",
    "editing",
    "updating",
    "fixing",
    "testing",
    "verifying",
    "starting",
    "opening",
    "creating",
    "writing",
    "building",
    "investigating",
    "fetching",
    "pulling",
    "pushing",
    "committing",
    "waiting",
    "watching",
    "reviewing",
    "comparing",
    "tracing",
    "finding",
    "grepping",
    "scanning",
    "querying",
    "continuing",
    "proceeding",
    "trying",
    "cleaning",
    "killing",
    "stopping",
];

fn strip_word<'a>(text: &'a str, word: &str) -> Option<&'a str> {
    let rest = text.strip_prefix(word)?;
    (!rest.starts_with(|c: char| c.is_alphanumeric() || c == '_')).then_some(rest)
}

fn strip_one_of<'a>(text: &'a str, options: &[&str]) -> Option<&'a str> {
    options.iter().find_map(|option| text.strip_prefix(option))
}

fn starts_with_word_of<'a>(text: &'a str, words: &[&str]) -> Option<&'a str> {
    words.iter().find_map(|word| strip_word(text, word))
}

fn interim_start(lower: &str) -> bool {
    let text = lower.strip_prefix("now ").unwrap_or(lower);
    if strip_word(text, "let me").is_some() {
        return true;
    }
    if let Some(rest) = strip_one_of(
        text,
        &["i'll ", "i’ll ", "i will ", "i am ", "i'm ", "i’m "],
    ) {
        let rest = strip_one_of(rest, &["now ", "going to "]).unwrap_or(rest);
        if starts_with_word_of(rest, INTERIM_VERBS).is_some() {
            return true;
        }
    }
    if let Some(rest) = strip_one_of(text, &["i'm ", "i’m ", "i am "]) {
        let rest = strip_one_of(rest, &["now ", "still ", "currently "]).unwrap_or(rest);
        if starts_with_word_of(rest, INTERIM_PARTICIPLES).is_some() {
            return true;
        }
    }
    false
}

fn answer_opener(lower: &str) -> bool {
    let text = lower.strip_prefix("now ").unwrap_or(lower);
    let Some(rest) = text.strip_prefix("let me") else {
        return false;
    };
    let trimmed = rest.trim_start();
    if trimmed.len() == rest.len() {
        return false;
    }
    let rest = strip_one_of(trimmed, &["just ", "briefly "]).unwrap_or(trimmed);
    let rest = strip_one_of(rest, &["take a moment to ", "take a second to "]).unwrap_or(rest);
    if let Some(after_be) = rest.strip_prefix("be ") {
        return starts_with_word_of(
            after_be,
            &["clear", "honest", "direct", "upfront", "explicit"],
        )
        .is_some();
    }
    starts_with_word_of(
        rest,
        &[
            "know",
            "summarize",
            "summarise",
            "explain",
            "clarify",
            "recap",
            "answer",
            "restate",
            "reiterate",
        ],
    )
    .is_some()
}

/// `looksLikeInterimNarration`: first-person progress notes such as "Let me check". English only.
pub fn looks_like_interim_narration(text: &str) -> bool {
    let lower = text.trim().to_lowercase();
    interim_start(&lower) && !answer_opener(&lower)
}
