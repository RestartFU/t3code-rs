use std::collections::{HashMap, HashSet};

use serde_json::Value;

use crate::entries::derive_timeline_entries;
use crate::folds::LatestRun;
use crate::json::{arr, id, iso_of, kind, ms, ordinal, s, status};
use crate::presentation::ToolCallVisibility;
use crate::projection::{ProjectedRow, ThreadProjection};
use crate::rows::{derive_messages_timeline_rows, TimelineRow, TimelineRowsInput};

const ACTIVITY_RUN_STATUSES: &[&str] = &["preparing", "starting", "running", "waiting"];
const INTERRUPTIBLE_RUN_STATUSES: &[&str] = &["preparing", "starting", "running"];

fn latest_matching_run(runs: &[Value], predicate: impl Fn(&Value) -> bool) -> Option<&Value> {
    runs.iter().fold(None, |latest: Option<&Value>, candidate| {
        if predicate(candidate) && latest.is_none_or(|l| ordinal(candidate) > ordinal(l)) {
            Some(candidate)
        } else {
            latest
        }
    })
}

fn outlived_before_start(run: &Value, runs: &[Value]) -> bool {
    if status(run) != "cancelled" || s(run, "startedAt").is_some() {
        return false;
    }
    let Some(cancelled_at) = ms(run, "completedAt") else {
        return false;
    };
    runs.iter().any(|earlier| {
        ordinal(earlier) < ordinal(run)
            && status(earlier) != "queued"
            && ms(earlier, "completedAt").is_none_or(|completed| completed >= cancelled_at)
    })
}

/// `latestUnheldRun`.
pub fn latest_unheld_run(runs: &[Value]) -> Option<&Value> {
    let mut latest: Option<&Value> = None;
    for run in runs {
        if status(run) == "queued" && run.get("queueHeld") == Some(&Value::Bool(true)) {
            continue;
        }
        if outlived_before_start(run, runs) {
            continue;
        }
        if latest.is_none_or(|l| ordinal(run) > ordinal(l)) {
            latest = Some(run);
        }
    }
    latest
}

fn summarize_run(projection: &ThreadProjection, run: &Value) -> LatestRun {
    let turn_ended = ACTIVITY_RUN_STATUSES.contains(&status(run))
        && s(run, "activeAttemptId")
            .and_then(|attempt| {
                projection
                    .provider_turns
                    .iter()
                    .filter(|turn| s(turn, "runAttemptId") == Some(attempt))
                    .max_by_key(|turn| ordinal(turn))
            })
            .is_some_and(|turn| !matches!(status(turn), "pending" | "running"));
    LatestRun {
        run_id: id(run).unwrap_or("").to_owned(),
        status: status(run).to_owned(),
        requested_at: iso_of(run, "requestedAt"),
        started_at: iso_of(run, "startedAt"),
        completed_at: iso_of(run, "completedAt"),
        turn_ended,
    }
}

/// `deriveThreadActivityRun`: the live run, else the latest run the thread presents.
pub fn derive_thread_activity_run(projection: &ThreadProjection) -> Option<LatestRun> {
    let run = latest_matching_run(&projection.runs, |run| {
        ACTIVITY_RUN_STATUSES.contains(&status(run))
    })
    .or_else(|| latest_unheld_run(&projection.runs))?;
    Some(summarize_run(projection, run))
}

/// `ThreadRuntimeSummary`, the parts the timeline reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadRuntime {
    pub status: String,
    pub active_run_id: Option<String>,
    pub activity_started_at: Option<String>,
}

pub fn derive_thread_runtime(projection: &ThreadProjection) -> Option<ThreadRuntime> {
    latest_unheld_run(&projection.runs)?;
    let activity = derive_thread_activity_run(projection);
    let live = latest_matching_run(&projection.runs, |run| {
        ACTIVITY_RUN_STATUSES.contains(&status(run))
    });
    Some(ThreadRuntime {
        status: activity.map_or_else(|| "idle".to_owned(), |run| run.status),
        active_run_id: latest_matching_run(&projection.runs, |run| {
            INTERRUPTIBLE_RUN_STATUSES.contains(&status(run))
        })
        .and_then(id)
        .map(str::to_owned),
        activity_started_at: live.and_then(|run| {
            iso_of(run, "workStartedAt")
                .or_else(|| iso_of(run, "startedAt"))
                .or_else(|| iso_of(run, "requestedAt"))
        }),
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SessionPhase {
    Disconnected,
    Connecting,
    Running,
    Ready,
}

/// `derivePhase`.
pub fn derive_phase(runtime: Option<&ThreadRuntime>) -> SessionPhase {
    match runtime.map(|r| r.status.as_str()) {
        None => SessionPhase::Disconnected,
        Some("preparing" | "starting" | "queued") => SessionPhase::Connecting,
        Some("running" | "waiting") => SessionPhase::Running,
        Some(_) => SessionPhase::Ready,
    }
}

/// A pending approval the composer answers (`ThreadPendingApproval`).
#[derive(Clone, Debug, PartialEq)]
pub struct PendingApproval {
    pub request_id: String,
    pub request_kind: String,
    pub created_at: String,
    pub detail: Option<String>,
    pub reason: Option<String>,
    pub options: Option<Value>,
    /// "live", or "not_resumable" when the provider can no longer take the answer.
    pub response_capability: &'static str,
    pub supports_feedback: bool,
}

/// A pending question the composer answers (`ThreadPendingUserInput`).
#[derive(Clone, Debug, PartialEq)]
pub struct PendingUserInput {
    pub request_id: String,
    pub created_at: String,
    pub questions: Vec<Value>,
    pub response_capability: String,
    pub dismissible: bool,
}

/// `derivePendingThreadRequests`, each list sorted by `createdAt`.
pub fn derive_pending_requests(
    projection: &ThreadProjection,
) -> (Vec<PendingApproval>, Vec<PendingUserInput>) {
    let mut approvals = Vec::new();
    let mut inputs = Vec::new();
    for request in &projection.runtime_requests {
        if status(request) != "pending" {
            continue;
        }
        let request_id = id(request).unwrap_or("");
        let capability = request.get("responseCapability").unwrap_or(&Value::Null);
        let capability_type = s(capability, "type").unwrap_or("");
        let created_at = iso_of(request, "createdAt").unwrap_or_default();
        let find =
            |item_type: &str| {
                projection.turn_items.iter().rev().find(|item| {
                    kind(item) == item_type && s(item, "requestId") == Some(request_id)
                })
            };
        match s(request, "kind") {
            Some("user_input") => {
                let Some(item) = find("user_input_request") else {
                    continue;
                };
                let message_mode =
                    s(item, "responseMode") == Some("message") || capability_type == "message";
                inputs.push(PendingUserInput {
                    request_id: request_id.to_owned(),
                    created_at,
                    questions: arr(item, "questions")
                        .iter()
                        .map(|question| {
                            let mut question = question.clone();
                            if question.get("multiSelect").is_none_or(Value::is_null) {
                                crate::json::set(&mut question, "multiSelect", Value::Bool(false));
                            }
                            question
                        })
                        .collect(),
                    response_capability: capability_type.to_owned(),
                    dismissible: message_mode,
                });
            }
            Some("auth_refresh" | "dynamic_tool_call") => {}
            other => {
                let item = find("approval_request");
                let text = |key: &str| {
                    item.and_then(|item| s(item, key))
                        .filter(|v| !v.is_empty())
                        .map(str::to_owned)
                };
                approvals.push(PendingApproval {
                    request_id: request_id.to_owned(),
                    request_kind: other.unwrap_or("").to_owned(),
                    created_at,
                    detail: text("prompt"),
                    reason: text("reason"),
                    options: item
                        .and_then(|item| item.get("options"))
                        .filter(|v| !v.is_null())
                        .cloned(),
                    response_capability: if capability_type == "live" {
                        "live"
                    } else {
                        "not_resumable"
                    },
                    supports_feedback: capability_type == "live"
                        && capability.get("supportsFeedback") == Some(&Value::Bool(true)),
                });
            }
        }
    }
    approvals.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    inputs.sort_by(|a, b| a.created_at.cmp(&b.created_at));
    (approvals, inputs)
}

/// `createQuestionHistoryProjector`: answered questions show their answers before the item has them.
pub fn project_question_history(rows: &[ProjectedRow], requests: &[Value]) -> Vec<ProjectedRow> {
    let by_id: HashMap<&str, &Value> = requests
        .iter()
        .filter_map(|r| id(r).map(|id| (id, r)))
        .collect();
    rows.iter()
        .map(|row| {
            let item = &row.item;
            if kind(item) != "user_input_request"
                || item.get("questionAnswer").is_some_and(|v| !v.is_null())
            {
                return row.clone();
            }
            let Some(request) = s(item, "requestId").and_then(|r| by_id.get(r)) else {
                return row.clone();
            };
            let Some(answers) = request
                .get("answers")
                .filter(|_| status(request) == "resolved")
            else {
                return row.clone();
            };
            let question_text: serde_json::Map<String, Value> = arr(item, "questions")
                .iter()
                .filter_map(|q| Some((s(q, "id")?.to_owned(), q.get("question")?.clone())))
                .collect();
            let mut next = row.clone();
            crate::json::set(
                &mut next.item,
                "questionAnswer",
                serde_json::json!({
                    "requestId": id(request),
                    "answers": answers,
                    "attachmentsByQuestionId": {},
                    "questionTextById": question_text,
                }),
            );
            next
        })
        .collect()
}

/// What the timeline's disclosure controls hold open, and the tool call setting.
#[derive(Clone, Debug, Default)]
pub struct TimelineUiState {
    pub expanded_run_ids: HashSet<String>,
    pub expanded_attempt_ids: HashSet<String>,
    pub expanded_work_group_ids: HashSet<String>,
    pub tool_call_visibility: ToolCallVisibility,
    pub revealed_message_id: Option<String>,
}

/// The chat view's state of a thread, as `ChatView` derives it for the timeline and composer.
#[derive(Clone, Debug, PartialEq)]
pub struct ThreadView {
    pub rows: Vec<TimelineRow>,
    pub latest_run: Option<LatestRun>,
    pub runtime: Option<ThreadRuntime>,
    pub phase: SessionPhase,
    pub is_working: bool,
    pub active_turn_started_at: Option<String>,
    pub pending_approvals: Vec<PendingApproval>,
    pub pending_user_inputs: Vec<PendingUserInput>,
}

impl ThreadView {
    /// The run Stop interrupts (`run.interrupt`), if any.
    pub fn interruptible_run_id(&self) -> Option<&str> {
        self.runtime
            .as_ref()
            .and_then(|r| r.active_run_id.as_deref())
    }
}

/// Builds the timeline rows of a projection; `now_ms` times the working row.
pub fn derive_thread_view(
    projection: &ThreadProjection,
    ui: &TimelineUiState,
    now_ms: i64,
) -> ThreadView {
    let latest_run = derive_thread_activity_run(projection);
    let runtime = derive_thread_runtime(projection);
    let phase = derive_phase(runtime.as_ref());
    let is_working = matches!(phase, SessionPhase::Connecting | SessionPhase::Running);
    let active_turn_started_at = runtime
        .as_ref()
        .and_then(|r| r.activity_started_at.clone())
        .filter(|at| t3_shell_model::iso::parse(at).is_some());
    let (pending_approvals, pending_user_inputs) = derive_pending_requests(projection);
    let mut displayed = projection.clone();
    displayed.visible_turn_items =
        project_question_history(&projection.visible_turn_items, &projection.runtime_requests);
    let input = TimelineRowsInput {
        timeline_entries: derive_timeline_entries(&displayed),
        pending_approval_request_ids: pending_approvals
            .iter()
            .map(|a| a.request_id.clone())
            .collect(),
        latest_run: latest_run.clone(),
        running_run_id: runtime.as_ref().and_then(|r| r.active_run_id.clone()),
        expanded_run_ids: ui.expanded_run_ids.clone(),
        subagent_request_thread_ids: HashSet::new(),
        expanded_attempt_ids: ui.expanded_attempt_ids.clone(),
        expanded_work_group_ids: ui.expanded_work_group_ids.clone(),
        is_working,
        runless_work_active: false,
        active_turn_started_at: active_turn_started_at.clone(),
        tool_call_visibility: ui.tool_call_visibility,
        revealed_message_id: ui.revealed_message_id.clone(),
        now_ms,
    };
    ThreadView {
        rows: derive_messages_timeline_rows(&input),
        latest_run,
        runtime,
        phase,
        is_working,
        active_turn_started_at,
        pending_approvals,
        pending_user_inputs,
    }
}
