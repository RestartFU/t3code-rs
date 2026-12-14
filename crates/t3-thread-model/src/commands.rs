use serde_json::{json, Map, Value};

/// The RPC every command below goes through; its input is the command object.
pub const DISPATCH_COMMAND_METHOD: &str = "orchestration.dispatchCommand";

pub const MANUAL_CONTINUATION_FALLBACK_TEXT: &str = "Continue where you left off.";

/// How a message joins the thread (`StartThreadTurnInput.dispatchMode`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum DispatchMode {
    /// Starts now, or steers the active run, as the server decides.
    #[default]
    Auto,
    Steer,
    Restart,
    /// Waits behind the active run.
    Queue,
    /// Starts a run now; with a run id, continues that stopped run by hand.
    Start {
        manual_continuation_of_run_id: Option<String>,
    },
}

/// A user message for a thread that already exists (`startThreadTurn` without bootstrap).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SendMessage {
    pub command_id: String,
    pub thread_id: String,
    pub message_id: String,
    pub text: String,
    /// Uploaded attachment references.
    pub attachments: Vec<Value>,
    pub context: Option<Value>,
    pub idle_compaction: Option<String>,
    pub title_seed: Option<String>,
    pub model_selection: Option<Value>,
    pub source_proposed_plan: Option<Value>,
    pub fresh_context: bool,
    /// Defaults to "web", as the web client sends.
    pub creation_source: Option<String>,
    pub dispatch_mode: DispatchMode,
}

/// The `message.dispatch` command that sends a message and starts (or queues) a turn.
pub fn message_dispatch_command(input: &SendMessage) -> Value {
    let mut command = Map::new();
    let mut put = |key: &str, value: Value| {
        command.insert(key.to_owned(), value);
    };
    put("type", json!("message.dispatch"));
    put("commandId", json!(input.command_id));
    put("createdBy", json!("user"));
    put(
        "creationSource",
        json!(input.creation_source.as_deref().unwrap_or("web")),
    );
    put("threadId", json!(input.thread_id));
    put("messageId", json!(input.message_id));
    let mut text = input.text.clone();
    if let DispatchMode::Start {
        manual_continuation_of_run_id: Some(run),
    } = &input.dispatch_mode
    {
        put("manualContinuationOfRunId", json!(run));
        if input.text.trim().is_empty() && input.attachments.is_empty() {
            text = MANUAL_CONTINUATION_FALLBACK_TEXT.to_owned();
        }
    }
    put("text", json!(text));
    if let Some(context) = &input.context {
        put("context", context.clone());
    }
    if let Some(reason) = &input.idle_compaction {
        put("idleCompaction", json!(reason));
    }
    put("attachments", Value::Array(input.attachments.clone()));
    if let Some(title) = &input.title_seed {
        put("titleSeed", json!(title));
    }
    if let Some(selection) = &input.model_selection {
        put("modelSelection", selection.clone());
    }
    if let Some(plan) = &input.source_proposed_plan {
        put("sourcePlanRef", plan.clone());
    }
    if input.fresh_context {
        put("freshContext", json!(true));
    }
    let delivery = match input.dispatch_mode {
        DispatchMode::Auto => Some("auto"),
        DispatchMode::Steer => Some("steer"),
        DispatchMode::Restart => Some("restart"),
        DispatchMode::Queue | DispatchMode::Start { .. } => None,
    };
    if let Some(delivery) = delivery {
        put("deliveryIntent", json!(delivery));
    }
    put(
        "dispatchMode",
        if input.dispatch_mode == DispatchMode::Queue {
            json!({ "type": "queue_after_active" })
        } else {
            json!({ "type": "start_immediately" })
        },
    );
    Value::Object(command)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApprovalDecision {
    Accept,
    AcceptForSession,
    AcceptAlways,
    Decline,
    Cancel,
}

impl ApprovalDecision {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Accept => "accept",
            Self::AcceptForSession => "acceptForSession",
            Self::AcceptAlways => "acceptAlways",
            Self::Decline => "decline",
            Self::Cancel => "cancel",
        }
    }
}

/// `respondToThreadApproval`.
pub fn approval_response_command(
    command_id: &str,
    thread_id: &str,
    request_id: &str,
    decision: ApprovalDecision,
    feedback: Option<&str>,
) -> Value {
    let mut command = json!({
        "type": "runtime-request.respond",
        "commandId": command_id,
        "threadId": thread_id,
        "requestId": request_id,
        "decision": decision.as_str(),
    });
    if let Some(feedback) = feedback {
        crate::json::set(&mut command, "feedback", json!(feedback));
    }
    command
}

/// `respondToThreadUserInput`: `answers` maps question ids to the chosen labels or text.
pub fn user_input_response_command(
    command_id: &str,
    thread_id: &str,
    request_id: &str,
    answers: Value,
    attachments_by_question_id: Option<Value>,
) -> Value {
    let mut command = json!({
        "type": "runtime-request.respond",
        "commandId": command_id,
        "threadId": thread_id,
        "requestId": request_id,
        "answers": answers,
    });
    if let Some(attachments) = attachments_by_question_id {
        crate::json::set(&mut command, "attachmentsByQuestionId", attachments);
    }
    command
}

/// `dismissThreadUserInput`.
pub fn dismiss_user_input_command(command_id: &str, thread_id: &str, request_id: &str) -> Value {
    json!({
        "type": "thread.user-input.dismiss",
        "commandId": command_id,
        "threadId": thread_id,
        "requestId": request_id,
    })
}

/// Stop: `run.interrupt` for a known run, which also holds the queue behind it.
pub fn interrupt_run_command(command_id: &str, thread_id: &str, run_id: &str) -> Value {
    json!({
        "type": "run.interrupt",
        "commandId": command_id,
        "threadId": thread_id,
        "runId": run_id,
        "holdQueue": true,
    })
}

/// Stop without a run, for servers whose capabilities include `threadStop`.
pub fn stop_thread_command(command_id: &str, thread_id: &str) -> Value {
    json!({
        "type": "thread.stop",
        "commandId": command_id,
        "threadId": thread_id,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MultipleModelSendBlock {
    ServerOutdated,
    NeedsNewGitThread,
}

/// `multipleModelSendBlock`.
pub fn multiple_model_send_block(
    selection_count: usize,
    server_supports_worktree_bootstrap: bool,
    is_local_draft_thread: bool,
    is_git_repo: bool,
    branch: Option<&str>,
) -> Option<MultipleModelSendBlock> {
    if !server_supports_worktree_bootstrap {
        return Some(MultipleModelSendBlock::ServerOutdated);
    }
    if !is_local_draft_thread
        || !is_git_repo
        || branch.is_none_or(str::is_empty)
        || selection_count == 0
    {
        return Some(MultipleModelSendBlock::NeedsNewGitThread);
    }
    None
}

/// `approvalRedirectNotice`: why a message sent over pending approvals did not go out.
pub fn approval_redirect_notice(
    draft_changed: bool,
    declined: bool,
    approval_responding: bool,
    approval_arrived: bool,
) -> Option<&'static str> {
    if draft_changed {
        return Some(if declined {
            "Approval declined. Your message changed, so it wasn't sent."
        } else {
            "Your message changed, so it wasn't sent."
        });
    }
    if approval_responding {
        return Some("An approval is already being answered, so your message wasn't sent.");
    }
    if declined && approval_arrived {
        return Some("Another approval arrived, so your message wasn't sent.");
    }
    None
}
