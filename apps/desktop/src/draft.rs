use serde_json::Value;
use t3_thread_model::launch::{launch_thread_input, LaunchThread};

pub use t3_thread_model::launch::{LAUNCH_THREAD_METHOD, NEW_THREAD_TITLE};

#[derive(Clone, Debug, PartialEq)]
pub struct Draft {
    pub thread_id: String,
    pub project_id: String,
    pub model_selection: Option<Value>,
    pub runtime_mode: String,
}

pub fn launch_thread(draft: &Draft, text: &str) -> Value {
    launch_thread_input(&LaunchThread {
        command_id: uuid::Uuid::new_v4().to_string(),
        thread_id: draft.thread_id.clone(),
        project_id: draft.project_id.clone(),
        message_id: uuid::Uuid::new_v4().to_string(),
        text: text.to_owned(),
        model_selection: draft.model_selection.clone(),
        runtime_mode: draft.runtime_mode.clone(),
    })
}
