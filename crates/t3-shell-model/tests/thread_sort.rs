mod common;

use std::collections::HashMap;

use common::{at, ids, row, shell};
use t3_shell_model::models::ThreadRunSummary;
use t3_shell_model::pin_order::{
    generate_spread_pin_order_keys, pin_order_key_between, plan_pinned_reorder,
};
use t3_shell_model::thread_sort::{
    active_thread_sort_key, resolve_settled_thread_timestamp, sort_active_threads_by_order_key,
    sort_settled_threads, sort_threads, ThreadSortOrder,
};
use t3_shell_model::wire::RunStatus;

#[test]
fn settled_timestamp_prefers_the_persisted_settlement_stamp_over_later_activity() {
    let mut thread = shell("thread-1");
    thread.settled_at = Some(at("2026-03-09T10:00:00.000Z"));
    thread.latest_user_message_at = Some(at("2026-03-09T11:00:00.000Z"));
    thread.updated_at = at("2026-03-09T12:00:00.000Z");
    assert_eq!(
        resolve_settled_thread_timestamp(&thread),
        Some(at("2026-03-09T10:00:00.000Z"))
    );
}

#[test]
fn settled_sort_counts_a_turn_completion_as_activity_for_auto_settled_threads() {
    let mut message_only = shell("message-only");
    message_only.updated_at = at("2026-03-09T09:00:00.000Z");
    message_only.latest_user_message_at = Some(at("2026-03-09T10:04:00.000Z"));
    let mut completed_later = shell("completed-later");
    completed_later.updated_at = at("2026-03-09T09:00:00.000Z");
    completed_later.latest_user_message_at = Some(at("2026-03-09T10:00:00.000Z"));
    completed_later.latest_run = Some(ThreadRunSummary {
        run_id: "run-1".to_owned(),
        status: RunStatus::Completed,
        requested_at: Some(at("2026-03-09T10:00:00.000Z")),
        started_at: Some(at("2026-03-09T10:00:00.000Z")),
        completed_at: Some(at("2026-03-09T10:30:00.000Z")),
        assistant_message_id: None,
    });
    let sorted = sort_settled_threads(&[row(message_only), row(completed_later)]);
    assert_eq!(ids(&sorted), ["completed-later", "message-only"]);
}

#[test]
fn sort_threads_preserves_references_input_order_and_descending_id_ties() {
    let threads = [row(shell("a")), row(shell("z"))];
    let sorted = sort_threads(&threads, ThreadSortOrder::UpdatedAt);
    assert_eq!(ids(&sorted), ["z", "a"]);
    assert!(std::sync::Arc::ptr_eq(&sorted[0], &threads[1]));
    assert_eq!(threads[0].id, "a");
}

#[test]
fn sort_threads_orders_last_user_message_by_what_the_user_wrote() {
    let mut agent_posted = shell("agent-posted");
    agent_posted.latest_user_authored_message_at = Some(Some(at("2026-03-09T10:00:00.000Z")));
    agent_posted.latest_user_message_at = Some(at("2026-03-09T10:30:00.000Z"));
    let mut user_wrote = shell("user-wrote");
    user_wrote.latest_user_authored_message_at = Some(Some(at("2026-03-09T10:10:00.000Z")));
    user_wrote.latest_user_message_at = Some(at("2026-03-09T10:10:00.000Z"));
    let sorted = sort_threads(
        &[row(agent_posted), row(user_wrote)],
        ThreadSortOrder::UpdatedAt,
    );
    assert_eq!(ids(&sorted), ["user-wrote", "agent-posted"]);
}

#[test]
fn pinned_reorder_materializes_keyless_rows_without_overwriting_hidden_slots() {
    let reserved = generate_spread_pin_order_keys(6);
    let mut keys_by_id: HashMap<String, Option<String>> = HashMap::from([
        ("a".to_owned(), None),
        ("b".to_owned(), None),
        ("c".to_owned(), None),
    ]);
    for (index, key) in reserved.iter().enumerate() {
        keys_by_id.insert(format!("hidden-{index}"), Some(key.clone()));
    }
    let ordered = ["c", "a", "b"].map(str::to_owned);
    let assignments = plan_pinned_reorder(&ordered, &keys_by_id, "c", None, None);
    let assigned: Vec<&str> = assignments.iter().map(|a| a.id.as_str()).collect();
    assert_eq!(assigned, ["c", "a", "b"]);
    let keys: Vec<&String> = assignments.iter().map(|a| &a.order_key).collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(keys, sorted);
    sorted.dedup();
    assert_eq!(sorted.len(), 3);
    assert!(keys.iter().all(|key| !reserved.contains(key)));
}

#[test]
fn spread_pin_order_keys_leave_unique_insertable_keys() {
    for count in [1, 676] {
        let keys = generate_spread_pin_order_keys(count);
        assert_eq!(keys.len(), count);
        let mut sorted = keys.clone();
        sorted.sort();
        sorted.dedup();
        assert_eq!(sorted, keys);
        for index in 0..keys.len() {
            let before = index.checked_sub(1).map(|at| keys[at].as_str());
            let after = keys[index].as_str();
            let bytes = after.as_bytes();
            assert!(bytes.iter().all(u8::is_ascii_lowercase));
            assert_ne!(bytes[bytes.len() - 1], b'a');
            let between = pin_order_key_between(before, Some(after)).expect("insertable");
            assert!(between.as_str() < after);
            if let Some(before) = before {
                assert!(between.as_str() > before);
            }
        }
    }
}

#[test]
fn active_sort_keeps_new_and_reopened_threads_ahead_of_the_saved_order() {
    let mut arranged_first = shell("arranged-first");
    arranged_first.created_at = at("2026-03-09T09:00:00.000Z");
    arranged_first.active_order_key = Some("f".to_owned());
    let mut new = shell("new");
    new.created_at = at("2026-03-09T11:00:00.000Z");
    let mut arranged_last = shell("arranged-last");
    arranged_last.created_at = at("2026-03-09T12:00:00.000Z");
    arranged_last.unsettled_at = Some(at("2026-03-09T13:00:00.000Z"));
    arranged_last.active_order_key = Some("t".to_owned());
    let mut reopened = shell("reopened");
    reopened.created_at = at("2026-03-01T09:00:00.000Z");
    reopened.unsettled_at = Some(at("2026-03-09T12:00:00.000Z"));
    let sorted = sort_active_threads_by_order_key(
        &[
            row(arranged_first),
            row(new),
            row(arranged_last),
            row(reopened),
        ],
        None,
        None,
    );
    assert_eq!(
        ids(&sorted),
        ["reopened", "new", "arranged-first", "arranged-last"]
    );
}

#[test]
fn active_sort_places_an_arranged_thread_between_unarranged_ones() {
    let mut newer = shell("newer");
    newer.created_at = at("2026-03-09T12:00:00.000Z");
    let mut older = shell("older");
    older.created_at = at("2026-03-09T10:00:00.000Z");
    let mut arranged = shell("arranged");
    arranged.created_at = at("2026-03-01T09:00:00.000Z");
    arranged.active_order_key = pin_order_key_between(
        Some(&active_thread_sort_key(&newer)),
        Some(&active_thread_sort_key(&older)),
    );
    let mut brand_new = shell("brand-new");
    brand_new.created_at = at("2026-03-10T09:00:00.000Z");
    let mut saved = shell("saved");
    saved.created_at = at("2026-03-11T09:00:00.000Z");
    saved.active_order_key = Some("b".to_owned());
    let sorted = sort_active_threads_by_order_key(
        &[
            row(saved),
            row(older),
            row(arranged),
            row(newer),
            row(brand_new),
        ],
        None,
        None,
    );
    assert_eq!(
        ids(&sorted),
        ["brand-new", "newer", "arranged", "older", "saved"]
    );
}
