use std::cmp::Ordering;
use std::collections::HashMap;
use std::sync::Arc;

use crate::collate::locale_compare;
use crate::models::EnvironmentThreadShell;
use crate::pin_order::LEADING_ORDER_TIER;
use crate::wire::Ms;

pub type Row = Arc<EnvironmentThreadShell>;

/// `resolveSettledThreadTimestamp`.
pub fn resolve_settled_thread_timestamp(thread: &EnvironmentThreadShell) -> Option<Ms> {
    thread
        .settled_at
        .or_else(|| resolve_thread_activity_timestamp(thread))
}

/// `resolveThreadActivityTimestamp`: the newest of the latest user message and the latest run's
/// request, start and completion, else the row's update.
pub fn resolve_thread_activity_timestamp(thread: &EnvironmentThreadShell) -> Option<Ms> {
    let run = thread.latest_run.as_ref();
    [
        thread.latest_user_message_at,
        run.and_then(|run| run.requested_at),
        run.and_then(|run| run.started_at),
        run.and_then(|run| run.completed_at),
    ]
    .into_iter()
    .flatten()
    .max()
    .or(Some(thread.updated_at))
}

/// `sortSettledThreads`: newest settlement first, then ids in plain order.
pub fn sort_settled_threads(threads: &[Row]) -> Vec<Row> {
    let mut keyed: Vec<(Ms, &Row)> = threads
        .iter()
        .map(|thread| {
            (
                resolve_settled_thread_timestamp(thread).unwrap_or(0),
                thread,
            )
        })
        .collect();
    keyed.sort_by(|(left_at, left), (right_at, right)| {
        right_at.cmp(left_at).then_with(|| left.id.cmp(&right.id))
    });
    keyed
        .into_iter()
        .map(|(_, thread)| Arc::clone(thread))
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadSortOrder {
    UpdatedAt,
    CreatedAt,
}

fn latest_user_message_timestamp(thread: &EnvironmentThreadShell) -> Ms {
    if let Some(authored) = thread.latest_user_authored_message_at {
        return authored.unwrap_or(thread.created_at);
    }
    thread.latest_user_message_at.unwrap_or(thread.updated_at)
}

pub fn thread_sort_timestamp(thread: &EnvironmentThreadShell, order: ThreadSortOrder) -> Ms {
    match order {
        ThreadSortOrder::CreatedAt => thread.created_at,
        ThreadSortOrder::UpdatedAt => latest_user_message_timestamp(thread),
    }
}

/// `sortThreads`: newest first, ties by descending id.
pub fn sort_threads(threads: &[Row], order: ThreadSortOrder) -> Vec<Row> {
    let mut sorted = threads.to_vec();
    sorted.sort_by(|left, right| {
        thread_sort_timestamp(right, order)
            .cmp(&thread_sort_timestamp(left, order))
            .then_with(|| right.id.cmp(&left.id))
    });
    sorted
}

fn identity_tiebreak(left: &EnvironmentThreadShell, right: &EnvironmentThreadShell) -> Ordering {
    locale_compare(&left.id, &right.id)
        .then_with(|| locale_compare(&left.environment_id, &right.environment_id))
}

#[derive(Clone, Copy)]
enum Member<'a> {
    Listed(usize, &'a EnvironmentThreadShell),
    Context(&'a EnvironmentThreadShell),
}

impl<'a> Member<'a> {
    fn thread(self) -> &'a EnvironmentThreadShell {
        match self {
            Self::Listed(_, thread) | Self::Context(thread) => thread,
        }
    }
}

type OwnKey<'a> = dyn Fn(&EnvironmentThreadShell, Option<Ms>) -> Option<String> + 'a;
type FirstKey<'a> = dyn Fn(&EnvironmentThreadShell, Ms) -> Option<String> + 'a;

fn later(left: Option<String>, right: &str) -> Option<String> {
    match left {
        None => Some(right.to_owned()),
        Some(left) if right > left.as_str() => Some(right.to_owned()),
        left => left,
    }
}

/// `groupMemberKeys`, keyed by index into `threads`. A group's first member formed it when its
/// second member was created (`Ms::MAX` while it is alone); `own_key_at` reads `Ms::MIN` for a key
/// saved before stamps.
fn group_member_keys(
    threads: &[Row],
    context: &[Row],
    own_key: &OwnKey<'_>,
    first_key: &FirstKey<'_>,
    own_key_at: &dyn Fn(&EnvironmentThreadShell) -> Ms,
) -> HashMap<usize, Option<String>> {
    let mut keys = HashMap::new();
    if !threads.iter().any(|thread| thread.group.is_some()) {
        return keys;
    }
    let mut order: Vec<String> = Vec::new();
    let mut rows: HashMap<String, Member<'_>> = HashMap::new();
    let mut put = |key: String, member| {
        if !rows.contains_key(&key) {
            order.push(key.clone());
        }
        rows.insert(key, member);
    };
    for thread in context {
        if thread.group.is_some() && thread.archived_at.is_none() {
            put(thread.scoped_key(), Member::Context(thread));
        }
    }
    for (index, thread) in threads.iter().enumerate() {
        put(thread.scoped_key(), Member::Listed(index, thread));
    }
    let mut group_order: Vec<&str> = Vec::new();
    let mut groups: HashMap<&str, Vec<Member<'_>>> = HashMap::new();
    for key in &order {
        let member = rows[key];
        let Some(group) = member.thread().group.as_ref() else {
            continue;
        };
        groups
            .entry(group.id.as_str())
            .or_insert_with(|| {
                group_order.push(group.id.as_str());
                Vec::new()
            })
            .push(member);
    }
    for group_id in group_order {
        let mut members = groups.remove(group_id).unwrap_or_default();
        if !members
            .iter()
            .any(|member| matches!(member, Member::Listed(..)))
        {
            continue;
        }
        members.sort_by(|left, right| {
            let (left, right) = (left.thread(), right.thread());
            left.created_at
                .cmp(&right.created_at)
                .then_with(|| identity_tiebreak(left, right))
        });
        let formed_at = members
            .get(1)
            .map_or(Ms::MAX, |member| member.thread().created_at);
        let own: Vec<(usize, String, Ms)> = members
            .iter()
            .enumerate()
            .filter_map(|(position, member)| {
                let thread = member.thread();
                let key = if position == 0 {
                    own_key(thread, Some(formed_at))
                } else {
                    own_key(thread, None)
                };
                key.map(|key| (position, key, own_key_at(thread)))
            })
            .collect();
        let first_place = first_key(members[0].thread(), formed_at);
        let mut floor = if own.iter().any(|(position, ..)| *position == 0) {
            own.iter()
                .fold(first_place.clone(), |min, (_, key, _)| match min {
                    Some(min) if key.as_str() < min.as_str() => Some(key.clone()),
                    min => min,
                })
        } else {
            first_place.clone()
        };
        for (position, member) in members.iter().enumerate() {
            let thread = member.thread();
            let mut key = if position == 0 {
                first_place.clone()
            } else {
                own_key(thread, None)
            };
            if key.is_none() {
                let base = own
                    .iter()
                    .filter(|(.., at)| *at < thread.created_at)
                    .fold(floor.clone(), |max, (_, key, _)| later(max, key));
                key = base.map(|base| format!("{base}n"));
                floor = key.clone();
            }
            if let Member::Listed(index, _) = member {
                keys.insert(*index, key);
            }
        }
    }
    keys
}

/// `sortPinnedThreadsByOrderKey`: keyed pins in key order, then the rest newest first with each
/// group's keyless members together at its oldest member's place.
pub fn sort_pinned_threads_by_order_key(threads: &[Row]) -> Vec<Row> {
    if threads.len() < 2 {
        return threads.to_vec();
    }
    let own = |thread: &EnvironmentThreadShell, _: Option<Ms>| thread.pin_order_key.clone();
    let member_keys = group_member_keys(
        threads,
        threads,
        &own,
        &|thread, formed_at| own(thread, Some(formed_at)),
        &|_| Ms::MIN,
    );
    let mut keyed: Vec<(String, &Row)> = Vec::new();
    let mut keyless: Vec<&Row> = Vec::new();
    for (index, thread) in threads.iter().enumerate() {
        let key = match member_keys.get(&index) {
            Some(key) => key.clone(),
            None => thread.pin_order_key.clone(),
        };
        match key {
            Some(key) => keyed.push((key, thread)),
            None => keyless.push(thread),
        }
    }
    keyed.sort_by(|(left_key, left), (right_key, right)| {
        left_key
            .cmp(right_key)
            .then_with(|| identity_tiebreak(left, right))
    });
    let mut group_times: HashMap<&str, Ms> = HashMap::new();
    for thread in &keyless {
        if let Some(group) = &thread.group {
            let at = group_times.entry(group.id.as_str()).or_insert(Ms::MAX);
            *at = (*at).min(thread.created_at);
        }
    }
    let place_of = |thread: &EnvironmentThreadShell| match &thread.group {
        Some(group) => group_times[group.id.as_str()],
        None => thread.created_at,
    };
    keyless.sort_by(|left, right| {
        place_of(right)
            .cmp(&place_of(left))
            .then_with(|| {
                let left_group = left.group.as_ref().map_or("", |group| group.id.as_str());
                let right_group = right.group.as_ref().map_or("", |group| group.id.as_str());
                locale_compare(left_group, right_group)
            })
            .then_with(|| left.created_at.cmp(&right.created_at))
            .then_with(|| identity_tiebreak(left, right))
    });
    keyed
        .into_iter()
        .map(|(_, thread)| thread)
        .chain(keyless)
        .cloned()
        .collect()
}

const IMPLIED_KEY_WIDTH: u32 = 10;
const IMPLIED_KEY_MAX_MS: Ms = 26_i64.pow(IMPLIED_KEY_WIDTH) - 1;

fn active_thread_anchor_timestamp_ms(thread: &EnvironmentThreadShell) -> Ms {
    thread
        .created_at
        .max(0)
        .max(thread.unsettled_at.unwrap_or(0))
}

/// `activeThreadSortKey`.
pub fn active_thread_sort_key(thread: &EnvironmentThreadShell) -> String {
    match &thread.active_order_key {
        Some(key) => key.clone(),
        None => active_order_key_at(active_thread_anchor_timestamp_ms(thread)),
    }
}

/// `activeOrderKeyAt`: a key in the leading tier, newer times first.
pub fn active_order_key_at(timestamp: Ms) -> String {
    let mut value = IMPLIED_KEY_MAX_MS - timestamp.clamp(0, IMPLIED_KEY_MAX_MS);
    let mut digits = vec![b'a'; IMPLIED_KEY_WIDTH as usize];
    for slot in digits.iter_mut().rev() {
        *slot = b'a' + (value % 26) as u8;
        value /= 26;
    }
    format!(
        "{LEADING_ORDER_TIER}{}n",
        String::from_utf8(digits).unwrap_or_default()
    )
}

pub type SortKey<'a> = Box<dyn Fn(&EnvironmentThreadShell) -> String + 'a>;
pub type ArrangedKey<'a> = Box<dyn Fn(&EnvironmentThreadShell, Ms) -> Option<String> + 'a>;
pub type OriginAt<'a> = Box<dyn Fn(&EnvironmentThreadShell, Ms) -> Ms + 'a>;

/// How a shelf mode places Active threads (`ActiveOrder`).
pub struct ActiveOrder<'a> {
    /// The sort key of an ungrouped thread.
    pub key: SortKey<'a>,
    /// The place a user gave this thread, or `None` when none still holds at `since`.
    pub arranged_key: ArrangedKey<'a>,
    /// When a group's first thread last returned, as seen when its group formed at `formed_at`.
    pub origin_at: Option<OriginAt<'a>>,
}

impl Default for ActiveOrder<'_> {
    fn default() -> Self {
        Self {
            key: Box::new(active_thread_sort_key),
            arranged_key: Box::new(|thread, _| thread.active_order_key.clone()),
            origin_at: None,
        }
    }
}

/// `activeSortKeys`, by index into `threads`. `context` adds the visible threads of other
/// sections, so a member that settles or snoozes still holds its group's place.
pub fn active_sort_keys(threads: &[Row], order: &ActiveOrder<'_>, context: &[Row]) -> Vec<String> {
    let placed_at = |thread: &EnvironmentThreadShell, formed_at: Option<Ms>| {
        active_thread_anchor_timestamp_ms(thread).max(match (formed_at, &order.origin_at) {
            (Some(formed_at), Some(origin_at)) => origin_at(thread, formed_at),
            _ => 0,
        })
    };
    let arranged = |thread: &EnvironmentThreadShell, formed_at: Option<Ms>| {
        (order.arranged_key)(thread, placed_at(thread, formed_at))
    };
    let member_keys = group_member_keys(
        threads,
        context,
        &arranged,
        &|thread, formed_at| {
            arranged(thread, Some(formed_at))
                .or_else(|| Some(active_order_key_at(placed_at(thread, Some(formed_at)))))
        },
        &|thread| thread.active_order_at.unwrap_or(Ms::MIN),
    );
    threads
        .iter()
        .enumerate()
        .map(|(index, thread)| match member_keys.get(&index) {
            Some(Some(key)) => key.clone(),
            _ => (order.key)(thread),
        })
        .collect()
}

/// `sortActiveThreadsByOrderKey`.
pub fn sort_active_threads_by_order_key(
    threads: &[Row],
    order: Option<&ActiveOrder<'_>>,
    context: Option<&[Row]>,
) -> Vec<Row> {
    if threads.len() < 2 {
        return threads.to_vec();
    }
    let default_order = ActiveOrder::default();
    let keys = active_sort_keys(
        threads,
        order.unwrap_or(&default_order),
        context.unwrap_or(threads),
    );
    let mut indices: Vec<usize> = (0..threads.len()).collect();
    indices.sort_by(|&left, &right| {
        keys[left]
            .cmp(&keys[right])
            .then_with(|| identity_tiebreak(&threads[left], &threads[right]))
    });
    indices
        .into_iter()
        .map(|index| Arc::clone(&threads[index]))
        .collect()
}
