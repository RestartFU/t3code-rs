use std::sync::Arc;

use anyhow::{bail, Context, Result};
use gpui::{px, size, AppContext, HeadlessAppContext};
use serde_json::Value;

use t3_desktop::assets::{load_fonts, Assets};
use t3_desktop::model::{ConnectionState, EnvironmentInfo, SidebarModel};
use t3_desktop::text::DevicePixelAdvances;
use t3_desktop::theme::Theme;
use t3_desktop::workspace::{now_ms, Workspace};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (shell, out, theme, environment, config, select) = match args.as_slice() {
        [shell, out, theme, environment, config] => {
            (shell, out, theme, environment, config, None)
        }
        [shell, out, theme, environment, config, select] => {
            (shell, out, theme, environment, config, Some(select.clone()))
        }
        _ => bail!(
            "render <shell.json> <out.png> <dark|light> <descriptor.json> <config.json> [thread title]"
        ),
    };
    let config: Value = serde_json::from_slice(&std::fs::read(config)?)?;
    let config = Arc::new(config.get("config").cloned().unwrap_or(config));
    let descriptor: Value = serde_json::from_slice(&std::fs::read(environment)?)?;
    let environment = EnvironmentInfo {
        id: descriptor["environmentId"]
            .as_str()
            .unwrap_or("local")
            .to_owned(),
        label: descriptor["label"].as_str().unwrap_or_default().to_owned(),
        machine: descriptor["platform"]["machine"]
            .as_str()
            .map(str::to_owned),
    };
    let items: Vec<Value> = serde_json::from_slice(&std::fs::read(shell)?)?;
    let theme = if theme == "light" {
        Theme::light()
    } else {
        Theme::dark()
    };
    let text_system = Arc::new(DevicePixelAdvances::new(
        Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new_without_system_fonts("Inter")),
        2.0,
    ));
    let mut cx = HeadlessAppContext::with_platform(text_system, Arc::new(Assets), || {
        gpui_platform::current_headless_renderer()
    });
    cx.update(|cx| {
        load_fonts(cx)?;
        cx.set_global(theme);
        anyhow::Ok(())
    })?;
    let window = cx.open_window(size(px(1100.), px(780.)), move |_, cx| {
        cx.new(|cx| {
            let mut workspace = Workspace::new(SidebarModel::default());
            workspace.clock = now_ms;
            workspace.connection = ConnectionState::Connected;
            workspace.environment = Some(environment);
            workspace.server_config = Some(config);
            workspace.store.begin_subscription(None);
            workspace.store.apply_items(&items).expect("shell items");
            workspace.refresh();
            workspace.active = select.and_then(|title| {
                workspace
                    .sidebar
                    .sections
                    .iter()
                    .flat_map(|section| section.rows.iter())
                    .find(|row| row.title.as_ref() == title)
                    .map(|row| row.key.clone())
            });
            workspace.refresh();
            workspace.attach_editor(cx);
            workspace
        })
    })?;
    cx.run_until_parked();
    let image = cx
        .capture_screenshot(window.into())
        .context("capture the window")?;
    image.save(out)?;
    Ok(())
}
