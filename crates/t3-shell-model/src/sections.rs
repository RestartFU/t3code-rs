use std::collections::HashSet;

use crate::thread_list::{
    derive_thread_list_shelves, partition_thread_list, DeriveThreadListShelvesInput,
    PartitionThreadListInput, THREAD_LIST_SETTLED_INITIAL_COUNT,
};
use crate::thread_shell::{EnvironmentShellInput, ThreadShells};
use crate::thread_sort::Row;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum SectionKind {
    Pinned,
    Active,
    Working,
    Snoozed,
    Settled,
}

impl SectionKind {
    pub fn label(self) -> &'static str {
        match self {
            SectionKind::Pinned => "Pinned",
            SectionKind::Active => "Inbox",
            SectionKind::Working => "Working",
            SectionKind::Snoozed => "Snoozed",
            SectionKind::Settled => "Settled",
        }
    }

    pub fn is_shelf(self) -> bool {
        matches!(
            self,
            SectionKind::Working | SectionKind::Snoozed | SectionKind::Settled
        )
    }

    pub fn uses_slim_rows(self) -> bool {
        matches!(self, SectionKind::Snoozed | SectionKind::Settled)
    }
}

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

#[derive(Clone, Debug)]
pub struct Section {
    pub kind: SectionKind,
    pub rows: Vec<Row>,
    pub total: usize,
    pub expanded: bool,
}

/// The thread list as its non-empty sections, in display order.
pub fn sections(
    environments: &[EnvironmentShellInput],
    shelves: &Shelves,
    active: Option<&str>,
    now_ms: i64,
    keep: impl Fn(&Row) -> bool,
) -> Vec<Section> {
    let shells = ThreadShells::build(environments);
    let moved = shells.moved_copy_keys(&|_, _| false);
    let mut threads = shells.navigation_thread_shells(&HashSet::new(), &moved);
    threads.retain(keep);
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
    let pinned = partition.pinned_threads.len();
    let inbox = partition.active_threads.len();
    [
        (SectionKind::Pinned, partition.pinned_threads, pinned),
        (SectionKind::Active, partition.active_threads, inbox),
        (
            SectionKind::Working,
            derived.visible_working_threads,
            derived.working_count,
        ),
        (
            SectionKind::Snoozed,
            derived.visible_snoozed_threads,
            derived.snoozed_count,
        ),
        (
            SectionKind::Settled,
            derived.rendered_settled_threads,
            derived.settled_count,
        ),
    ]
    .into_iter()
    .filter(|(_, _, total)| *total > 0)
    .map(|(kind, rows, total)| Section {
        kind,
        rows: rows.to_vec(),
        total,
        expanded: shelves.expanded(kind),
    })
    .collect()
}
