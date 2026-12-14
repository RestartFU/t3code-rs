use std::collections::HashSet;
use std::sync::Arc;

use crate::models::EnvironmentThreadShell;
use crate::thread_groups::{adjacent_group_members, place_pinned_groups};
use crate::thread_inbox::{
    is_thread_working, sort_inbox_threads_by_return, sort_working_threads_by_send, ReturnedAt,
};
use crate::thread_settled::effective_snoozed;
use crate::thread_shell::{is_shown_under_parent, moved_thread_copy_keys};
use crate::thread_sort::{
    sort_active_threads_by_order_key, sort_pinned_threads_by_order_key, sort_settled_threads, Row,
};
use crate::wire::{scoped_key, thread_key, Ms, SettledOverride};

/// The settled shelf lists this many threads first,
pub const THREAD_LIST_SETTLED_INITIAL_COUNT: usize = 10;
/// then this many more per page.
pub const THREAD_LIST_SETTLED_PAGE_COUNT: usize = 25;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ThreadListSection {
    Pinned,
    Active,
    Working,
    Snoozed,
    Settled,
}

impl ThreadListSection {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pinned => "pinned",
            Self::Active => "active",
            Self::Working => "working",
            Self::Snoozed => "snoozed",
            Self::Settled => "settled",
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct FilterVisibleThreadListOptions<'a> {
    pub environment_id: Option<&'a str>,
    /// `environment:project` keys.
    pub scoped_project_keys: Option<&'a HashSet<String>>,
    /// Thread keys (`thread_key`) of delegated tasks whose parent this client lists.
    pub delegated_under_parent: Option<&'a HashSet<String>>,
}

/// `filterVisibleThreadListThreads`: unarchived, not shown under a listed parent, within the
/// scope, and without moved copies whose continuation is also listed.
pub fn filter_visible_thread_list_threads(
    threads: &[Row],
    options: FilterVisibleThreadListOptions<'_>,
) -> Vec<Row> {
    let empty = HashSet::new();
    let delegated_under_parent = options.delegated_under_parent.unwrap_or(&empty);
    let listed: Vec<Row> = threads
        .iter()
        .filter(|thread| {
            thread.archived_at.is_none()
                && !is_shown_under_parent(
                    &thread.environment_id,
                    &thread.id,
                    &thread.lineage,
                    delegated_under_parent,
                )
                && match options.environment_id {
                    None => true,
                    Some(environment_id) => environment_id == thread.environment_id,
                }
                && in_scope(
                    options.scoped_project_keys,
                    &scoped_key(&thread.environment_id, &thread.project_id),
                )
        })
        .cloned()
        .collect();
    let moved_copies = moved_thread_copy_keys(&listed);
    if moved_copies.is_empty() {
        return listed;
    }
    listed
        .into_iter()
        .filter(|thread| !moved_copies.contains(&thread_key(&thread.environment_id, &thread.id)))
        .collect()
}

fn in_scope(scope: Option<&HashSet<String>>, key: &str) -> bool {
    match scope {
        None => true,
        Some(keys) => keys.contains(key),
    }
}

/// `resolveThreadListSection`: snoozed, then settled, then pinned, then working, else active.
pub fn resolve_thread_list_section(
    snoozed: bool,
    settled: bool,
    pinned: bool,
    working: bool,
) -> ThreadListSection {
    if snoozed {
        ThreadListSection::Snoozed
    } else if settled {
        ThreadListSection::Settled
    } else if pinned {
        ThreadListSection::Pinned
    } else if working {
        ThreadListSection::Working
    } else {
        ThreadListSection::Active
    }
}

pub type SortSettled<'a> = &'a dyn Fn(&[Row]) -> Vec<Row>;

pub type ThreadOverride<'a> = &'a dyn Fn(&Row, &str) -> Option<(ThreadListSection, Row)>;

#[derive(Clone, Copy, Default)]
pub struct PartitionThreadListInput<'a> {
    pub threads: &'a [Row],
    pub now_ms: Ms,
    pub environment_id: Option<&'a str>,
    pub scoped_project_keys: Option<&'a HashSet<String>>,
    pub delegated_under_parent: Option<&'a HashSet<String>>,
    /// Environments that support snoozing; `None` means all.
    pub snooze_environment_ids: Option<&'a HashSet<String>>,
    /// Environments that support settling; `None` means all.
    pub settlement_environment_ids: Option<&'a HashSet<String>>,
    /// Scoped keys of threads with queued offline messages; they stay out of Settled.
    pub queued_thread_keys: Option<&'a HashSet<String>>,
    pub working_shelf_enabled: bool,
    /// Sort Active by the user's latest message instead of order keys.
    pub sort_active_by_send: bool,
    pub is_working: Option<&'a dyn Fn(&EnvironmentThreadShell) -> bool>,
    pub inbox_return_at: Option<ReturnedAt<'a>>,
    pub sort_settled: Option<SortSettled<'a>>,
    /// Receives each thread and its scoped key; returns a section and row to use instead.
    pub override_thread: Option<ThreadOverride<'a>>,
}

#[derive(Clone, Debug, Default)]
pub struct ThreadListPartition {
    pub visible_threads: Vec<Row>,
    pub pinned_threads: Vec<Row>,
    pub active_threads: Vec<Row>,
    pub working_threads: Vec<Row>,
    pub snoozed_threads: Vec<Row>,
    pub settled_threads: Vec<Row>,
    pub searchable_threads: Vec<Row>,
    pub next_snooze_wake_at: Option<Ms>,
}

fn sort_snoozed_threads(threads: &[Row]) -> Vec<Row> {
    let mut sorted = threads.to_vec();
    sorted.sort_by_key(|thread| thread.snoozed_until.unwrap_or(0));
    sorted
}

/// `partitionThreadList`.
pub fn partition_thread_list(input: PartitionThreadListInput<'_>) -> ThreadListPartition {
    let visible_threads = filter_visible_thread_list_threads(
        input.threads,
        FilterVisibleThreadListOptions {
            environment_id: input.environment_id,
            scoped_project_keys: input.scoped_project_keys,
            delegated_under_parent: input.delegated_under_parent,
        },
    );
    let working_shelf_enabled = input.working_shelf_enabled;
    let check_working = |thread: &EnvironmentThreadShell| match input.is_working {
        Some(is_working) => is_working(thread),
        None => is_thread_working(thread),
    };
    let queued = input.queued_thread_keys.filter(|keys| !keys.is_empty());
    let mut pinned = Vec::new();
    let mut active = Vec::new();
    let mut working = Vec::new();
    let mut snoozed = Vec::new();
    let mut settled = Vec::new();
    let mut push = |section: ThreadListSection, thread: Row| match section {
        ThreadListSection::Pinned => pinned.push(thread),
        ThreadListSection::Active => active.push(thread),
        ThreadListSection::Working => working.push(thread),
        ThreadListSection::Snoozed => snoozed.push(thread),
        ThreadListSection::Settled => settled.push(thread),
    };
    for thread in &visible_threads {
        let key = scoped_key(&thread.environment_id, &thread.id);
        if let Some((section, row)) = input
            .override_thread
            .and_then(|override_thread| override_thread(thread, &key))
        {
            push(section, row);
            continue;
        }
        let supports_snooze = in_scope(input.snooze_environment_ids, &thread.environment_id);
        let supports_settlement =
            in_scope(input.settlement_environment_ids, &thread.environment_id);
        let is_snoozed = supports_snooze && effective_snoozed(thread, input.now_ms);
        let is_settled = supports_settlement
            && thread.settled_override == Some(SettledOverride::Settled)
            && !queued.is_some_and(|queued| queued.contains(&key));
        let is_pinned = thread.pinned_at.is_some();
        let section = resolve_thread_list_section(
            is_snoozed,
            is_settled,
            is_pinned,
            !is_snoozed
                && !is_settled
                && !is_pinned
                && working_shelf_enabled
                && thread.group.is_none()
                && check_working(thread),
        );
        push(section, Arc::clone(thread));
    }
    place_pinned_groups(&mut pinned, &mut active);
    let pinned_threads = adjacent_group_members(&sort_pinned_threads_by_order_key(&pinned), false);
    let sorted_active = if input.sort_active_by_send {
        sort_working_threads_by_send(&active)
    } else if working_shelf_enabled {
        sort_inbox_threads_by_return(&active, input.inbox_return_at, Some(&visible_threads))
    } else {
        sort_active_threads_by_order_key(&active, None, Some(&visible_threads))
    };
    let active_threads = adjacent_group_members(&sorted_active, true);
    let working_threads = adjacent_group_members(&sort_working_threads_by_send(&working), true);
    let snoozed_by_wake = sort_snoozed_threads(&snoozed);
    let snoozed_threads = adjacent_group_members(&snoozed_by_wake, true);
    let settled_threads = match input.sort_settled {
        Some(sort) => sort(&settled),
        None => sort_settled_threads(&settled),
    };
    let next_snooze_wake_at = snoozed_by_wake
        .iter()
        .find_map(|thread| thread.snoozed_until);
    let searchable_threads = pinned_threads
        .iter()
        .chain(&active_threads)
        .chain(&working_threads)
        .chain(&snoozed_threads)
        .chain(&settled_threads)
        .cloned()
        .collect();
    ThreadListPartition {
        visible_threads,
        pinned_threads,
        active_threads,
        working_threads,
        snoozed_threads,
        settled_threads,
        searchable_threads,
        next_snooze_wake_at,
    }
}

fn route_thread_only(threads: &[Row], route_thread_key: Option<&str>) -> Vec<Row> {
    let Some(route_thread_key) = route_thread_key else {
        return Vec::new();
    };
    threads
        .iter()
        .find(|thread| thread.scoped_key() == route_thread_key)
        .cloned()
        .into_iter()
        .collect()
}

#[derive(Clone, Copy, Default)]
pub struct DeriveThreadListShelvesInput<'a> {
    pub working_threads: &'a [Row],
    pub snoozed_threads: &'a [Row],
    pub settled_threads: &'a [Row],
    pub working_shelf_expanded: bool,
    pub snoozed_shelf_expanded: bool,
    pub settled_shelf_expanded: bool,
    /// Scoped key of the open thread when it sits in Working.
    pub working_route_thread_key: Option<&'a str>,
    /// Scoped key of the open thread when it sits in Snoozed or Settled.
    pub parked_route_thread_key: Option<&'a str>,
    pub settled_limit: usize,
    pub is_listed_settled: Option<&'a dyn Fn(&EnvironmentThreadShell) -> bool>,
    pub unloaded_settled_count: usize,
}

#[derive(Clone, Debug, Default)]
pub struct DerivedThreadListShelves {
    pub listed_settled_threads: Vec<Row>,
    pub visible_settled_threads: Vec<Row>,
    pub rendered_settled_threads: Vec<Row>,
    pub visible_snoozed_threads: Vec<Row>,
    pub visible_working_threads: Vec<Row>,
    pub working_count: usize,
    pub snoozed_count: usize,
    pub settled_count: usize,
    pub hidden_settled_count: usize,
}

/// `deriveThreadListShelves`: pages the settled shelf and keeps the open thread visible under a
/// collapsed shelf.
pub fn derive_thread_list_shelves(
    input: DeriveThreadListShelvesInput<'_>,
) -> DerivedThreadListShelves {
    let listed_settled_threads: Vec<Row> = match input.is_listed_settled {
        None => input.settled_threads.to_vec(),
        Some(is_listed) => input
            .settled_threads
            .iter()
            .filter(|thread| is_listed(thread))
            .cloned()
            .collect(),
    };
    let settled_count = input.settled_threads.len() + input.unloaded_settled_count;
    let limited = &listed_settled_threads[..listed_settled_threads.len().min(input.settled_limit)];
    let route_settled = input.parked_route_thread_key.and_then(|route_key| {
        if limited
            .iter()
            .any(|thread| thread.scoped_key() == route_key)
        {
            None
        } else {
            input
                .settled_threads
                .iter()
                .find(|thread| thread.scoped_key() == route_key)
        }
    });
    let mut paged_settled = limited.to_vec();
    paged_settled.extend(route_settled.cloned());
    let visible_settled_threads = adjacent_group_members(
        if paged_settled.len() == input.settled_threads.len() {
            input.settled_threads
        } else {
            &paged_settled
        },
        false,
    );
    let rendered_settled_threads = if input.settled_shelf_expanded {
        visible_settled_threads.clone()
    } else {
        route_thread_only(&visible_settled_threads, input.parked_route_thread_key)
    };
    let visible_snoozed_threads = if input.snoozed_shelf_expanded {
        input.snoozed_threads.to_vec()
    } else {
        route_thread_only(input.snoozed_threads, input.parked_route_thread_key)
    };
    let visible_working_threads = if input.working_shelf_expanded {
        input.working_threads.to_vec()
    } else {
        route_thread_only(input.working_threads, input.working_route_thread_key)
    };
    DerivedThreadListShelves {
        hidden_settled_count: settled_count.saturating_sub(visible_settled_threads.len()),
        listed_settled_threads,
        visible_settled_threads,
        rendered_settled_threads,
        visible_snoozed_threads,
        visible_working_threads,
        working_count: input.working_threads.len(),
        snoozed_count: input.snoozed_threads.len(),
        settled_count,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OlderSettledScope {
    pub environment_id: String,
    /// `None` reads every project.
    pub project_ids: Option<Vec<String>>,
}

/// `resolveOlderSettledScopes`: the scoped projects of each environment, or every project.
pub fn resolve_older_settled_scopes(
    environment_ids: &[String],
    scoped_project_keys: Option<&[String]>,
    project_refs: Option<&[(String, String)]>,
) -> Vec<OlderSettledScope> {
    if scoped_project_keys.is_none() && project_refs.is_none() {
        return environment_ids
            .iter()
            .map(|environment_id| OlderSettledScope {
                environment_id: environment_id.clone(),
                project_ids: None,
            })
            .collect();
    }
    environment_ids
        .iter()
        .filter_map(|environment_id| {
            let project_ids: Vec<String> = match project_refs {
                Some(refs) => refs
                    .iter()
                    .filter(|(ref_environment, _)| ref_environment == environment_id)
                    .map(|(_, project_id)| project_id.clone())
                    .collect(),
                None => {
                    let prefix = format!("{environment_id}:");
                    scoped_project_keys
                        .unwrap_or_default()
                        .iter()
                        .filter_map(|key| key.strip_prefix(&prefix).map(str::to_owned))
                        .collect()
                }
            };
            (!project_ids.is_empty()).then(|| OlderSettledScope {
                environment_id: environment_id.clone(),
                project_ids: Some(project_ids),
            })
        })
        .collect()
}
