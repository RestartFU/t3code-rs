mod common;

use common::{project_json, thread_json, with};
use serde_json::{json, Map, Value};
use t3_shell_model::reducer::{
    apply_shell_stream_event, apply_shell_stream_events, apply_thread_patch,
    merge_shell_snapshot_projects,
};
use t3_shell_model::wire::{Location, Project, ShellSnapshot, ShellStreamEvent, ThreadShell};

fn project_with(changes: Value) -> Project {
    Project::decode(&with(project_json(), changes)).unwrap()
}

fn thread(id: &str) -> ThreadShell {
    ThreadShell::decode(&thread_json(id)).unwrap()
}

fn thread_with(id: &str, changes: Value) -> ThreadShell {
    ThreadShell::decode(&with(thread_json(id), changes)).unwrap()
}

fn snapshot(sequence: u64) -> ShellSnapshot {
    ShellSnapshot {
        schema_version: 1,
        snapshot_sequence: sequence,
        ..Default::default()
    }
}

fn identity() -> Value {
    json!({
        "canonicalKey": "github.com/example/repo",
        "locator": {
            "source": "git-remote",
            "remoteName": "origin",
            "remoteUrl": "https://github.com/example/repo.git",
        },
    })
}

fn patch(value: Value) -> Map<String, Value> {
    value.as_object().unwrap().clone()
}

fn update(sequence: u64, thread: ThreadShell, location: Location) -> ShellStreamEvent {
    ShellStreamEvent::ThreadUpdated {
        sequence,
        location,
        thread: Box::new(thread),
    }
}

fn remove(sequence: u64, thread_id: &str) -> ShellStreamEvent {
    ShellStreamEvent::ThreadRemoved {
        sequence,
        location: Location::Active,
        thread_id: thread_id.to_owned(),
    }
}

fn sequential(seed: &ShellSnapshot, events: &[ShellStreamEvent]) -> ShellSnapshot {
    let mut snapshot = seed.clone();
    for event in events {
        apply_shell_stream_event(&mut snapshot, event).unwrap();
    }
    snapshot
}

fn batched(seed: &ShellSnapshot, events: &[ShellStreamEvent]) -> (ShellSnapshot, bool) {
    let mut snapshot = seed.clone();
    let missing = apply_shell_stream_events(&mut snapshot, events).unwrap();
    (snapshot, missing)
}

fn thread_ids(threads: &[ThreadShell]) -> Vec<&str> {
    threads.iter().map(|thread| thread.id.as_str()).collect()
}

#[test]
fn ignores_stale_project_updates_without_mutating_the_snapshot() {
    let seed = ShellSnapshot {
        projects: vec![project_with(json!({}))],
        ..snapshot(4)
    };
    for sequence in [3, 4] {
        let next = sequential(
            &seed,
            &[ShellStreamEvent::ProjectUpdated {
                sequence,
                project: project_with(json!({ "title": "Stale Title" })),
            }],
        );
        assert_eq!(next, seed);
        assert_eq!(next.projects[0].title, "Project");
    }
}

#[test]
fn keeps_prior_repository_identity_when_a_delta_arrives_with_null_identity() {
    let with_identity = sequential(
        &snapshot(0),
        &[ShellStreamEvent::ProjectUpdated {
            sequence: 1,
            project: project_with(json!({ "repositoryIdentity": identity() })),
        }],
    );
    assert_eq!(
        with_identity.projects[0].repository_identity,
        Some(identity())
    );
    let without_identity = sequential(
        &with_identity,
        &[ShellStreamEvent::ProjectUpdated {
            sequence: 2,
            project: project_with(
                json!({ "title": "Still same root", "repositoryIdentity": null }),
            ),
        }],
    );
    assert_eq!(without_identity.projects[0].title, "Still same root");
    assert_eq!(
        without_identity.projects[0].repository_identity,
        Some(identity())
    );
}

#[test]
fn authoritative_lower_sequence_reset_replaces_client_ahead_structural_state() {
    let unchanged =
        project_with(json!({ "id": "project-unchanged", "repositoryIdentity": identity() }));
    let previous = ShellSnapshot {
        projects: vec![
            project_with(json!({ "title": "Client ahead", "repositoryIdentity": identity() })),
            unchanged.clone(),
        ],
        threads: vec![thread_with(
            "thread-v2",
            json!({ "title": "Local-only thread" }),
        )],
        ..snapshot(9)
    };
    let next = merge_shell_snapshot_projects(
        Some(&previous),
        ShellSnapshot {
            projects: vec![
                project_with(json!({ "title": "Server reset", "repositoryIdentity": null })),
                unchanged.clone(),
            ],
            threads: vec![thread_with(
                "thread-v2",
                json!({ "title": "Server thread" }),
            )],
            ..snapshot(3)
        },
        None,
    );
    assert_eq!(next.snapshot_sequence, 3);
    assert_eq!(next.projects[0].title, "Server reset");
    assert_eq!(next.projects[0].repository_identity, Some(identity()));
    assert_eq!(next.projects[1], unchanged);
    assert_eq!(next.threads[0].title, "Server thread");
}

#[test]
fn takes_identity_from_a_lower_sequence_enrichment_without_reverting_live_thread_state() {
    let previous = ShellSnapshot {
        projects: vec![project_with(json!({}))],
        threads: vec![thread_with("thread-v2", json!({ "title": "Newest title" }))],
        ..snapshot(5)
    };
    let next = merge_shell_snapshot_projects(
        Some(&previous),
        ShellSnapshot {
            projects: vec![project_with(json!({ "repositoryIdentity": identity() }))],
            threads: vec![thread_with("thread-v2", json!({ "title": "Stale title" }))],
            ..snapshot(4)
        },
        Some(&["/workspace/project".to_owned()]),
    );
    assert_eq!(next.snapshot_sequence, 5);
    assert_eq!(next.threads[0].title, "Newest title");
    assert_eq!(next.projects[0].repository_identity, Some(identity()));
}

#[test]
fn batches_match_sequential_mixed_deltas_including_remove_reinsert_order_and_stale_events() {
    let a = thread("a");
    let b = thread("b");
    let unchanged = thread("unchanged");
    let archived = thread("archived");
    let old_archive = thread("old-archive");
    let added = thread("new");
    let other_project = project_with(json!({ "id": "other-project" }));
    let seed = ShellSnapshot {
        projects: vec![
            project_with(json!({ "repositoryIdentity": identity() })),
            other_project.clone(),
        ],
        threads: vec![a.clone(), b.clone(), unchanged.clone()],
        archived_threads: vec![archived.clone(), old_archive.clone()],
        ..snapshot(4)
    };
    let events = vec![
        update(
            5,
            thread_with("b", json!({ "title": "Renamed" })),
            Location::Active,
        ),
        remove(5, "a"),
        remove(6, "a"),
        update(7, a.clone(), Location::Active),
        update(8, b.clone(), Location::Archive),
        update(9, archived.clone(), Location::Active),
        update(10, old_archive.clone(), Location::Archive),
        update(11, added.clone(), Location::Active),
        remove(12, "missing"),
        remove(11, "new"),
        remove(13, "new"),
        update(14, added.clone(), Location::Active),
        update(15, archived.clone(), Location::Active),
        ShellStreamEvent::ProjectUpdated {
            sequence: 16,
            project: project_with(json!({ "title": "Updated" })),
        },
        ShellStreamEvent::ProjectUpdated {
            sequence: 17,
            project: project_with(json!({ "workspaceRoot": "/moved" })),
        },
        ShellStreamEvent::ProjectRemoved {
            sequence: 18,
            project_id: "project-v2".to_owned(),
        },
        ShellStreamEvent::ProjectUpdated {
            sequence: 19,
            project: project_with(json!({})),
        },
    ];
    let expected = sequential(&seed, &events);
    let (next, missing) = batched(&seed, &events);
    assert!(!missing);
    assert_eq!(next, expected);
    assert_eq!(
        thread_ids(&next.threads),
        ["unchanged", "a", "archived", "new"]
    );
    assert_eq!(next.projects[0], other_project);
    assert!(next.archived_threads.is_empty());
    assert_eq!(thread_ids(&seed.threads), ["a", "b", "unchanged"]);
    assert_eq!(
        batched(&seed, &events[..14]).0.projects[0].repository_identity,
        Some(identity())
    );
    assert_eq!(
        batched(&seed, &events[..15]).0.projects[0].repository_identity,
        None
    );
}

#[test]
fn equal_rows_keep_their_collections_and_stale_deltas_are_rejected() {
    let a = thread("a");
    let b = thread("b");
    let seed = ShellSnapshot {
        threads: vec![a.clone(), b.clone()],
        ..snapshot(4)
    };
    let events = [
        update(5, a.clone(), Location::Active),
        update(6, b.clone(), Location::Active),
    ];
    let (next, _) = batched(&seed, &events);
    assert_eq!(next, sequential(&seed, &events));
    assert_eq!(next.threads, seed.threads);
    assert_eq!(next.snapshot_sequence, 6);
    assert_eq!(
        batched(&seed, &[remove(3, "a"), update(4, b, Location::Active)]).0,
        seed
    );
    assert_eq!(batched(&seed, &[]).0, seed);
}

#[test]
fn handles_cursor_heartbeats_and_sparse_patches_preserving_untouched_fields() {
    let later = "2026-06-20T00:00:05.000Z";
    let tracked = thread_with(
        "a",
        json!({ "pendingBackgroundTasks": [], "providerInstanceHistory": ["codex"] }),
    );
    let b = thread("b");
    let seed = ShellSnapshot {
        threads: vec![tracked.clone(), b.clone()],
        archived_threads: vec![thread("archived")],
        ..snapshot(4)
    };

    let after_cursor = sequential(&seed, &[ShellStreamEvent::Cursor { sequence: 5 }]);
    assert_eq!(after_cursor.snapshot_sequence, 5);
    assert_eq!(after_cursor.threads, seed.threads);
    assert_eq!(
        sequential(&after_cursor, &[ShellStreamEvent::Cursor { sequence: 5 }]),
        after_cursor
    );

    let noop = apply_thread_patch(
        &tracked,
        &patch(json!({ "title": "Thread", "itemCount": 0 })),
    )
    .unwrap();
    assert!(noop.is_none());

    let with_subagents = apply_thread_patch(&tracked, &patch(json!({ "runningSubagentCount": 2 })))
        .unwrap()
        .unwrap();
    assert_eq!(with_subagents.running_subagent_count, Some(2));
    assert!(apply_thread_patch(
        &with_subagents,
        &patch(json!({ "runningSubagentCount": 2 }))
    )
    .unwrap()
    .is_none());
    let zero = apply_thread_patch(
        &with_subagents,
        &patch(json!({ "runningSubagentCount": 0 })),
    )
    .unwrap()
    .unwrap();
    assert_eq!(zero.running_subagent_count, Some(0));

    let mixed = [
        ShellStreamEvent::Cursor { sequence: 6 },
        ShellStreamEvent::ThreadPatched {
            sequence: 7,
            location: Location::Active,
            thread_id: "a".to_owned(),
            patch: patch(json!({
                "itemCount": 3,
                "visibleItemCount": 3,
                "lastVisitedAt": later,
                "updatedAt": later,
            })),
        },
        ShellStreamEvent::ThreadPatched {
            sequence: 8,
            location: Location::Active,
            thread_id: "a".to_owned(),
            patch: patch(json!({ "itemCount": 3 })),
        },
        ShellStreamEvent::ThreadPatched {
            sequence: 9,
            location: Location::Archive,
            thread_id: "b".to_owned(),
            patch: patch(json!({ "archivedAt": later })),
        },
    ];
    let (next, missing) = batched(&seed, &mixed);
    assert!(!missing);
    assert_eq!(next, sequential(&seed, &mixed));
    assert_eq!(next.snapshot_sequence, 9);
    assert_eq!(next.threads.len(), 1);
    assert_eq!(next.threads[0].item_count, 3);
    assert_eq!(next.threads[0].visible_item_count, 3);
    assert_eq!(
        next.threads[0].last_visited_at,
        Some(t3_shell_model::iso::parse(later))
    );
    assert_eq!(next.threads[0].provider_instance_history, ["codex"]);
}

#[test]
fn flags_missing_active_patch_targets_without_advancing_past_them() {
    let a = thread("a");
    let seed = ShellSnapshot {
        threads: vec![a.clone()],
        ..snapshot(4)
    };
    let missing_patch = |sequence: u64, title: &str| ShellStreamEvent::ThreadPatched {
        sequence,
        location: Location::Active,
        thread_id: "missing-thread".to_owned(),
        patch: patch(json!({ "title": title })),
    };

    let (single, missing) = batched(&seed, &[missing_patch(5, "Ghost")]);
    assert!(missing);
    assert_eq!(single, seed);

    let (stale, missing) = batched(&seed, &[missing_patch(4, "Stale")]);
    assert!(!missing);
    assert_eq!(stale, seed);

    let (multi, missing) = batched(
        &seed,
        &[
            update(
                5,
                thread_with("a", json!({ "title": "Applied before gap" })),
                Location::Active,
            ),
            missing_patch(6, "Missing"),
            ShellStreamEvent::Cursor { sequence: 7 },
        ],
    );
    assert!(missing);
    assert_eq!(multi.snapshot_sequence, 5);
    assert_eq!(multi.threads[0].title, "Applied before gap");
}
