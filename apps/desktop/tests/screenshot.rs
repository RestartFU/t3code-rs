use std::path::PathBuf;
use std::sync::Arc;

use gpui::{px, size, AppContext, HeadlessAppContext, SharedString};

use t3_desktop::assets::{load_fonts, Assets};
use t3_desktop::model::{
    ConnectionState, SectionKind, SidebarModel, SidebarRow, SidebarSection, StatusKind, StatusPill,
    ThreadView, TimelineEntry,
};
use t3_desktop::theme::Theme;
use t3_desktop::workspace::Workspace;

fn row(key: &str, title: &str, project: &str, time: &str) -> SidebarRow {
    SidebarRow {
        key: key.to_owned().into(),
        title: title.to_owned().into(),
        project_name: project.to_owned().into(),
        environment: Some("This Mac".into()),
        branch: None,
        time: time.to_owned().into(),
        status: None,
        pinned: false,
        recedes: false,
        pull_request: None,
        issues: 0,
        subagents: 0,
        terminals: 0,
    }
}

fn status(kind: StatusKind, label: &str) -> Option<StatusPill> {
    Some(StatusPill {
        kind,
        label: label.to_owned().into(),
    })
}

fn fixture() -> (SidebarModel, ThreadView) {
    let sidebar = SidebarModel {
        sections: vec![
            SidebarSection {
                kind: SectionKind::Pinned,
                rows: vec![SidebarRow {
                    pinned: true,
                    pull_request: Some(412),
                    ..row("pinned-1", "Release checklist for 0.2", "t3code-rs", "2h")
                }],
                total: 1,
                expanded: true,
            },
            SidebarSection {
                kind: SectionKind::Active,
                rows: vec![
                    SidebarRow {
                        status: status(StatusKind::Approval, "Pending Approval"),
                        terminals: 1,
                        ..row(
                            "a-1",
                            "Serve the reconnect handshake in Rust",
                            "t3code-rs",
                            "",
                        )
                    },
                    SidebarRow {
                        status: status(StatusKind::Done, "Done"),
                        subagents: 2,
                        ..row("a-2", "Port the sidebar thread list", "t3code-rs", "")
                    },
                    SidebarRow {
                        recedes: true,
                        issues: 1,
                        ..row(
                            "a-3",
                            "Investigate slow git status on large repos",
                            "upstream",
                            "5m",
                        )
                    },
                ],
                total: 3,
                expanded: true,
            },
            SidebarSection {
                kind: SectionKind::Working,
                rows: vec![SidebarRow {
                    status: status(StatusKind::Working, "Working"),
                    recedes: true,
                    ..row("w-1", "Headless screenshot harness", "t3code-rs", "")
                }],
                total: 1,
                expanded: true,
            },
            SidebarSection {
                kind: SectionKind::Settled,
                rows: vec![
                    row("s-1", "Fix DPoP replay markers", "t3code-rs", "1d"),
                    row("s-2", "Measure reconnect timings", "t3code-rs", "3d"),
                ],
                total: 24,
                expanded: true,
            },
        ],
    };
    let thread = ThreadView {
        project_name: "t3code-rs".into(),
        title: "Serve the reconnect handshake in Rust".into(),
        model_label: "Opus 5.5".into(),
        runtime_mode: "Full access".into(),
        branch: Some("main".into()),
        entries: vec![
            TimelineEntry::User {
                text: "Answer the websocket ticket and upgrade from Rust while Node is busy.".into(),
                time: "10:42".into(),
            },
            TimelineEntry::WorkedFor {
                label: "Worked for 4m 12s".into(),
            },
            TimelineEntry::Work {
                label: "Ran".into(),
                detail: Some("cargo test --workspace".into()),
            },
            TimelineEntry::Assistant {
                text: SharedString::from(
                    "The daemon now issues tickets and accepts the socket itself. During a 15 s stall, the reconnect finished in 511 ms.",
                ),
            },
        ],
    };
    (sidebar, thread)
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
    let (sidebar, thread) = fixture();
    let window = cx
        .open_window(size(px(1100.), px(780.)), |_, cx| {
            cx.new(|_| {
                let mut workspace = Workspace::new(sidebar);
                workspace.active = Some("a-1".into());
                workspace.thread = Some(thread);
                workspace.connection = ConnectionState::Connected;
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
