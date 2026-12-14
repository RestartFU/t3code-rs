use gpui::{prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowOptions};

use t3_desktop::assets::{load_fonts, Assets};
use t3_desktop::model::SidebarModel;
use t3_desktop::theme::Theme;
use t3_desktop::workspace::Workspace;

fn main() {
    gpui_platform::application()
        .with_assets(Assets)
        .run(|cx: &mut App| {
            load_fonts(cx).expect("bundled fonts load");
            cx.set_global(Theme::dark());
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
                |_, cx| cx.new(|_| Workspace::new(SidebarModel::default())),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}
