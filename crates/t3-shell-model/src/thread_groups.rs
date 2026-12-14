use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::collate::locale_compare;
use crate::thread_list::ThreadListSection;
use crate::thread_sort::Row;
use crate::wire::{SettledOverride, ThreadGroup};

/// `threadGroups`: members by group id, groups in order of their first member.
pub fn thread_groups(threads: &[Row]) -> Vec<(String, Vec<Row>)> {
    let mut groups: Vec<(String, Vec<Row>)> = Vec::new();
    let mut index: HashMap<&str, usize> = HashMap::new();
    for thread in threads {
        let Some(group) = &thread.group else {
            continue;
        };
        match index.get(group.id.as_str()) {
            Some(&at) => groups[at].1.push(Arc::clone(thread)),
            None => {
                index.insert(group.id.as_str(), groups.len());
                groups.push((group.id.clone(), vec![Arc::clone(thread)]));
            }
        }
    }
    groups
}

/// `adjacentGroupMembers`: each group lists together at its highest member's place, or with
/// `groups_first`, every group before the ungrouped threads.
pub fn adjacent_group_members(threads: &[Row], groups_first: bool) -> Vec<Row> {
    let groups = thread_groups(threads);
    if groups.is_empty() {
        return threads.to_vec();
    }
    if groups_first {
        return groups
            .into_iter()
            .flat_map(|(_, members)| members)
            .chain(
                threads
                    .iter()
                    .filter(|thread| thread.group.is_none())
                    .cloned(),
            )
            .collect();
    }
    let mut remaining: HashMap<String, Vec<Row>> = groups.into_iter().collect();
    let mut result = Vec::with_capacity(threads.len());
    for thread in threads {
        match &thread.group {
            None => result.push(Arc::clone(thread)),
            Some(group) => {
                if let Some(members) = remaining.remove(&group.id) {
                    result.extend(members);
                }
            }
        }
    }
    result
}

/// `placePinnedGroups`: a pinned member keeps its whole group in Pinned.
pub fn place_pinned_groups(pinned: &mut Vec<Row>, active: &mut Vec<Row>) {
    let pinned_groups: HashSet<String> = pinned
        .iter()
        .filter_map(|thread| thread.group.as_ref().map(|group| group.id.clone()))
        .collect();
    if pinned_groups.is_empty() {
        return;
    }
    let (moved, stay): (Vec<Row>, Vec<Row>) = active.drain(..).partition(|thread| {
        thread
            .group
            .as_ref()
            .is_some_and(|group| pinned_groups.contains(&group.id))
    });
    pinned.extend(moved);
    active.extend(stay);
}

fn starts_collapsed(section: ThreadListSection) -> bool {
    matches!(
        section,
        ThreadListSection::Snoozed | ThreadListSection::Settled
    )
}

fn collapse_key(section: ThreadListSection, group_id: &str) -> String {
    if starts_collapsed(section) {
        format!("{}:{group_id}", section.as_str())
    } else {
        group_id.to_owned()
    }
}

/// `threadGroupCollapsed`. `toggled` holds the groups toggled away from how their section starts.
pub fn thread_group_collapsed(
    section: ThreadListSection,
    group_id: &str,
    toggled: Option<&HashSet<String>>,
) -> bool {
    toggled.is_some_and(|toggled| toggled.contains(&collapse_key(section, group_id)))
        != starts_collapsed(section)
}

const MAX_TOGGLED_THREAD_GROUPS: usize = 200;

/// `toggleThreadGroupCollapse`.
pub fn toggle_thread_group_collapse(
    toggled: &[String],
    section: ThreadListSection,
    group_id: &str,
) -> Vec<String> {
    let key = collapse_key(section, group_id);
    if toggled.contains(&key) {
        return toggled.iter().filter(|id| **id != key).cloned().collect();
    }
    let mut next = toggled.to_vec();
    next.push(key);
    let skip = next.len().saturating_sub(MAX_TOGGLED_THREAD_GROUPS);
    next.split_off(skip)
}

/// `listedThreadGroups`: one per id among unarchived threads, by name, leaving out groups whose
/// members have all settled.
pub fn listed_thread_groups(threads: &[Row]) -> Vec<ThreadGroup> {
    let unarchived: Vec<Row> = threads
        .iter()
        .filter(|thread| thread.archived_at.is_none())
        .cloned()
        .collect();
    let mut groups: Vec<ThreadGroup> = thread_groups(&unarchived)
        .into_iter()
        .filter(|(_, members)| {
            members
                .iter()
                .any(|thread| thread.settled_override != Some(SettledOverride::Settled))
        })
        .filter_map(|(_, members)| members[0].group.clone())
        .collect();
    groups.sort_by(|left, right| locale_compare(&left.name, &right.name));
    groups
}

/// `threadGroupName`: a typed group name the contract accepts.
pub fn thread_group_name(raw: &str) -> Option<String> {
    let cleaned: String = raw
        .chars()
        .map(|character| {
            if character.is_control() {
                ' '
            } else {
                character
            }
        })
        .collect();
    let units: Vec<u16> = cleaned.trim().encode_utf16().take(80).collect();
    let name = String::from_utf16_lossy(&units).trim().to_owned();
    (!name.is_empty()).then_some(name)
}

/// The heading `threadGroupRows` puts on a group's first row: its name and member count, with
/// `+` when `loaded` holds more members than `threads` shows.
pub fn thread_group_headings(threads: &[Row], loaded: Option<&[Row]>) -> HashMap<String, String> {
    let loaded_counts: Option<HashMap<String, usize>> = loaded.map(|loaded| {
        thread_groups(loaded)
            .into_iter()
            .map(|(id, members)| (id, members.len()))
            .collect()
    });
    let mut headings = HashMap::new();
    for (id, members) in thread_groups(threads) {
        let more = loaded_counts
            .as_ref()
            .and_then(|counts| counts.get(&id))
            .is_some_and(|&count| count > members.len());
        let first = &members[0];
        let name = first.group.as_ref().map_or("", |group| group.name.as_str());
        headings.insert(
            first.scoped_key(),
            format!(
                "{name}  ·  {}{}",
                members.len(),
                if more { "+" } else { "" }
            ),
        );
    }
    headings
}
