use serde_json::Value;
use t3_shell_model::iso;
use t3_shell_model::project_identity::derive_project_identity;
use t3_shell_model::sections::SectionKind;
use t3_shell_model::store::ShellStore;
use t3_shell_model::thread_sort::Row;
use t3_shell_model::thread_status::{
    resolve_thread_row_state, ThreadRowInput, ThreadStatusIcon, ThreadStatusTone,
};
use t3_shell_model::time_label::sidebar_time_label;
use t3_thread_model::entries::Role;
use t3_thread_model::presentation::{live_work_entry_label, work_entry_display_label};
use t3_thread_model::{RowContent, TimelineRow};

use crate::markdown::{blocks, MarkdownBlock};

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Connection {
    Connecting,
    Connected,
    Reconnecting,
    Failed,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct EnvironmentView {
    pub id: String,
    pub label: String,
    pub machine: Option<String>,
    pub address: String,
    pub connection: Connection,
    pub error: Option<String>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ProjectView {
    pub environment_id: String,
    pub environment_label: String,
    pub id: String,
    pub title: String,
    pub monogram: String,
    pub color: String,
    pub path: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum ShelfKind {
    Pinned,
    Active,
    Working,
    Snoozed,
    Settled,
}

impl From<SectionKind> for ShelfKind {
    fn from(kind: SectionKind) -> Self {
        match kind {
            SectionKind::Pinned => Self::Pinned,
            SectionKind::Active => Self::Active,
            SectionKind::Working => Self::Working,
            SectionKind::Snoozed => Self::Snoozed,
            SectionKind::Settled => Self::Settled,
        }
    }
}

impl From<ShelfKind> for SectionKind {
    fn from(kind: ShelfKind) -> Self {
        match kind {
            ShelfKind::Pinned => Self::Pinned,
            ShelfKind::Active => Self::Active,
            ShelfKind::Working => Self::Working,
            ShelfKind::Snoozed => Self::Snoozed,
            ShelfKind::Settled => Self::Settled,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum StatusTone {
    Info,
    Muted,
    Warning,
    Indigo,
    Guest,
    Error,
    Success,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum StatusIcon {
    Working,
    Waiting,
    Approval,
    Input,
    Request,
    Failed,
    Woke,
    Done,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct StatusView {
    pub label: String,
    pub tone: StatusTone,
    pub icon: StatusIcon,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ThreadRowView {
    pub key: String,
    pub environment_id: String,
    pub thread_id: String,
    pub title: String,
    pub project: String,
    pub monogram: String,
    pub color: String,
    pub environment: String,
    pub machine: Option<String>,
    pub provider: String,
    pub time: String,
    pub status: Option<StatusView>,
    pub pull_request: Option<u64>,
    pub pull_request_state: Option<String>,
    pub pinned: bool,
    pub settled: bool,
    pub recedes: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct SectionView {
    pub kind: ShelfKind,
    pub rows: Vec<ThreadRowView>,
    pub total: u32,
    pub expanded: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct HomeView {
    pub environments: Vec<EnvironmentView>,
    pub projects: Vec<ProjectView>,
    pub sections: Vec<SectionView>,
    pub loaded: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum DisclosureKind {
    Run,
    Attempt,
    Group,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Disclosure {
    pub kind: DisclosureKind,
    pub id: String,
    pub expanded: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Enum)]
pub enum EntryContent {
    User {
        blocks: Vec<MarkdownBlock>,
        at_ms: Option<i64>,
    },
    Assistant {
        blocks: Vec<MarkdownBlock>,
    },
    AssistantMeta {
        text: String,
        at_ms: Option<i64>,
    },
    Work {
        label: String,
        detail: Option<String>,
        disclosure: Option<Disclosure>,
    },
    Fold {
        label: String,
        disclosure: Disclosure,
    },
    Working {
        label: String,
    },
    Notice {
        label: String,
    },
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct Entry {
    pub key: String,
    pub content: EntryContent,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ApprovalView {
    pub request_id: String,
    pub kind: String,
    pub detail: Option<String>,
    pub reason: Option<String>,
    pub can_respond: bool,
    pub options: Vec<ApprovalOption>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Enum)]
pub enum Decision {
    Accept,
    AcceptForSession,
    AcceptAlways,
    Decline,
    Cancel,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ApprovalOption {
    pub decision: Decision,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuestionOption {
    pub label: String,
    pub description: Option<String>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuestionView {
    pub id: String,
    pub header: Option<String>,
    pub question: String,
    pub options: Vec<QuestionOption>,
    pub multi_select: bool,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct QuestionsView {
    pub request_id: String,
    pub questions: Vec<QuestionView>,
}

#[derive(Clone, Debug, PartialEq, uniffi::Record)]
pub struct ThreadScreen {
    pub environment_id: String,
    pub thread_id: String,
    pub title: String,
    pub project: String,
    pub model: String,
    pub draft: bool,
    pub loading: bool,
    pub working: bool,
    pub settled: bool,
    pub pinned: bool,
    pub connection: Connection,
    pub entries: Vec<Entry>,
    pub approvals: Vec<ApprovalView>,
    pub questions: Vec<QuestionsView>,
    pub unsent: Option<String>,
}

fn pull_request(thread: &Row) -> Option<(u64, Option<String>)> {
    thread
        .pull_requests
        .iter()
        .chain(thread.linked_pull_request.iter())
        .chain(thread.branch_pull_request.iter())
        .find_map(|pull_request| {
            let number = pull_request.get("number")?.as_u64()?;
            let state = pull_request
                .get("state")
                .and_then(Value::as_str)
                .map(str::to_owned);
            Some((number, state))
        })
}

fn status(icon: ThreadStatusIcon, tone: ThreadStatusTone, label: &str) -> StatusView {
    StatusView {
        label: label.to_owned(),
        icon: match icon {
            ThreadStatusIcon::Working => StatusIcon::Working,
            ThreadStatusIcon::Waiting => StatusIcon::Waiting,
            ThreadStatusIcon::Approval => StatusIcon::Approval,
            ThreadStatusIcon::Input => StatusIcon::Input,
            ThreadStatusIcon::Request => StatusIcon::Request,
            ThreadStatusIcon::Failed => StatusIcon::Failed,
            ThreadStatusIcon::Woke => StatusIcon::Woke,
            ThreadStatusIcon::Done => StatusIcon::Done,
        },
        tone: match tone {
            ThreadStatusTone::Info => StatusTone::Info,
            ThreadStatusTone::Muted => StatusTone::Muted,
            ThreadStatusTone::Warning => StatusTone::Warning,
            ThreadStatusTone::Indigo => StatusTone::Indigo,
            ThreadStatusTone::Guest => StatusTone::Guest,
            ThreadStatusTone::Error => StatusTone::Error,
            ThreadStatusTone::Success => StatusTone::Success,
        },
    }
}

pub fn provider_driver(config: Option<&Value>, instance_id: &str) -> String {
    provider(config, instance_id)
        .and_then(|provider| provider["driver"].as_str())
        .unwrap_or(instance_id)
        .to_owned()
}

pub fn model_name(config: Option<&Value>, instance_id: &str, model: &str) -> String {
    provider(config, instance_id)
        .and_then(|provider| provider["models"].as_array())
        .and_then(|models| models.iter().find(|entry| entry["slug"] == model))
        .and_then(|entry| entry["name"].as_str())
        .unwrap_or(model)
        .to_owned()
}

fn provider<'a>(config: Option<&'a Value>, instance_id: &str) -> Option<&'a Value> {
    config?["providers"]
        .as_array()?
        .iter()
        .find(|provider| provider["instanceId"] == instance_id)
}

pub fn project_title(store: &ShellStore, project_id: &str) -> String {
    store
        .projects()
        .iter()
        .find(|project| project.id == project_id)
        .map(|project| project.title.clone())
        .unwrap_or_default()
}

pub fn thread_row(
    thread: &Row,
    store: &ShellStore,
    config: Option<&Value>,
    environment: &str,
    machine: Option<&str>,
    settled: bool,
    now_ms: i64,
) -> ThreadRowView {
    let state = resolve_thread_row_state(
        thread,
        ThreadRowInput {
            unsettle_action: settled,
            ..Default::default()
        },
    );
    let project = project_title(store, &thread.project_id);
    let identity = derive_project_identity(&project);
    let pull_request = pull_request(thread);
    ThreadRowView {
        key: thread.scoped_key(),
        environment_id: thread.environment_id.clone(),
        thread_id: thread.id.clone(),
        title: thread.title.clone(),
        project,
        monogram: identity.monogram,
        color: identity.color.to_owned(),
        environment: environment.to_owned(),
        machine: machine.map(str::to_owned),
        provider: provider_driver(config, &thread.model_selection.instance_id),
        time: sidebar_time_label(state.timestamp, now_ms),
        status: state
            .presentation
            .map(|presentation| status(presentation.icon, presentation.tone, presentation.label)),
        pull_request: pull_request.as_ref().map(|(number, _)| *number),
        pull_request_state: pull_request.and_then(|(_, state)| state),
        pinned: thread.pinned_at.is_some(),
        settled,
        recedes: state.should_recede,
    }
}

fn disclosure(kind: DisclosureKind, id: &str, expanded: bool) -> Disclosure {
    Disclosure {
        kind,
        id: id.to_owned(),
        expanded,
    }
}

pub fn entries(rows: &[TimelineRow], workspace_root: Option<&str>) -> Vec<Entry> {
    let mut entries = Vec::new();
    for row in rows {
        let mut push = |suffix: &str, content: EntryContent| {
            entries.push(Entry {
                key: format!("{}{suffix}", row.id),
                content,
            })
        };
        match &row.content {
            RowContent::Message(message) => {
                let message = &message.message;
                match message.role {
                    Role::User => push(
                        "",
                        EntryContent::User {
                            blocks: blocks(&message.text),
                            at_ms: iso::parse(&message.created_at),
                        },
                    ),
                    Role::Assistant if !message.text.is_empty() => push(
                        "",
                        EntryContent::Assistant {
                            blocks: blocks(&message.text),
                        },
                    ),
                    Role::Assistant => {}
                }
            }
            RowContent::AssistantMeta {
                message,
                show_assistant_copy_button: true,
                ..
            } => push(
                "",
                EntryContent::AssistantMeta {
                    text: message.text.clone(),
                    at_ms: iso::parse(&message.updated_at),
                },
            ),
            RowContent::AssistantMeta { .. } => {}
            RowContent::ProposedPlan(plan) => push(
                "",
                EntryContent::Assistant {
                    blocks: blocks(&plan.plan_markdown),
                },
            ),
            RowContent::TurnFold {
                label,
                run_id,
                expanded,
                ..
            } => push(
                "",
                EntryContent::Fold {
                    label: label.clone(),
                    disclosure: disclosure(DisclosureKind::Run, run_id, *expanded),
                },
            ),
            RowContent::AttemptFold {
                label,
                attempt_id,
                expanded,
                ..
            } => push(
                "",
                EntryContent::Fold {
                    label: label.clone(),
                    disclosure: disclosure(DisclosureKind::Attempt, attempt_id, *expanded),
                },
            ),
            RowContent::Working { label, .. } => push(
                "",
                EntryContent::Working {
                    label: label.clone(),
                },
            ),
            RowContent::Thinking { label, .. } => push(
                "",
                EntryContent::Working {
                    label: label.clone().unwrap_or_else(|| "Thinking".into()),
                },
            ),
            RowContent::WorkToggle {
                summary,
                group_id,
                expanded,
                ..
            } => push(
                "",
                EntryContent::Work {
                    label: summary.clone(),
                    detail: None,
                    disclosure: Some(disclosure(DisclosureKind::Group, group_id, *expanded)),
                },
            ),
            RowContent::WorkLive { entry, active, .. } => push(
                "",
                EntryContent::Work {
                    label: live_work_entry_label(entry, workspace_root, *active),
                    detail: entry.command.clone(),
                    disclosure: None,
                },
            ),
            RowContent::Work {
                entries: work,
                display_label,
                ..
            } => {
                for (index, entry) in work.iter().enumerate() {
                    push(
                        &format!(":{index}"),
                        EntryContent::Work {
                            label: display_label
                                .clone()
                                .filter(|_| work.len() == 1)
                                .unwrap_or_else(|| work_entry_display_label(entry, workspace_root)),
                            detail: entry.command.clone().or_else(|| entry.detail.clone()),
                            disclosure: None,
                        },
                    );
                }
            }
            RowContent::ContextCompaction(compaction) => push(
                "",
                EntryContent::Notice {
                    label: compaction
                        .title
                        .clone()
                        .unwrap_or_else(|| compaction.label.clone()),
                },
            ),
            RowContent::Event { .. } => {}
        }
    }
    entries
}

fn decision(value: &str) -> Option<Decision> {
    Some(match value {
        "accept" => Decision::Accept,
        "acceptForSession" => Decision::AcceptForSession,
        "acceptAlways" => Decision::AcceptAlways,
        "decline" => Decision::Decline,
        "cancel" => Decision::Cancel,
        _ => return None,
    })
}

fn decision_label(decision: Decision) -> &'static str {
    match decision {
        Decision::Accept => "Allow once",
        Decision::AcceptForSession => "Allow session",
        Decision::AcceptAlways => "Always allow",
        Decision::Decline => "Decline",
        Decision::Cancel => "Cancel turn",
    }
}

pub fn approval(approval: &t3_thread_model::context::PendingApproval) -> ApprovalView {
    let offered: Vec<ApprovalOption> = approval
        .options
        .as_ref()
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|option| {
            let decision = decision(option["decision"].as_str().or_else(|| option.as_str())?)?;
            Some(ApprovalOption {
                decision,
                label: option["label"]
                    .as_str()
                    .unwrap_or_else(|| decision_label(decision))
                    .to_owned(),
            })
        })
        .collect();
    let options = if offered.is_empty() {
        [
            Decision::Accept,
            Decision::AcceptForSession,
            Decision::Decline,
        ]
        .into_iter()
        .map(|decision| ApprovalOption {
            decision,
            label: decision_label(decision).to_owned(),
        })
        .collect()
    } else {
        offered
    };
    ApprovalView {
        request_id: approval.request_id.clone(),
        kind: approval.request_kind.clone(),
        detail: approval.detail.clone(),
        reason: approval.reason.clone(),
        can_respond: approval.response_capability == "live",
        options,
    }
}

pub fn questions(input: &t3_thread_model::context::PendingUserInput) -> QuestionsView {
    QuestionsView {
        request_id: input.request_id.clone(),
        questions: input
            .questions
            .iter()
            .filter_map(|question| {
                Some(QuestionView {
                    id: question["id"].as_str()?.to_owned(),
                    header: question["header"].as_str().map(str::to_owned),
                    question: question["question"].as_str()?.to_owned(),
                    options: question["options"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|option| {
                            Some(QuestionOption {
                                label: option["label"].as_str()?.to_owned(),
                                description: option["description"]
                                    .as_str()
                                    .filter(|text| !text.is_empty())
                                    .map(str::to_owned),
                            })
                        })
                        .collect(),
                    multi_select: question["multiSelect"].as_bool().unwrap_or(false),
                })
            })
            .collect(),
    }
}
