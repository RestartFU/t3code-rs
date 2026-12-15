use gpui::SharedString;
use serde_json::Value;
use t3_shell_model::project_identity::derive_project_identity;
use t3_shell_model::sections::sections;
pub use t3_shell_model::sections::Shelves;
use t3_shell_model::store::ShellStore;
use t3_shell_model::thread_shell::EnvironmentShellInput;
use t3_shell_model::thread_sort::Row;
use t3_shell_model::thread_status::{resolve_thread_row_state, ThreadRowInput};
use t3_shell_model::time_label::sidebar_time_label;

use crate::model::{SectionKind, SidebarModel, SidebarRow, SidebarSection, StatusPill};

pub struct Environment<'a> {
    pub id: &'a str,
    pub label: &'a str,
    pub machine: Option<&'a str>,
    pub store: &'a ShellStore,
}

fn pull_request_number(thread: &Row) -> Option<u64> {
    thread
        .pull_requests
        .iter()
        .chain(thread.linked_pull_request.iter())
        .chain(thread.branch_pull_request.iter())
        .find_map(|pull_request| pull_request.get("number").and_then(Value::as_u64))
}

fn row(
    thread: &Row,
    environment: &Environment,
    active: Option<&str>,
    unsettle_action: bool,
    now_ms: i64,
) -> SidebarRow {
    let key = thread.scoped_key();
    let is_active = active == Some(key.as_str());
    let state = resolve_thread_row_state(
        thread,
        ThreadRowInput {
            is_active,
            unsettle_action,
            ..Default::default()
        },
    );
    let project_name = environment
        .store
        .projects()
        .iter()
        .find(|project| project.id == thread.project_id)
        .map(|project| project.title.clone())
        .unwrap_or_default();
    let identity = derive_project_identity(&project_name);
    SidebarRow {
        key: key.into(),
        thread_id: thread.id.clone().into(),
        title: thread.title.clone().into(),
        project_name: project_name.into(),
        project_monogram: identity.monogram.into(),
        project_color: identity.color,
        environment: (!environment.label.is_empty())
            .then(|| SharedString::from(environment.label.to_owned())),
        machine: environment.machine.map(|machine| machine.to_owned().into()),
        model: thread.model_selection.model.clone().into(),
        provider: thread.model_selection.instance_id.clone().into(),
        runtime_mode: thread.runtime_mode.clone().into(),
        branch: thread.branch.clone().map(SharedString::from),
        time: sidebar_time_label(state.timestamp, now_ms).into(),
        status: state.presentation.map(|presentation| StatusPill {
            icon: presentation.icon,
            tone: presentation.tone,
            label: presentation.label.into(),
        }),
        pinned: thread.pinned_at.is_some(),
        recedes: state.should_recede,
        pull_request: pull_request_number(thread),
        issues: thread.issues.len(),
        subagents: thread.running_subagent_count as u32,
        terminals: 0,
    }
}

pub fn sidebar(
    environment: &Environment,
    shelves: &Shelves,
    active: Option<&str>,
    now_ms: i64,
) -> SidebarModel {
    let sections = sections(
        &[EnvironmentShellInput {
            environment_id: environment.id,
            threads: environment.store.threads(),
            connection_phase: None,
            thread_groups_enabled: false,
        }],
        shelves,
        active,
        now_ms,
        |_| true,
    );
    SidebarModel {
        sections: sections
            .into_iter()
            .map(|section| SidebarSection {
                kind: section.kind,
                rows: section
                    .rows
                    .iter()
                    .map(|thread| {
                        let unsettle = section.kind == SectionKind::Settled;
                        row(thread, environment, active, unsettle, now_ms)
                    })
                    .collect(),
                total: section.total,
                expanded: section.expanded,
            })
            .collect(),
    }
}
