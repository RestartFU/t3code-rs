use serde_json::Value;
use t3_shell_model::store::ShellStore;
use t3_thread_model::launch::{launch_thread_input, LaunchThread};

pub use t3_thread_model::launch::{LAUNCH_THREAD_METHOD, NEW_THREAD_TITLE};

#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub thread_id: String,
    pub project_id: String,
    pub model_selection: Option<Value>,
    pub runtime_mode: String,
}

pub const DEFAULT_RUNTIME_MODE: &str = "full-access";

impl Draft {
    /// The project's default model, else that of its most recent thread.
    pub fn new(store: &ShellStore, project_id: &str) -> Self {
        let source = store
            .threads()
            .iter()
            .find(|thread| thread.project_id == project_id);
        let project_default = store
            .projects()
            .iter()
            .find(|project| project.id == project_id)
            .and_then(|project| project.raw.get("defaultModelSelection"))
            .filter(|selection| !selection.is_null());
        let model_selection = project_default
            .or_else(|| {
                source
                    .and_then(|thread| thread.raw.get("modelSelection"))
                    .filter(|selection| !selection.is_null())
            })
            .cloned();
        Self {
            thread_id: uuid::Uuid::new_v4().to_string(),
            project_id: project_id.to_owned(),
            model_selection,
            runtime_mode: source
                .map(|thread| thread.runtime_mode.clone())
                .unwrap_or_else(|| DEFAULT_RUNTIME_MODE.to_owned()),
        }
    }
}

pub fn launch_thread(draft: &Draft, text: &str, creation_source: &str) -> Value {
    launch_thread_input(&LaunchThread {
        command_id: uuid::Uuid::new_v4().to_string(),
        thread_id: draft.thread_id.clone(),
        project_id: draft.project_id.clone(),
        message_id: uuid::Uuid::new_v4().to_string(),
        text: text.to_owned(),
        model_selection: draft.model_selection.clone(),
        runtime_mode: draft.runtime_mode.clone(),
        creation_source: Some(creation_source.to_owned()),
    })
}
