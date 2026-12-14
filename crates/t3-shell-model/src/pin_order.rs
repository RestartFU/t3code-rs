use std::collections::{HashMap, HashSet};

const DIGITS: &[u8] = b"abcdefghijklmnopqrstuvwxyz";
const BASE: usize = 26;

/// Prefix of a tier that sorts before every plain key (`activeThreadSortKey`).
pub const LEADING_ORDER_TIER: &str = "0";

fn digit_index(byte: u8) -> usize {
    usize::from(byte - b'a')
}

fn is_valid_pin_order_key(key: &str) -> bool {
    let key = key.strip_prefix(LEADING_ORDER_TIER).unwrap_or(key);
    !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_lowercase()) && !key.ends_with('a')
}

fn midpoint(a: &[u8], b: &[u8]) -> Vec<u8> {
    if !b.is_empty() {
        let mut n = 0;
        while n < b.len() && a.get(n).copied().unwrap_or(DIGITS[0]) == b[n] {
            n += 1;
        }
        if n > 0 {
            let mut key = b[..n].to_vec();
            key.extend(midpoint(a.get(n..).unwrap_or_default(), &b[n..]));
            return key;
        }
    }
    let digit_a = a.first().map_or(0, |&byte| digit_index(byte));
    let digit_b = b.first().map_or(BASE, |&byte| digit_index(byte));
    if digit_b > digit_a + 1 {
        return vec![DIGITS[(digit_a + digit_b).div_ceil(2)]];
    }
    if b.len() > 1 {
        return vec![b[0]];
    }
    let mut key = vec![DIGITS[digit_a]];
    key.extend(midpoint(a.get(1..).unwrap_or_default(), &[]));
    key
}

fn text(bytes: Vec<u8>) -> String {
    String::from_utf8(bytes).unwrap_or_default()
}

/// `pinOrderKeyBetween`: a key strictly between two neighbours; `None` bounds are the open ends.
/// `None` when either key is corrupt or they are out of order.
pub fn pin_order_key_between(before: Option<&str>, after: Option<&str>) -> Option<String> {
    let a = before.unwrap_or("");
    let b = after.unwrap_or("");
    if (!a.is_empty() && !is_valid_pin_order_key(a))
        || (!b.is_empty() && !is_valid_pin_order_key(b))
        || (!b.is_empty() && a >= b)
    {
        return None;
    }
    let tier = LEADING_ORDER_TIER.as_bytes();
    let rest = |key: &str| {
        key.as_bytes()
            .get(tier.len()..)
            .unwrap_or_default()
            .to_vec()
    };
    if b.starts_with(LEADING_ORDER_TIER) {
        return Some(format!(
            "{LEADING_ORDER_TIER}{}",
            text(midpoint(&rest(a), &rest(b)))
        ));
    }
    if a.starts_with(LEADING_ORDER_TIER) {
        return Some(format!(
            "{LEADING_ORDER_TIER}{}",
            text(midpoint(&rest(a), &[]))
        ));
    }
    Some(text(midpoint(a.as_bytes(), b.as_bytes())))
}

pub fn top_of_pinned_run_order_key<'a>(
    existing: impl IntoIterator<Item = Option<&'a str>>,
) -> Option<String> {
    let first = existing.into_iter().flatten().min();
    pin_order_key_between(None, first)
}

pub fn generate_spread_pin_order_keys(count: usize) -> Vec<String> {
    let mut width = 2;
    let mut space = BASE.pow(2);
    while space <= (count + 1) * 2 {
        width += 1;
        space *= BASE;
    }
    let step = space as f64 / (count + 1) as f64;
    (0..count)
        .map(|index| {
            let mut value = (step * (index + 1) as f64).round() as usize;
            if value.is_multiple_of(BASE) {
                value += 1;
            }
            let mut key = vec![0; width];
            for slot in key.iter_mut().rev() {
                *slot = DIGITS[value % BASE];
                value /= BASE;
            }
            text(key)
        })
        .collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OrderKeyAssignment {
    pub id: String,
    pub order_key: String,
}

/// `planPinnedReorder`. `keys_by_id` includes rows the list hides, whose keys stay reserved.
pub fn plan_pinned_reorder(
    ordered_ids: &[String],
    keys_by_id: &HashMap<String, Option<String>>,
    moved_id: &str,
    writable_ids: Option<&HashSet<String>>,
    top_key: Option<&str>,
) -> Vec<OrderKeyAssignment> {
    let visible: HashSet<&str> = ordered_ids.iter().map(String::as_str).collect();
    let reserved: HashSet<&str> = keys_by_id
        .iter()
        .filter(|(id, _)| !visible.contains(id.as_str()))
        .filter_map(|(_, key)| key.as_deref())
        .collect();
    let Some(moved_index) = ordered_ids.iter().position(|id| id == moved_id) else {
        return Vec::new();
    };
    let key_of = |id: &str| keys_by_id.get(id).cloned().flatten();
    let before_id = moved_index.checked_sub(1).map(|at| &ordered_ids[at]);
    let after_id = ordered_ids.get(moved_index + 1);
    let before_key = before_id.and_then(|id| key_of(id));
    let after_key = after_id.and_then(|id| key_of(id));
    let before_usable = before_id.is_none() || before_key.is_some();
    let after_usable = after_id.is_none() || after_key.is_some();
    let between = |before: Option<&str>, after: Option<&str>| {
        let lower = match (before, top_key) {
            (None, Some(top))
                if !top.is_empty()
                    && match after {
                        None => true,
                        Some(after) => top < after,
                    } =>
            {
                Some(top)
            }
            _ => before,
        };
        let mut key = pin_order_key_between(lower, after);
        while let Some(candidate) = key.as_deref() {
            if !reserved.contains(candidate) {
                break;
            }
            key = pin_order_key_between(Some(candidate), after);
        }
        key
    };
    if before_usable && after_usable {
        if let Some(key) = between(before_key.as_deref(), after_key.as_deref()) {
            return vec![OrderKeyAssignment {
                id: moved_id.to_owned(),
                order_key: key,
            }];
        }
    }
    if let (Some(writable), Some(tie)) = (writable_ids, before_key.as_deref()) {
        if after_key.as_deref() == Some(tie) {
            let at = |index: usize| key_of(&ordered_ids[index]);
            let mut left = moved_index - 1;
            let mut right = moved_index + 1;
            while left > 0 && at(left - 1).as_deref() == Some(tie) {
                left -= 1;
            }
            while right + 1 < ordered_ids.len() && at(right + 1).as_deref() == Some(tie) {
                right += 1;
            }
            let mut sides = [(left, moved_index), (moved_index, right)];
            if right - moved_index < moved_index - left {
                sides.reverse();
            }
            for (start, end) in sides {
                let mut lower = if start == 0 { None } else { at(start - 1) };
                let upper = if end + 1 == ordered_ids.len() {
                    None
                } else {
                    at(end + 1)
                };
                let mut assignments = Vec::new();
                for id in &ordered_ids[start..=end] {
                    if !writable.contains(id) {
                        break;
                    }
                    let Some(order_key) = between(lower.as_deref(), upper.as_deref()) else {
                        break;
                    };
                    lower = Some(order_key.clone());
                    assignments.push(OrderKeyAssignment {
                        id: id.clone(),
                        order_key,
                    });
                }
                if assignments.len() == end - start + 1 {
                    return assignments;
                }
            }
        }
    }
    let keys: Vec<String> = generate_spread_pin_order_keys(ordered_ids.len() + reserved.len())
        .into_iter()
        .filter(|key| !reserved.contains(key.as_str()))
        .take(ordered_ids.len())
        .collect();
    ordered_ids
        .iter()
        .zip(keys)
        .filter(|(id, key)| key_of(id).as_deref() != Some(key.as_str()))
        .map(|(id, key)| OrderKeyAssignment {
            id: id.clone(),
            order_key: key,
        })
        .collect()
}
