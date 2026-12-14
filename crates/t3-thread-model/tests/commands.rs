use serde_json::json;
use t3_thread_model::commands::{
    approval_redirect_notice, dismiss_user_input_command, interrupt_run_command,
    multiple_model_send_block, stop_thread_command, MultipleModelSendBlock,
    MANUAL_CONTINUATION_FALLBACK_TEXT,
};
use t3_thread_model::{
    approval_response_command, message_dispatch_command, user_input_response_command,
    ApprovalDecision, DispatchMode, SendMessage, DISPATCH_COMMAND_METHOD, SUBSCRIBE_THREAD_METHOD,
};

struct Ready {
    selection_count: usize,
    server_supports_worktree_bootstrap: bool,
    is_local_draft_thread: bool,
    is_git_repo: bool,
    branch: Option<&'static str>,
}

const READY: Ready = Ready {
    selection_count: 2,
    server_supports_worktree_bootstrap: true,
    is_local_draft_thread: true,
    is_git_repo: true,
    branch: Some("main"),
};

fn block(input: Ready) -> Option<MultipleModelSendBlock> {
    multiple_model_send_block(
        input.selection_count,
        input.server_supports_worktree_bootstrap,
        input.is_local_draft_thread,
        input.is_git_repo,
        input.branch,
    )
}

#[test]
fn lets_a_new_git_draft_with_a_branch_and_models_start() {
    assert_eq!(block(READY), None);
}

#[test]
fn asks_for_a_server_update_before_checking_the_draft() {
    assert_eq!(
        block(Ready {
            server_supports_worktree_bootstrap: false,
            is_git_repo: false,
            ..READY
        }),
        Some(MultipleModelSendBlock::ServerOutdated)
    );
}

#[test]
fn needs_a_new_git_thread_with_a_branch_and_models() {
    for input in [
        Ready {
            is_local_draft_thread: false,
            ..READY
        },
        Ready {
            is_git_repo: false,
            ..READY
        },
        Ready {
            branch: None,
            ..READY
        },
        Ready {
            selection_count: 0,
            ..READY
        },
    ] {
        assert_eq!(
            block(input),
            Some(MultipleModelSendBlock::NeedsNewGitThread)
        );
    }
}

fn message() -> SendMessage {
    SendMessage {
        command_id: "command-1".into(),
        thread_id: "thread-1".into(),
        message_id: "message-1".into(),
        text: "Ship it".into(),
        ..SendMessage::default()
    }
}

#[test]
fn builds_the_message_dispatch_command_the_web_client_sends() {
    assert_eq!(DISPATCH_COMMAND_METHOD, "orchestration.dispatchCommand");
    assert_eq!(SUBSCRIBE_THREAD_METHOD, "orchestration.subscribeThread");
    assert_eq!(
        message_dispatch_command(&message()),
        json!({
            "type": "message.dispatch",
            "commandId": "command-1",
            "createdBy": "user",
            "creationSource": "web",
            "threadId": "thread-1",
            "messageId": "message-1",
            "text": "Ship it",
            "attachments": [],
            "deliveryIntent": "auto",
            "dispatchMode": { "type": "start_immediately" }
        })
    );
}

#[test]
fn carries_optional_fields_only_when_set() {
    let selection = json!({ "instanceId": "codex", "model": "gpt-5.4" });
    let plan = json!({ "threadId": "thread-1", "planId": "plan-1" });
    let command = message_dispatch_command(&SendMessage {
        attachments: vec![json!({ "type": "image", "id": "upload-1" })],
        context: Some(json!({ "files": [] })),
        idle_compaction: Some("cache-expiry".into()),
        title_seed: Some("Ship it".into()),
        model_selection: Some(selection.clone()),
        source_proposed_plan: Some(plan.clone()),
        fresh_context: true,
        creation_source: Some("desktop".into()),
        dispatch_mode: DispatchMode::Steer,
        ..message()
    });
    assert_eq!(command["creationSource"], "desktop");
    assert_eq!(
        command["attachments"],
        json!([{ "type": "image", "id": "upload-1" }])
    );
    assert_eq!(command["context"], json!({ "files": [] }));
    assert_eq!(command["idleCompaction"], "cache-expiry");
    assert_eq!(command["titleSeed"], "Ship it");
    assert_eq!(command["modelSelection"], selection);
    assert_eq!(command["sourcePlanRef"], plan);
    assert_eq!(command["freshContext"], true);
    assert_eq!(command["deliveryIntent"], "steer");
}

#[test]
fn maps_each_dispatch_mode() {
    let of = |mode: DispatchMode| {
        let command = message_dispatch_command(&SendMessage {
            dispatch_mode: mode,
            ..message()
        });
        (
            command.get("deliveryIntent").cloned(),
            command["dispatchMode"]["type"].clone(),
        )
    };
    assert_eq!(
        of(DispatchMode::Restart),
        (Some(json!("restart")), json!("start_immediately"))
    );
    assert_eq!(of(DispatchMode::Queue), (None, json!("queue_after_active")));
    assert_eq!(
        of(DispatchMode::Start {
            manual_continuation_of_run_id: None
        }),
        (None, json!("start_immediately"))
    );
}

#[test]
fn an_empty_manual_continuation_sends_the_fallback_text() {
    let command = message_dispatch_command(&SendMessage {
        text: "  ".into(),
        dispatch_mode: DispatchMode::Start {
            manual_continuation_of_run_id: Some("run-stopped".into()),
        },
        ..message()
    });
    assert_eq!(command["manualContinuationOfRunId"], "run-stopped");
    assert_eq!(command["text"], MANUAL_CONTINUATION_FALLBACK_TEXT);
    let with_text = message_dispatch_command(&SendMessage {
        dispatch_mode: DispatchMode::Start {
            manual_continuation_of_run_id: Some("run-stopped".into()),
        },
        ..message()
    });
    assert_eq!(with_text["text"], "Ship it");
}

#[test]
fn builds_runtime_request_responses() {
    assert_eq!(
        approval_response_command("c", "t", "r", ApprovalDecision::AcceptForSession, None),
        json!({ "type": "runtime-request.respond", "commandId": "c", "threadId": "t", "requestId": "r", "decision": "acceptForSession" })
    );
    assert_eq!(
        approval_response_command("c", "t", "r", ApprovalDecision::Decline, Some("Use rg"))
            ["feedback"],
        "Use rg"
    );
    assert_eq!(
        user_input_response_command("c", "t", "r", json!({ "scope": "Repo" }), None),
        json!({ "type": "runtime-request.respond", "commandId": "c", "threadId": "t", "requestId": "r", "answers": { "scope": "Repo" } })
    );
    assert_eq!(
        dismiss_user_input_command("c", "t", "r"),
        json!({ "type": "thread.user-input.dismiss", "commandId": "c", "threadId": "t", "requestId": "r" })
    );
}

#[test]
fn stop_interrupts_the_run_and_holds_its_queue() {
    let command = interrupt_run_command("c", "t", "finished-run");
    assert_eq!(command["type"], "run.interrupt");
    assert_eq!(command["holdQueue"], true);
    assert_eq!(stop_thread_command("c", "t")["type"], "thread.stop");
}

#[test]
fn explains_why_a_message_over_pending_approvals_was_not_sent() {
    assert_eq!(
        approval_redirect_notice(true, true, false, false),
        Some("Approval declined. Your message changed, so it wasn't sent.")
    );
    assert_eq!(
        approval_redirect_notice(true, false, false, false),
        Some("Your message changed, so it wasn't sent.")
    );
    assert_eq!(
        approval_redirect_notice(false, false, true, false),
        Some("An approval is already being answered, so your message wasn't sent.")
    );
    assert_eq!(
        approval_redirect_notice(false, true, false, true),
        Some("Another approval arrived, so your message wasn't sent.")
    );
    assert_eq!(approval_redirect_notice(false, true, false, false), None);
}
