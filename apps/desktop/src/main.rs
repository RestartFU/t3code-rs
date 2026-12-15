#![cfg_attr(windows, windows_subsystem = "windows")]

use gpui::{
    prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowDecorations,
    WindowOptions,
};

use t3_backend::{Client, Target};
use t3_client_core::connection::ClientInfo;
use t3_desktop::assets::{load_fonts, Assets};
use t3_desktop::model::SidebarModel;
use t3_desktop::theme::Theme;
use t3_desktop::workspace::Workspace;

fn target() -> anyhow::Result<Target> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => Ok(Target::Local {
            t3_home: t3_backend::default_t3_home(),
        }),
        [flag, base, credential] if flag == "--connect" => Ok(Target::Remote {
            base: url::Url::parse(base)?,
            credential: credential.clone(),
        }),
        _ => anyhow::bail!("usage: t3code-desktop [--connect <base-url> <pairing-credential>]"),
    }
}

#[cfg(target_os = "linux")]
fn application() -> gpui::Application {
    let inner = gpui_platform::current_platform(false);
    let text = std::sync::Arc::new(t3_desktop::text::DevicePixelAdvances::new(
        inner.text_system(),
        1.0,
    ));
    let _ = t3_desktop::text::ACTIVE.set(text.clone());
    gpui::Application::with_platform(std::rc::Rc::new(t3_desktop::platform::LinuxPlatform::new(
        inner, text,
    )))
}

#[cfg(not(target_os = "linux"))]
fn application() -> gpui::Application {
    gpui_platform::application()
}

fn main() -> anyhow::Result<()> {
    let target = target()?;
    application().with_assets(Assets).run(move |cx: &mut App| {
        load_fonts(cx).expect("bundled fonts load");
        t3_desktop::editor::bind_keys(cx);
        cx.set_global(Theme::dark());
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let t3_backend::Handle {
            mut updates,
            commands,
        } = t3_backend::spawn(
            target,
            Client {
                info: ClientInfo::desktop(),
                label: "t3code-rs desktop",
            },
        );
        let bounds = Bounds::centered(None, size(px(1100.), px(780.)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(400.), px(360.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("t3code-rs".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(gpui::point(px(16.), px(19.))),
                }),
                app_id: Some("t3code-rs".into()),
                window_decorations: cfg!(target_os = "linux").then_some(WindowDecorations::Client),
                ..Default::default()
            },
            |window, cx| {
                t3_desktop::text::set_scale(window.scale_factor());
                cx.new(|cx: &mut gpui::Context<Workspace>| {
                    cx.spawn(async move |this, cx| {
                        while let Some(update) = updates.recv().await {
                            if this
                                .update(cx, |workspace: &mut Workspace, cx| {
                                    workspace.apply(update, cx)
                                })
                                .is_err()
                            {
                                break;
                            }
                        }
                    })
                    .detach();
                    let mut workspace = Workspace::new(SidebarModel::default());
                    workspace.commands = Some(commands);
                    workspace.attach_editor(cx);
                    workspace
                })
            },
        )
        .detach_and_log_err(cx);
        cx.activate(true);
    });
    Ok(())
}
