mod common;

use std::collections::HashSet;
use std::sync::Arc;

use common::{at, decode_thread, shell, thread_json, with, without, NOW};
use serde_json::{json, Value};
use t3_shell_model::models::{
    present_thread_shell, ConnectionPhase, EnvironmentThreadShell, PendingSubagentRequest,
};
use t3_shell_model::thread_inbox::is_thread_working;
use t3_shell_model::thread_list::{
    filter_visible_thread_list_threads, FilterVisibleThreadListOptions,
};
use t3_shell_model::thread_settled::{can_snooze, effective_snoozed};
use t3_shell_model::thread_shell::{
    child_thread_inputs_title, EnvironmentShellInput, ThreadShells,
};
use t3_shell_model::thread_sort::Row;
use t3_shell_model::thread_status::{resolve_thread_list_status, ThreadListStatus};
use t3_shell_model::wire::{Handoff, HandoffState, RunStatus, ThreadShell};

const LOCAL: &str = "environment-v2";
const REMOTE: &str = "remote-environment-v2";
const ROOT: &str = "thread-v2";

struct Env {
    id: &'static str,
    threads: Vec<ThreadShell>,
    phase: ConnectionPhase,
    groups: bool,
}

fn env(id: &'static str, threads: &[Value]) -> Env {
    Env {
        id,
        threads: threads.iter().map(decode_thread).collect(),
        phase: ConnectionPhase::Connected,
        groups: true,
    }
}

fn default_env(id: &'static str) -> Env {
    env(id, &[thread_json(ROOT)])
}

fn build(envs: &[Env]) -> ThreadShells {
    let inputs: Vec<EnvironmentShellInput<'_>> = envs
        .iter()
        .map(|env| EnvironmentShellInput {
            environment_id: env.id,
            threads: &env.threads,
            connection_phase: Some(env.phase),
            thread_groups_enabled: env.groups,
        })
        .collect();
    ThreadShells::build(&inputs)
}

fn local(threads: &[Value]) -> ThreadShells {
    build(&[env(LOCAL, threads)])
}

fn ids(rows: &[Row]) -> Vec<String> {
    rows.iter().map(|row| row.id.clone()).collect()
}

fn scoped_ids(rows: &[Row]) -> Vec<String> {
    rows.iter()
        .map(|row| format!("{}/{}", row.environment_id, row.id))
        .collect()
}

fn lineage(parent: &str, relationship: &str) -> Value {
    json!({ "rootThreadId": ROOT, "parentThreadId": parent, "relationshipToParent": relationship })
}

fn request(id: &str, kind: &str) -> Value {
    json!({ "id": id, "kind": kind, "createdAt": NOW })
}

fn parent_request(shells: &ThreadShells) -> Option<PendingSubagentRequest> {
    shells
        .thread_shell(LOCAL, ROOT)
        .and_then(|parent| parent.pending_subagent_request)
}

fn present(value: Value) -> EnvironmentThreadShell {
    present_thread_shell(LOCAL, &Arc::new(decode_thread(&value)), None)
}

fn none() -> HashSet<String> {
    HashSet::new()
}

#[test]
fn reads_a_machines_threads_as_ungrouped_while_its_thread_groups_setting_is_off() {
    let grouped = with(
        thread_json(ROOT),
        json!({ "group": { "id": "launch", "name": "Launch week" } }),
    );
    let groups = |remote_groups: bool| {
        let mut remote = env(REMOTE, std::slice::from_ref(&grouped));
        remote.groups = remote_groups;
        let shells = build(&[env(LOCAL, std::slice::from_ref(&grouped)), remote]);
        let listed: Vec<Option<String>> = shells
            .thread_shells()
            .iter()
            .map(|thread| thread.group.as_ref().map(|group| group.name.clone()))
            .collect();
        let point = shells.thread_shell(REMOTE, ROOT).unwrap().group.clone();
        (listed, point)
    };
    let launch = Some("Launch week".to_owned());
    assert_eq!(groups(false), (vec![launch.clone(), None], None));
    assert_eq!(groups(true).0, vec![launch.clone(), launch]);
}

#[test]
fn hides_a_moved_threads_copy_only_once_its_continuation_is_known_to_be_gone() {
    let copy = with(
        thread_json("thread-left-behind"),
        json!({
            "handoff": {
                "state": "departed",
                "handoffId": "handoff-1",
                "environmentId": REMOTE,
                "label": "There",
                "threadId": "thread-continues",
            },
        }),
    );
    let continuation = thread_json("thread-continues");
    let listed = |shells: &ThreadShells, gone: bool| {
        let moved = shells.moved_copy_keys(&|_, _| gone);
        let visible = ids(&shells.visible_thread_shells(&none(), &moved));
        let navigation = ids(&shells.navigation_thread_shells(&none(), &moved));
        (visible, navigation)
    };

    let both = build(&[
        env(LOCAL, std::slice::from_ref(&copy)),
        env(REMOTE, std::slice::from_ref(&continuation)),
    ]);
    assert_eq!(
        listed(&both, true),
        (
            vec![
                "thread-left-behind".to_owned(),
                "thread-continues".to_owned()
            ],
            vec!["thread-continues".to_owned()]
        )
    );

    let removed = build(&[env(LOCAL, std::slice::from_ref(&copy)), env(REMOTE, &[])]);
    assert_eq!(listed(&removed, true), (vec![], vec![]));
    assert_eq!(ids(&removed.thread_shells()), ["thread-left-behind"]);

    let unknown = vec!["thread-left-behind".to_owned()];
    assert_eq!(listed(&removed, false), (unknown.clone(), unknown.clone()));

    let switched_off = build(&[env(LOCAL, std::slice::from_ref(&copy))]);
    assert_eq!(listed(&switched_off, true), (unknown.clone(), unknown));
}

#[test]
fn follows_connection_loss_and_recovery_without_changing_runtime() {
    let raw = with(
        thread_json(ROOT),
        json!({
            "status": "running",
            "activeRunId": "run-disconnected",
            "latestRunId": "run-disconnected",
            "pinnedAt": NOW,
        }),
    );
    let idle = thread_json("idle");
    let baseline = local(&[raw.clone(), idle.clone()])
        .thread_shell(LOCAL, ROOT)
        .unwrap();
    for phase in [
        ConnectionPhase::Reconnecting,
        ConnectionPhase::Error,
        ConnectionPhase::Offline,
        ConnectionPhase::Connecting,
        ConnectionPhase::Connected,
    ] {
        let mut here = env(LOCAL, &[raw.clone(), idle.clone()]);
        here.phase = phase;
        let shells = build(&[here, default_env(REMOTE)]);
        let mut reads: Vec<Row> = vec![shells.thread_shell(LOCAL, ROOT).unwrap()];
        reads.extend(shells.thread_shells());
        reads.extend(shells.visible_thread_shells(&none(), &none()));
        reads.extend(shells.navigation_thread_shells(&none(), &none()));
        reads.extend(
            shells.thread_shells_for_projects(&[(LOCAL.to_owned(), "project-v2".to_owned())]),
        );
        reads.retain(|thread| thread.environment_id == LOCAL && thread.id == ROOT);
        assert_eq!(reads.len(), 5);
        for thread in &reads {
            assert_eq!(thread.connection_phase, Some(phase));
            assert_eq!(thread.pinned_at, Some(at(NOW)));
            assert_eq!(thread.runtime, baseline.runtime);
        }
        assert_eq!(
            shells.thread_shell(REMOTE, ROOT).unwrap().connection_phase,
            None
        );
        assert_eq!(
            shells.thread_shell(LOCAL, "idle").unwrap().connection_phase,
            None
        );
    }
}

#[test]
fn lists_whole_families_and_keeps_only_the_parent_and_forks_in_navigation() {
    let root = thread_json(ROOT);
    let child = with(
        thread_json("child"),
        json!({ "lineage": lineage(ROOT, "subagent") }),
    );
    let fork = with(
        thread_json("fork"),
        json!({ "lineage": lineage(ROOT, "fork") }),
    );
    let shells = local(&[root.clone(), child, fork]);
    assert_eq!(ids(&shells.thread_shells()), [ROOT, "child", "fork"]);
    assert_eq!(
        ids(&shells.navigation_thread_shells(&none(), &none())),
        [ROOT, "fork"]
    );
    assert_eq!(ids(&local(&[root]).thread_shells()), [ROOT]);
}

fn running(value: Value) -> Value {
    with(
        value,
        json!({ "status": "running", "activityRunStatus": "running" }),
    )
}

fn subagent(id: &str, parent: &str) -> Value {
    with(
        running(thread_json(id)),
        json!({ "creationSource": "mcp", "lineage": lineage(parent, "subagent") }),
    )
}

#[test]
fn flags_a_live_subagent_question_once_its_coordinator_stops_without_answering() {
    let root = running(thread_json(ROOT));
    let child = with(
        subagent("child", ROOT),
        json!({ "pendingRuntimeRequest": request("question", "user_input") }),
    );
    let shells = local(&[root.clone(), child.clone()]);
    assert_eq!(ids(&shells.child_thread_inputs(LOCAL, ROOT)), ["child"]);
    assert_eq!(parent_request(&shells), None);

    let request_with = |coordinator: Value| {
        let idle_root = with(
            with(root.clone(), json!({ "activityRunStatus": null })),
            coordinator,
        );
        parent_request(&local(&[idle_root, child.clone()]))
    };
    let before = "2026-06-19T23:00:00.000Z";
    assert_eq!(
        request_with(json!({ "status": "completed", "latestRunRequestedAt": before })),
        None
    );
    assert_eq!(
        request_with(json!({ "status": "queued", "latestRunRequestedAt": NOW })),
        None
    );
    assert_eq!(
        request_with(json!({ "status": "completed", "latestRunRequestedAt": NOW })),
        Some(PendingSubagentRequest::UserInput)
    );
    assert_eq!(
        request_with(json!({
            "status": "interrupted",
            "latestRunRequestedAt": before,
            "latestRunCompletedAt": NOW,
        })),
        Some(PendingSubagentRequest::UserInput)
    );

    let inputs =
        |child: Value| ids(&local(&[root.clone(), child]).child_thread_inputs(LOCAL, ROOT));
    assert_eq!(
        inputs(with(child.clone(), json!({ "status": "queued" }))),
        ["child"]
    );
    assert!(inputs(with(
        child.clone(),
        json!({ "status": "completed", "activityRunStatus": null })
    ))
    .is_empty());
    assert!(inputs(with(
        without(child.clone(), "activityRunStatus"),
        json!({ "status": "completed" })
    ))
    .is_empty());
    assert_eq!(inputs(child), ["child"]);
}

#[test]
fn flags_the_parent_while_a_subagent_waits_on_a_user_only_card_even_after_its_run_ends() {
    let root = thread_json(ROOT);
    let child = with(
        subagent("child", ROOT),
        json!({
            "pendingRuntimeRequest": {
                "id": "secret-card",
                "kind": "user_input",
                "createdAt": NOW,
                "blocking": true,
                "userOnly": true,
            },
        }),
    );
    assert_eq!(
        parent_request(&local(&[root.clone(), child.clone()])),
        Some(PendingSubagentRequest::UserInput)
    );
    let finished = with(
        child,
        json!({ "status": "completed", "activityRunStatus": null }),
    );
    assert_eq!(
        parent_request(&local(&[root, finished])),
        Some(PendingSubagentRequest::UserInput)
    );
}

#[test]
fn rolls_a_side_chats_questions_and_approvals_up_to_its_parent_row() {
    let root = thread_json(ROOT);
    let side_chat = with(
        running(thread_json("side-chat")),
        json!({
            "latestRunId": "side-chat-run",
            "lineage": {
                "rootThreadId": ROOT,
                "parentThreadId": ROOT,
                "relationshipToParent": "fork",
                "sideChat": true,
            },
        }),
    );
    let with_request = |kind: &str, blocking: Option<bool>| {
        let mut pending = request("ask", kind);
        if let Some(blocking) = blocking {
            pending["blocking"] = json!(blocking);
        }
        local(&[
            root.clone(),
            with(
                side_chat.clone(),
                json!({ "pendingRuntimeRequest": pending }),
            ),
        ])
    };

    let shells = with_request("user_input", None);
    assert_eq!(
        parent_request(&shells),
        Some(PendingSubagentRequest::UserInput)
    );
    assert_eq!(
        child_thread_inputs_title(&shells.child_thread_inputs(LOCAL, ROOT)),
        "Side chat needs input"
    );
    assert_eq!(
        ids(&shells.navigation_thread_shells(&none(), &none())),
        [ROOT]
    );

    assert_eq!(
        parent_request(&with_request("user_input", Some(false))),
        Some(PendingSubagentRequest::UserInput)
    );

    let shells = with_request("command", None);
    assert_eq!(
        parent_request(&shells),
        Some(PendingSubagentRequest::Approval)
    );
    assert_eq!(
        child_thread_inputs_title(&shells.child_thread_inputs(LOCAL, ROOT)),
        "Side chat needs approval"
    );

    let helper = with(
        side_chat.clone(),
        json!({
            "id": "side-chat-helper",
            "creationSource": "mcp",
            "lineage": {
                "rootThreadId": ROOT,
                "parentThreadId": "side-chat",
                "relationshipToParent": "subagent",
                "sideChat": false,
            },
            "pendingRuntimeRequest": request("ask", "command"),
        }),
    );
    let shells = local(&[root.clone(), side_chat.clone(), helper]);
    assert_eq!(
        parent_request(&shells),
        Some(PendingSubagentRequest::Approval)
    );
    let side_chats: Vec<(String, Option<PendingSubagentRequest>)> = shells
        .side_chats(LOCAL, ROOT)
        .iter()
        .map(|thread| (thread.id.clone(), thread.pending_subagent_request))
        .collect();
    assert_eq!(
        side_chats,
        [(
            "side-chat".to_owned(),
            Some(PendingSubagentRequest::Approval)
        )]
    );

    let shells = local(&[root, side_chat]);
    assert_eq!(parent_request(&shells), None);
    let side_chats: Vec<Option<PendingSubagentRequest>> = shells
        .side_chats(LOCAL, ROOT)
        .iter()
        .map(|thread| thread.pending_subagent_request)
        .collect();
    assert_eq!(side_chats, [None]);
    assert!(shells.child_thread_inputs(LOCAL, ROOT).is_empty());
}

#[test]
fn shows_a_provider_native_subagent_working_while_its_runless_work_is_active() {
    let child = |activity: Value| {
        present(with(
            thread_json(ROOT),
            json!({
                "lineage": {
                    "parentThreadId": "thread:native-parent",
                    "relationshipToParent": "subagent",
                    "rootThreadId": "thread:native-parent",
                },
                "creationSource": "provider",
                "latestRunId": null,
                "activeRunId": null,
                "status": "idle",
                "activityRunStatus": activity,
            }),
        ))
    };
    let working = child(json!("running"));
    assert_eq!(
        working.runtime.as_ref().map(|runtime| runtime.status),
        Some(RunStatus::Running)
    );
    assert!(is_thread_working(&working));
    assert_eq!(
        resolve_thread_list_status(&working),
        ThreadListStatus::Working
    );
    let done = child(Value::Null);
    assert!(done.runtime.is_none());
    assert_eq!(resolve_thread_list_status(&done), ThreadListStatus::Ready);
}

#[test]
fn asks_for_input_while_the_agent_waits_on_work_only_the_user_can_finish() {
    let waiting = |needs_user_action: bool| {
        let mut login = json!({ "taskId": "login", "kind": "command", "awaited": true });
        if needs_user_action {
            login["needsUserAction"] = json!(true);
        }
        present(with(
            thread_json(ROOT),
            json!({
                "status": "completed",
                "pendingBackgroundTasks": [login, { "taskId": "dev", "kind": "command" }],
            }),
        ))
    };
    let plain = waiting(false);
    assert!(is_thread_working(&plain));
    assert_eq!(
        resolve_thread_list_status(&plain),
        ThreadListStatus::Waiting
    );
    let login = waiting(true);
    assert!(!is_thread_working(&login));
    assert_eq!(resolve_thread_list_status(&login), ThreadListStatus::Input);

    let now = at("2026-12-07T12:00:00.000Z");
    let snoozed = |marks: &[&str], question_at: Option<&str>| {
        let tasks: Vec<Value> = marks
            .iter()
            .enumerate()
            .map(|(index, mark)| {
                json!({
                    "taskId": format!("login-{index}"),
                    "kind": "command",
                    "awaited": true,
                    "needsUserAction": true,
                    "needsUserActionAt": mark,
                })
            })
            .collect();
        let question = match question_at {
            None => Value::Null,
            Some(created_at) => json!({
                "kind": "user_input",
                "id": "question",
                "blocking": false,
                "createdAt": created_at,
            }),
        };
        EnvironmentThreadShell {
            snoozed_at: Some(at("2026-12-07T11:00:00.000Z")),
            snoozed_until: Some(at("2026-12-07T13:00:00.000Z")),
            ..present(with(
                thread_json(ROOT),
                json!({
                    "status": "completed",
                    "latestRunId": "build-run",
                    "latestRunCompletedAt": "2026-12-07T11:30:00.000Z",
                    "updatedAt": "2026-12-07T12:00:00.000Z",
                    "pendingRuntimeRequest": question,
                    "pendingBackgroundTasks": tasks,
                }),
            ))
        }
    };
    assert!(can_snooze(
        &snoozed(&["2026-12-07T10:00:00.000Z"], None),
        now
    ));
    assert!(effective_snoozed(
        &snoozed(&["2026-12-07T10:00:00.000Z"], None),
        now
    ));
    assert!(!effective_snoozed(
        &snoozed(
            &["2026-12-07T10:00:00.000Z", "2026-12-07T11:45:00.000Z"],
            None
        ),
        now
    ));
    assert!(!effective_snoozed(
        &snoozed(
            &["2026-12-07T11:45:00.000Z"],
            Some("2026-12-07T10:00:00.000Z")
        ),
        now
    ));
}

#[test]
fn brings_a_parent_back_from_working_while_a_hidden_child_waits_on_the_user_to_act() {
    let child = with(
        thread_json("deploy"),
        json!({
            "creationSource": "mcp",
            "status": "completed",
            "latestRunId": "deploy-run",
            "lineage": lineage(ROOT, "subagent"),
        }),
    );
    let root = with(
        thread_json(ROOT),
        json!({
            "latestRunId": "root-run",
            "status": "completed",
            "pendingBackgroundTasks": [
                { "taskId": "deploy", "kind": "subagent", "childThreadId": "deploy" },
            ],
        }),
    );
    let login = json!([
        { "taskId": "login", "kind": "command", "awaited": true, "needsUserAction": true },
    ]);
    let shells = local(&[
        root.clone(),
        with(child.clone(), json!({ "pendingBackgroundTasks": login })),
    ]);
    let parent = shells.thread_shell(LOCAL, ROOT).unwrap();
    assert_eq!(
        parent.pending_subagent_request,
        Some(PendingSubagentRequest::UserInput)
    );
    assert_eq!(resolve_thread_list_status(&parent), ThreadListStatus::Input);
    assert_eq!(ids(&shells.child_thread_inputs(LOCAL, ROOT)), ["deploy"]);

    let shells = local(&[root, child]);
    let parent = shells.thread_shell(LOCAL, ROOT).unwrap();
    assert_eq!(parent.pending_subagent_request, None);
    assert!(is_thread_working(&parent));
}

#[test]
fn brings_a_parent_back_from_working_while_a_nested_subagent_waits_for_approval() {
    let child = subagent("review", ROOT);
    let grandchild = subagent("review-helper", "review");
    let root = with(
        thread_json(ROOT),
        json!({
            "latestRunId": "root-run",
            "status": "completed",
            "pendingBackgroundTasks": [
                { "taskId": "review", "kind": "subagent", "childThreadId": "review" },
            ],
        }),
    );
    let approval = request("cat-file", "command");
    let parent = |threads: &[Value]| local(threads).thread_shell(LOCAL, ROOT).unwrap();
    assert!(is_thread_working(&parent(&[
        root.clone(),
        child.clone(),
        grandchild.clone()
    ])));

    let asking = [
        root.clone(),
        child.clone(),
        with(
            grandchild.clone(),
            json!({ "pendingRuntimeRequest": approval }),
        ),
    ];
    let flagged = parent(&asking);
    assert_eq!(
        flagged.pending_subagent_request,
        Some(PendingSubagentRequest::Approval)
    );
    assert!(!is_thread_working(&flagged));
    let inputs = local(&asking).child_thread_inputs(LOCAL, ROOT);
    assert_eq!(ids(&inputs), ["review-helper"]);
    assert_eq!(
        child_thread_inputs_title(&inputs),
        "Subagent needs approval"
    );

    let question = with(
        grandchild.clone(),
        json!({ "pendingRuntimeRequest": request("cat-file", "user_input") }),
    );
    assert_eq!(
        parent(&[root.clone(), child.clone(), question.clone()]).pending_subagent_request,
        None
    );
    let reviewed = with(
        child.clone(),
        json!({ "status": "completed", "latestRunRequestedAt": NOW, "activityRunStatus": null }),
    );
    assert_eq!(
        parent(&[root.clone(), reviewed, question]).pending_subagent_request,
        Some(PendingSubagentRequest::UserInput)
    );

    let settled = parent(&[root, child, grandchild]);
    assert_eq!(settled.pending_subagent_request, None);
    assert!(is_thread_working(&settled));
}

#[test]
fn lists_a_task_a_linked_environment_runs_for_a_listed_thread_under_that_thread() {
    let parent = thread_json(ROOT);
    let task = with(
        running(thread_json("remote-task")),
        json!({
            "creationSource": "mcp",
            "delegatedFrom": { "environmentId": LOCAL, "threadId": ROOT, "title": "Thread" },
        }),
    );
    let helper = with(
        without(task.clone(), "delegatedFrom"),
        json!({ "id": "remote-helper", "lineage": lineage("remote-task", "subagent") }),
    );
    let approval = request("cat-file", "command");
    let question = request("cat-file", "user_input");
    let pair = |here: &[Value], there: &[Value]| build(&[env(LOCAL, here), env(REMOTE, there)]);
    let listed =
        |shells: &ThreadShells| scoped_ids(&shells.navigation_thread_shells(&none(), &none()));

    let shells = pair(
        std::slice::from_ref(&parent),
        &[task.clone(), helper.clone()],
    );
    assert_eq!(listed(&shells), [format!("{LOCAL}/{ROOT}")]);

    let shells = pair(
        std::slice::from_ref(&parent),
        &[
            task.clone(),
            with(helper.clone(), json!({ "pendingRuntimeRequest": approval })),
        ],
    );
    assert_eq!(
        parent_request(&shells),
        Some(PendingSubagentRequest::Approval)
    );
    assert_eq!(
        scoped_ids(&shells.child_thread_inputs(LOCAL, ROOT)),
        [format!("{REMOTE}/remote-helper")]
    );

    let shells = pair(
        std::slice::from_ref(&parent),
        &[
            task.clone(),
            with(helper.clone(), json!({ "pendingRuntimeRequest": question })),
        ],
    );
    assert_eq!(parent_request(&shells), None);
    assert_eq!(
        ids(&shells.child_thread_inputs(LOCAL, ROOT)),
        ["remote-helper"]
    );

    let secret = with(question.clone(), json!({ "userOnly": true }));
    let shells = pair(
        std::slice::from_ref(&parent),
        &[
            task.clone(),
            with(helper.clone(), json!({ "pendingRuntimeRequest": secret })),
        ],
    );
    assert_eq!(
        parent_request(&shells),
        Some(PendingSubagentRequest::UserInput)
    );

    let shells = pair(
        &[running(parent.clone())],
        &[
            with(
                task.clone(),
                json!({
                    "status": "completed",
                    "activityRunStatus": null,
                    "latestRunRequestedAt": NOW,
                    "pendingBackgroundTasks": [
                        { "taskId": "login", "kind": "command", "awaited": true, "needsUserAction": true },
                    ],
                }),
            ),
            with(helper.clone(), json!({ "pendingRuntimeRequest": question })),
        ],
    );
    assert_eq!(
        parent_request(&shells),
        Some(PendingSubagentRequest::UserInput)
    );

    let there = [task.clone(), helper];
    let task_alone = [format!("{REMOTE}/remote-task")];
    assert_eq!(listed(&pair(&[], &there)), task_alone);
    assert_eq!(
        listed(&pair(
            &[with(parent.clone(), json!({ "archivedAt": NOW }))],
            &there
        )),
        task_alone
    );
    assert_eq!(
        listed(&pair(std::slice::from_ref(&parent), &there)),
        [format!("{LOCAL}/{ROOT}")]
    );
    assert_eq!(listed(&build(&[env(REMOTE, &there)])), task_alone);
}

#[test]
fn leaves_switched_off_environments_out_of_navigation_until_restored() {
    let environments = |shells: ThreadShells| {
        shells
            .navigation_thread_shells(&none(), &none())
            .iter()
            .map(|thread| thread.environment_id.clone())
            .collect::<HashSet<_>>()
    };
    let both = HashSet::from([LOCAL.to_owned(), REMOTE.to_owned()]);
    assert_eq!(
        environments(build(&[default_env(LOCAL), default_env(REMOTE)])),
        both
    );
    assert_eq!(
        environments(build(&[default_env(LOCAL)])),
        HashSet::from([LOCAL.to_owned()])
    );
    assert_eq!(
        environments(build(&[default_env(LOCAL), default_env(REMOTE)])),
        both
    );
}

#[test]
fn keeps_project_memberships_and_the_same_thread_separate_per_environment() {
    let other = with(
        thread_json("other-thread"),
        json!({ "projectId": "other-project" }),
    );
    let refs = [
        (REMOTE.to_owned(), "project-v2".to_owned()),
        (LOCAL.to_owned(), "project-v2".to_owned()),
    ];
    let shells = build(&[
        env(LOCAL, &[thread_json(ROOT), other.clone()]),
        default_env(REMOTE),
    ]);
    let before = shells.thread_shells_for_projects(&refs);
    assert_eq!(before.len(), 2);
    let environments: Vec<&str> = before
        .iter()
        .map(|thread| thread.environment_id.as_str())
        .collect();
    assert_eq!(environments, [REMOTE, LOCAL]);

    let moved = with(thread_json(ROOT), json!({ "projectId": "other-project" }));
    let shells = build(&[
        env(LOCAL, &[moved.clone(), other.clone()]),
        default_env(REMOTE),
    ]);
    assert_eq!(
        scoped_ids(&shells.thread_shells_for_projects(&refs)),
        [format!("{REMOTE}/{ROOT}")]
    );
    let shells = build(&[env(LOCAL, &[moved, other]), env(REMOTE, &[])]);
    assert!(shells.thread_shells_for_projects(&refs).is_empty());
}

#[test]
fn lists_a_moved_thread_once_where_it_continues() {
    let thread = |environment: &str, id: &str| -> EnvironmentThreadShell {
        EnvironmentThreadShell {
            environment_id: environment.to_owned(),
            project_id: "project".to_owned(),
            ..shell(id)
        }
    };
    let departed = |to: &str| Handoff {
        state: HandoffState::Departed,
        environment_id: "environment-there".to_owned(),
        thread_id: Some(to.to_owned()),
        label: "There".to_owned(),
        raw: Value::Null,
    };
    let visible = |rows: Vec<EnvironmentThreadShell>| {
        let rows: Vec<Row> = rows.into_iter().map(Arc::new).collect();
        ids(&filter_visible_thread_list_threads(
            &rows,
            FilterVisibleThreadListOptions::default(),
        ))
    };
    assert_eq!(
        visible(vec![
            EnvironmentThreadShell {
                handoff: Some(departed("thread-continues")),
                ..thread("environment-here", "thread-left-behind")
            },
            thread("environment-there", "thread-continues"),
        ]),
        ["thread-continues"]
    );
    assert_eq!(
        visible(vec![
            EnvironmentThreadShell {
                handoff: Some(departed("thread-archived-there")),
                ..thread("environment-here", "thread-left")
            },
            EnvironmentThreadShell {
                archived_at: Some(at("2026-01-01")),
                ..thread("environment-there", "thread-archived-there")
            },
        ]),
        ["thread-left"]
    );
}

#[test]
fn running_subagent_count_follows_live_counts_and_falls_back_for_older_servers() {
    let active = with(
        running(thread_json(ROOT)),
        json!({
            "latestRunId": "run-streaming",
            "activeRunId": "run-streaming",
            "itemCount": 1,
            "visibleItemCount": 1,
            "pendingBackgroundTasks": [],
        }),
    );
    let count = |value: Value| {
        local(&[value])
            .thread_shell(LOCAL, ROOT)
            .unwrap()
            .running_subagent_count
    };
    assert_eq!(count(active.clone()), 0);
    assert_eq!(
        count(with(active.clone(), json!({ "runningSubagentCount": 3 }))),
        3
    );
    assert_eq!(count(active), 0);

    let legacy = present(with(
        thread_json(ROOT),
        json!({
            "status": "completed",
            "pendingBackgroundTasks": [
                { "taskId": "sub-1", "kind": "subagent" },
                { "taskId": "cmd-1", "kind": "command" },
            ],
        }),
    ));
    assert_eq!(legacy.running_subagent_count, 1);
    let awaiting_delivery = present(with(
        thread_json(ROOT),
        json!({
            "status": "completed",
            "pendingBackgroundTasks": [{ "taskId": "sub-finished", "kind": "subagent" }],
            "runningSubagentCount": 0,
        }),
    ));
    assert_eq!(awaiting_delivery.running_subagent_count, 0);
}
