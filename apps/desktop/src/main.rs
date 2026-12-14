use gpui::{prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowOptions};

use t3_desktop::assets::{load_fonts, Assets};
use t3_desktop::backend::{self, Target};
use t3_desktop::model::SidebarModel;
use t3_desktop::theme::Theme;
use t3_desktop::workspace::Workspace;

fn target() -> anyhow::Result<Target> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.as_slice() {
        [] => Ok(Target::Local {
            t3_home: backend::default_t3_home(),
        }),
        [flag, base, credential] if flag == "--connect" => Ok(Target::Remote {
            base: url::Url::parse(base)?,
            credential: credential.clone(),
        }),
        _ => anyhow::bail!("usage: t3code-desktop [--connect <base-url> <pairing-credential>]"),
    }
}

fn main() -> anyhow::Result<()> {
    let target = target()?;
    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx: &mut App| {
            load_fonts(cx).expect("bundled fonts load");
            t3_desktop::editor::bind_keys(cx);
            cx.set_global(Theme::dark());
            let backend::Handle {
                mut updates,
                commands,
            } = backend::spawn(target);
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
                    ..Default::default()
                },
                |_, cx| {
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
