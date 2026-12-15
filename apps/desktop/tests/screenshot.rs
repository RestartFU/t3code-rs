use std::path::PathBuf;
use std::sync::Arc;

use gpui::{
    point, px, size, AppContext, Bounds, HeadlessAppContext, MouseButton, TestApp, TestAppWindow,
    WindowBounds, WindowOptions,
};
use serde_json::{json, Value};

use t3_desktop::assets::{load_fonts, Assets};
use t3_desktop::model::{
    ConnectionState, Disclosure, EnvironmentInfo, SectionKind, SidebarModel, TimelineEntry,
};
use t3_desktop::theme::Theme;
use t3_desktop::workspace::Workspace;

const NOW: i64 = 1_797_249_600_000;
const MINUTE: i64 = 60_000;

fn now() -> i64 {
    NOW
}

fn iso(ms: i64) -> String {
    t3_auth::iso::format_millis(ms)
}

fn thread(id: &str, title: &str, project: &str, updated: i64, extra: Value) -> Value {
    let mut thread = json!({
        "id": id,
        "projectId": project,
        "title": title,
        "providerInstanceId": "codex",
        "modelSelection": { "instanceId": "codex", "model": "gpt-5.4" },
        "runtimeMode": "full-access",
        "interactionMode": "default",
        "branch": "main",
        "worktreePath": null,
        "activeProviderThreadId": null,
        "lineage": { "rootThreadId": id, "parentThreadId": null, "relationshipToParent": null },
        "forkedFrom": null,
        "createdBy": "user",
        "creationSource": "web",
        "latestRunId": null,
        "activeRunId": null,
        "status": "idle",
        "pendingRuntimeRequest": null,
        "latestVisibleMessage": null,
        "latestUserMessageAt": iso(updated),
        "hasActionableProposedPlan": false,
        "itemCount": 4,
        "visibleItemCount": 4,
        "createdAt": iso(updated - 60 * MINUTE),
        "updatedAt": iso(updated),
        "archivedAt": null,
        "settledOverride": null,
        "settledAt": null,
        "lastVisitedAt": iso(updated),
        "deletedAt": null,
    });
    for (key, value) in extra.as_object().unwrap() {
        thread[key] = value.clone();
    }
    thread
}

fn project(id: &str, title: &str) -> Value {
    json!({
        "id": id,
        "title": title,
        "workspaceRoot": format!("/home/dev/{title}"),
        "defaultModelSelection": null,
        "scripts": [],
        "createdAt": iso(NOW - 10_000 * MINUTE),
        "updatedAt": iso(NOW - 10_000 * MINUTE),
    })
}

fn shell() -> Vec<Value> {
    let threads = vec![
        thread(
            "t-pin",
            "Release checklist for 0.2",
            "p-rs",
            NOW - 120 * MINUTE,
            json!({
                "pinnedAt": iso(NOW - 600 * MINUTE),
                "pinOrderKey": "a0",
                "pullRequests": [{
                    "url": "https://github.com/example/t3code-rs/pull/412",
                    "number": 412,
                    "state": "open",
                    "title": "Release 0.2",
                }],
            }),
        ),
        thread(
            "t-approval",
            "Serve the reconnect handshake in Rust",
            "p-rs",
            NOW - 2 * MINUTE,
            json!({
                "status": "running",
                "latestRunId": "r-1",
                "activeRunId": "r-1",
                "latestRunStartedAt": iso(NOW - 4 * MINUTE),
                "pendingRuntimeRequest": {
                    "id": "req-1",
                    "kind": "command_approval",
                    "createdAt": iso(NOW - 2 * MINUTE),
                },
            }),
        ),
        thread(
            "t-done",
            "Port the sidebar thread list",
            "p-rs",
            NOW - MINUTE,
            json!({
                "status": "completed",
                "latestRunId": "r-2",
                "latestRunStartedAt": iso(NOW - 30 * MINUTE),
                "latestRunCompletedAt": iso(NOW - MINUTE),
                "lastVisitedAt": iso(NOW - 40 * MINUTE),
                "runningSubagentCount": 2,
            }),
        ),
        thread(
            "t-read",
            "Investigate slow git status on large repos",
            "p-up",
            NOW - 5 * MINUTE,
            json!({
                "status": "completed",
                "latestRunId": "r-3",
                "latestRunCompletedAt": iso(NOW - 5 * MINUTE),
                "lastVisitedAt": iso(NOW),
                "issues": [{ "url": "https://github.com/example/upstream/issues/7", "number": 7 }],
            }),
        ),
        thread(
            "t-working",
            "Headless screenshot harness",
            "p-rs",
            NOW - 3 * MINUTE,
            json!({
                "status": "running",
                "latestRunId": "r-4",
                "activeRunId": "r-4",
                "latestRunStartedAt": iso(NOW - 3 * MINUTE),
            }),
        ),
        thread(
            "t-settled-1",
            "Fix DPoP replay markers",
            "p-rs",
            NOW - 1500 * MINUTE,
            json!({ "settledOverride": "settled", "settledAt": iso(NOW - 1440 * MINUTE) }),
        ),
        thread(
            "t-settled-2",
            "Measure reconnect timings",
            "p-rs",
            NOW - 4400 * MINUTE,
            json!({ "settledOverride": "settled", "settledAt": iso(NOW - 4320 * MINUTE) }),
        ),
    ];
    vec![
        json!({
            "kind": "snapshot",
            "snapshot": {
                "schemaVersion": 1,
                "snapshotSequence": 10,
                "projects": [project("p-rs", "t3code-rs"), project("p-up", "upstream")],
                "threads": threads,
                "archivedThreads": [],
            },
        }),
        json!({ "kind": "synchronized", "throughSequence": 10 }),
    ]
}

fn workspace() -> Workspace {
    let mut workspace = Workspace::new(SidebarModel::default());
    workspace.clock = now;
    workspace.connection = ConnectionState::Connected;
    workspace.environment = Some(EnvironmentInfo {
        id: "env-local".into(),
        label: "This Mac".into(),
        machine: Some("laptop".into()),
    });
    workspace.store.begin_subscription(None);
    workspace.store.apply_items(&shell()).unwrap();
    workspace.shelves.toggle(SectionKind::Working);
    workspace.shelves.toggle(SectionKind::Settled);
    workspace.refresh();
    let active = workspace
        .sidebar
        .sections
        .iter()
        .flat_map(|section| section.rows.iter())
        .find(|row| row.title.as_ref() == "Serve the reconnect handshake in Rust")
        .map(|row| row.key.clone());
    workspace.active = active;
    workspace.refresh();
    if let Some(thread) = workspace.thread.as_mut() {
        thread.model_label = "GPT-5.4".into();
        thread.runtime_mode = "full-access".into();
        thread.entries = vec![
            TimelineEntry::user(
                "Answer the websocket ticket and upgrade from Rust while Node is busy.",
                "10:42",
            ),
            TimelineEntry::WorkedFor {
                label: "Worked for 4m 12s".into(),
                toggle: Some((Disclosure::Run("run-1".into()), false)),
            },
            TimelineEntry::Work {
                label: "Ran".into(),
                detail: Some("cargo test --workspace".into()),
                toggle: None,
            },
            TimelineEntry::Work {
                label: String::new().into(),
                detail: Some(format!("/bin/bash -lc \"pwd; git status -sb; {}\"", "warmrack ps | grep lifeboat; ".repeat(12)).into()),
                toggle: None,
            },
            TimelineEntry::assistant(
                "The daemon now issues tickets and accepts the socket itself. During a 15 s stall, the reconnect finished in **511 ms**.\n\n**What changed:**\n- The daemon answers `/ws` tickets itself.\n- Reconnects resume from the last acked frame.\n  1. Shell first\n  2. Then the open thread\n\n> Upstream still owns orchestration.\n\n```rust\nlet ticket = front.issue(session)?;\n```\n\nSee [the PR](https://example.com/pull/1) for details.",
            ),
        ];
    }
    workspace
}

#[test]
fn shell_items_become_sidebar_sections() {
    let workspace = workspace();
    let sections: Vec<(SectionKind, Vec<String>)> = workspace
        .sidebar
        .sections
        .iter()
        .map(|section| {
            (
                section.kind,
                section
                    .rows
                    .iter()
                    .map(|row| row.title.to_string())
                    .collect(),
            )
        })
        .collect();
    println!("{sections:#?}");
    assert_eq!(sections[0].0, SectionKind::Pinned);
    assert_eq!(sections[0].1, ["Release checklist for 0.2"]);
    assert_eq!(sections[1].0, SectionKind::Active);
    assert!(sections[1]
        .1
        .contains(&"Serve the reconnect handshake in Rust".to_owned()));
    assert!(sections
        .iter()
        .any(|(kind, rows)| *kind == SectionKind::Working
            && rows == &["Headless screenshot harness"]));
    let settled = sections
        .iter()
        .find(|(kind, _)| *kind == SectionKind::Settled)
        .unwrap();
    assert_eq!(
        settled.1,
        ["Fix DPoP replay markers", "Measure reconnect timings"]
    );
    let approval = workspace
        .sidebar
        .sections
        .iter()
        .flat_map(|section| section.rows.iter())
        .find(|row| row.title.as_ref() == "Serve the reconnect handshake in Rust")
        .unwrap();
    assert_eq!(approval.status.as_ref().unwrap().label.as_ref(), "Approval");
    assert!(workspace.thread.is_some());
}

fn render(theme: Theme, name: &str) -> PathBuf {
    let text_system =
        Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new_without_system_fonts("Inter"));
    let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(Assets), || {
        gpui_platform::current_headless_renderer()
    });
    cx.update(|cx| {
        load_fonts(cx).unwrap();
        cx.set_global(theme);
    });
    let window = cx
        .open_window(size(px(1100.), px(780.)), |_, cx| {
            cx.new(|cx| {
                let mut workspace = workspace();
                workspace.attach_editor(cx);
                workspace
            })
        })
        .unwrap();
    cx.run_until_parked();
    let image = cx.capture_screenshot(window.into()).unwrap();
    assert_eq!(image.width() * 780, image.height() * 1100);
    let path = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}.png"));
    image.save(&path).unwrap();
    path
}

#[test]
fn workspace_renders() {
    let dark = render(Theme::dark(), "workspace-dark");
    let light = render(Theme::light(), "workspace-light");
    println!("{}\n{}", dark.display(), light.display());
}

fn interactive() -> (TestApp, TestAppWindow<Workspace>) {
    let text_system =
        Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new_without_system_fonts("Inter"));
    let mut app = TestApp::with_text_system_and_assets(text_system, Arc::new(Assets));
    app.update(|cx| {
        load_fonts(cx).unwrap();
        cx.set_global(Theme::dark());
    });
    let window = app.open_window_with_options(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(0.), px(0.)),
                size: size(px(1100.), px(780.)),
            })),
            ..Default::default()
        },
        |_, cx| {
            let mut workspace = workspace();
            workspace.attach_editor(cx);
            workspace
        },
    );
    app.run_until_parked();
    (app, window)
}

#[test]
fn sidebar_toggle_hides_and_restores_the_sidebar() {
    let (app, mut window) = interactive();
    let toggle = point(px(24.), px(26.));
    window.simulate_click(toggle, MouseButton::Left);
    app.run_until_parked();
    assert!(!window.read(|workspace, _| workspace.sidebar_open));
    window.simulate_click(toggle, MouseButton::Left);
    app.run_until_parked();
    assert!(window.read(|workspace, _| workspace.sidebar_open));
}

#[test]
fn clicking_a_sidebar_row_opens_its_thread() {
    let (app, mut window) = interactive();
    let first = window
        .read(|workspace, _| workspace.active.clone())
        .unwrap();
    let mut opened = Vec::new();
    for y in (100..760).step_by(6) {
        window.simulate_click(point(px(128.), px(y as f32)), MouseButton::Left);
        app.run_until_parked();
        let active = window
            .read(|workspace, _| workspace.active.clone())
            .unwrap();
        if active != first && !opened.contains(&active) {
            opened.push(active);
        }
    }
    assert!(opened.len() >= 2, "rows opened: {opened:?}");
}

#[test]
fn the_send_button_submits_the_composer() {
    let (app, mut window) = interactive();
    let editor = window
        .read(|workspace, _| workspace.editor.clone())
        .unwrap();
    let mut sent = false;
    'scan: for y in (560..780).step_by(4) {
        for x in (850..1100).step_by(4) {
            window.update(|_, _, cx| editor.update(cx, |editor, cx| editor.set_text("hello", cx)));
            app.run_until_parked();
            window.simulate_click(point(px(x as f32), px(y as f32)), MouseButton::Left);
            app.run_until_parked();
            if window.read(|_, cx| editor.read(cx).is_empty()) {
                sent = true;
                break 'scan;
            }
        }
    }
    assert!(sent, "no click in the composer's corner sent the message");
}

#[test]
fn clicking_worked_for_expands_the_turn() {
    let (app, mut window) = interactive();
    let mut expanded = false;
    for y in (60..500).step_by(4) {
        window.simulate_click(point(px(700.), px(y as f32)), MouseButton::Left);
        app.run_until_parked();
        if window.read(|workspace, _| workspace.timeline_ui.expanded_run_ids.contains("run-1")) {
            expanded = true;
            break;
        }
    }
    assert!(expanded, "no click on the timeline expanded the turn");
}

#[test]
fn the_new_thread_button_opens_a_draft() {
    let (app, mut window) = interactive();
    window.simulate_click(point(px(233.), px(76.)), MouseButton::Left);
    app.run_until_parked();
    let (draft, title) = window.read(|workspace, _| {
        (
            workspace.draft.clone(),
            workspace.thread.as_ref().map(|thread| thread.title.clone()),
        )
    });
    let draft = draft.expect("no draft after clicking new thread");
    assert!(!draft.project_id.is_empty());
    assert_eq!(title.as_deref(), Some("New thread"));
}
