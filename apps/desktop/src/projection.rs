use std::collections::HashSet;

use gpui::SharedString;
use serde_json::Value;
use t3_shell_model::project_identity::derive_project_identity;
use t3_shell_model::store::ShellStore;
use t3_shell_model::thread_list::{
    derive_thread_list_shelves, partition_thread_list, DeriveThreadListShelvesInput,
    PartitionThreadListInput, THREAD_LIST_SETTLED_INITIAL_COUNT,
};
use t3_shell_model::thread_shell::{EnvironmentShellInput, ThreadShells};
use t3_shell_model::thread_sort::Row;
use t3_shell_model::thread_status::{resolve_thread_row_state, ThreadRowInput};
use t3_shell_model::time_label::sidebar_time_label;

use crate::model::{SectionKind, SidebarModel, SidebarRow, SidebarSection, StatusPill};

#[derive(Clone, Debug)]
pub struct Shelves {
    pub working_expanded: bool,
    pub snoozed_expanded: bool,
    pub settled_expanded: bool,
    pub settled_limit: usize,
}

impl Default for Shelves {
    fn default() -> Self {
        Self {
            working_expanded: false,
            snoozed_expanded: false,
            settled_expanded: false,
            settled_limit: THREAD_LIST_SETTLED_INITIAL_COUNT,
        }
    }
}

impl Shelves {
    pub fn expanded(&self, kind: SectionKind) -> bool {
        match kind {
            SectionKind::Working => self.working_expanded,
            SectionKind::Snoozed => self.snoozed_expanded,
            SectionKind::Settled => self.settled_expanded,
            SectionKind::Pinned | SectionKind::Active => true,
        }
    }

    pub fn toggle(&mut self, kind: SectionKind) {
        match kind {
            SectionKind::Working => self.working_expanded = !self.working_expanded,
            SectionKind::Snoozed => self.snoozed_expanded = !self.snoozed_expanded,
            SectionKind::Settled => self.settled_expanded = !self.settled_expanded,
            SectionKind::Pinned | SectionKind::Active => {}
        }
    }
}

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
    let shells = ThreadShells::build(&[EnvironmentShellInput {
        environment_id: environment.id,
        threads: environment.store.threads(),
        connection_phase: None,
        thread_groups_enabled: false,
    }]);
    let moved = shells.moved_copy_keys(&|_, _| false);
    let threads = shells.navigation_thread_shells(&HashSet::new(), &moved);
    let partition = partition_thread_list(PartitionThreadListInput {
        threads: &threads,
        now_ms,
        delegated_under_parent: Some(shells.delegated_under_parent()),
        working_shelf_enabled: true,
        ..Default::default()
    });
    let route_in =
        |rows: &[Row]| active.filter(|key| rows.iter().any(|thread| thread.scoped_key() == *key));
    let parked = route_in(&partition.snoozed_threads).or(route_in(&partition.settled_threads));
    let derived = derive_thread_list_shelves(DeriveThreadListShelvesInput {
        working_threads: &partition.working_threads,
        snoozed_threads: &partition.snoozed_threads,
        settled_threads: &partition.settled_threads,
        working_shelf_expanded: shelves.working_expanded,
        snoozed_shelf_expanded: shelves.snoozed_expanded,
        settled_shelf_expanded: shelves.settled_expanded,
        working_route_thread_key: route_in(&partition.working_threads),
        parked_route_thread_key: parked,
        settled_limit: shelves.settled_limit,
        ..Default::default()
    });
    let rows = |threads: &[Row], unsettle: bool| -> Vec<SidebarRow> {
        threads
            .iter()
            .map(|thread| row(thread, environment, active, unsettle, now_ms))
            .collect()
    };
    let mut sections = Vec::new();
    let mut push = |kind: SectionKind, rows: Vec<SidebarRow>, total: usize| {
        if total > 0 {
            sections.push(SidebarSection {
                kind,
                rows,
                total,
                expanded: shelves.expanded(kind),
            });
        }
    };
    push(
        SectionKind::Pinned,
        rows(&partition.pinned_threads, false),
        partition.pinned_threads.len(),
    );
    push(
        SectionKind::Active,
        rows(&partition.active_threads, false),
        partition.active_threads.len(),
    );
    push(
        SectionKind::Working,
        rows(&derived.visible_working_threads, false),
        derived.working_count,
    );
    push(
        SectionKind::Snoozed,
        rows(&derived.visible_snoozed_threads, false),
        derived.snoozed_count,
    );
    push(
        SectionKind::Settled,
        rows(&derived.rendered_settled_threads, true),
        derived.settled_count,
    );
    SidebarModel { sections }
}
