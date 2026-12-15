use serde_json::{json, Value};

pub const LAUNCH_THREAD_METHOD: &str = "orchestration.launchThread";
pub const NEW_THREAD_TITLE: &str = "New thread";
const TITLE_LIMIT: usize = 50;

/// A new thread and its first message (`startThreadTurn` with a `createThread` bootstrap).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LaunchThread {
    pub command_id: String,
    pub thread_id: String,
    pub project_id: String,
    pub message_id: String,
    pub text: String,
    pub model_selection: Option<Value>,
    pub runtime_mode: String,
    /// Defaults to "web", as the web client sends.
    pub creation_source: Option<String>,
}

pub fn title_seed(text: &str) -> String {
    let normalized = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if normalized.is_empty() {
        return NEW_THREAD_TITLE.to_owned();
    }
    let characters: Vec<char> = normalized.chars().collect();
    if characters.len() <= TITLE_LIMIT {
        return normalized;
    }
    let cut: String = characters[..TITLE_LIMIT].iter().collect();
    format!("{}...", cut.trim_end())
}

pub fn launch_thread_input(input: &LaunchThread) -> Value {
    let mut launch = json!({
        "commandId": input.command_id,
        "creationSource": input.creation_source.as_deref().unwrap_or("web"),
        "threadId": input.thread_id,
        "projectId": input.project_id,
        "title": title_seed(&input.text),
        "generateTitle": true,
        "runtimeMode": input.runtime_mode,
        "interactionMode": "default",
        "workspaceStrategy": { "type": "root" },
        "initialMessage": {
            "messageId": input.message_id,
            "text": input.text,
            "attachments": [],
        },
    });
    if let Some(selection) = &input.model_selection {
        launch["modelSelection"] = selection.clone();
    }
    launch
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_seed_collapses_whitespace_and_truncates_like_upstream() {
        assert_eq!(title_seed("  fix   the\nbuild "), "fix the build");
        assert_eq!(title_seed(""), NEW_THREAD_TITLE);
        let long = "a".repeat(60);
        assert_eq!(title_seed(&long), format!("{}...", "a".repeat(50)));
    }

    #[test]
    fn launch_carries_the_thread_and_first_message() {
        let launch = launch_thread_input(&LaunchThread {
            command_id: "c1".into(),
            thread_id: "t1".into(),
            project_id: "p1".into(),
            message_id: "m1".into(),
            text: "hello there".into(),
            model_selection: Some(json!({ "instanceId": "codex", "model": "gpt-5.4" })),
            runtime_mode: "full-access".into(),
            ..Default::default()
        });
        assert_eq!(launch["threadId"], "t1");
        assert_eq!(launch["projectId"], "p1");
        assert_eq!(launch["title"], "hello there");
        assert_eq!(launch["modelSelection"]["model"], "gpt-5.4");
        assert_eq!(launch["workspaceStrategy"]["type"], "root");
        assert_eq!(launch["initialMessage"]["messageId"], "m1");
    }
}
