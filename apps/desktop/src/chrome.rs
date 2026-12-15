use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    canvas, div, point, prelude::*, px, AnyElement, Bounds, CursorStyle, Decorations,
    DispatchPhase, Div, Hitbox, HitboxBehavior, Hsla, MouseButton, MouseDownEvent, Pixels,
    ResizeEdge, Stateful, Window, WindowControlArea,
};

use crate::assets::Icon;
use crate::theme::{Appearance, Theme, HEADER_HEIGHT};

const RESIZE_BORDER: Pixels = px(6.);
const CAPTION_WIDTH: Pixels = px(46.);

#[derive(Clone, Default)]
pub struct DragState(Rc<Cell<bool>>);

pub fn titlebar(element: Stateful<Div>, drag: &DragState) -> Stateful<Div> {
    let element = element.window_control_area(WindowControlArea::Drag);
    if cfg!(target_os = "windows") {
        return element;
    }
    let pressed = drag.clone();
    let released = drag.clone();
    let moved = drag.clone();
    element
        .on_mouse_down(MouseButton::Left, move |event, window, _| {
            if event.click_count >= 2 {
                pressed.0.set(false);
                if cfg!(target_os = "macos") {
                    window.titlebar_double_click();
                } else {
                    window.zoom_window();
                }
            } else {
                pressed.0.set(true);
            }
        })
        .on_mouse_up(MouseButton::Left, move |_, _, _| released.0.set(false))
        .on_mouse_move(move |event, window, _| {
            if moved.0.replace(false) && event.dragging() {
                window.start_window_move();
            }
        })
        .on_mouse_down(MouseButton::Right, |event, window, _| {
            if window.window_controls().window_menu {
                window.show_window_menu(event.position);
            }
        })
}

pub fn no_drag<E: InteractiveElement>(element: E) -> E {
    element.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

fn draws_controls(window: &Window) -> bool {
    if cfg!(target_os = "windows") {
        return true;
    }
    cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Client { .. })
}

pub fn window_controls(window: &Window, theme: &Theme) -> Option<AnyElement> {
    if !draws_controls(window) {
        return None;
    }
    let symbol: Hsla = match theme.appearance {
        Appearance::Dark => gpui::rgb(0xf8fafc).into(),
        Appearance::Light => gpui::rgb(0x1f2937).into(),
    };
    let controls = window.window_controls();
    let maximized = window.is_maximized();
    let mut row = div().flex().flex_none().h_full();
    if controls.minimize || cfg!(target_os = "windows") {
        row = row.child(caption(
            "window-minimize",
            Icon::WindowMinimize,
            WindowControlArea::Min,
            symbol,
            false,
            |window| window.minimize_window(),
        ));
    }
    if controls.maximize || cfg!(target_os = "windows") {
        row = row.child(caption(
            "window-maximize",
            if maximized {
                Icon::WindowRestore
            } else {
                Icon::WindowMaximize
            },
            WindowControlArea::Max,
            symbol,
            false,
            |window| window.zoom_window(),
        ));
    }
    Some(
        row.child(caption(
            "window-close",
            Icon::WindowClose,
            WindowControlArea::Close,
            symbol,
            true,
            |window| window.remove_window(),
        ))
        .into_any_element(),
    )
}

fn caption(
    id: &'static str,
    icon: Icon,
    area: WindowControlArea,
    symbol: Hsla,
    close: bool,
    action: fn(&mut Window),
) -> Stateful<Div> {
    let glyph = icon.render(px(10.)).text_color(symbol);
    let glyph = if close {
        glyph.group_hover(id, |style| style.text_color(gpui::white()))
    } else {
        glyph
    };
    let button = div()
        .id(id)
        .group(id)
        .flex()
        .items_center()
        .justify_center()
        .w(CAPTION_WIDTH)
        .h(HEADER_HEIGHT)
        .window_control_area(area)
        .map(|button| {
            if close {
                button.hover(|style| style.bg(gpui::rgb(0xc42b1c)))
            } else {
                button.hover(move |style| style.bg(Theme::with_alpha(symbol, 0.1)))
            }
        })
        .child(glyph);
    if cfg!(target_os = "windows") {
        return button;
    }
    no_drag(button).on_click(move |_, window, cx| {
        cx.stop_propagation();
        action(window);
    })
}

pub fn resize_handles(window: &Window) -> Option<AnyElement> {
    if !cfg!(target_os = "linux") || window.is_maximized() || window.is_fullscreen() {
        return None;
    }
    let Decorations::Client { tiling } = window.window_decorations() else {
        return None;
    };
    Some(
        canvas(
            move |bounds, window, _| {
                edges(bounds)
                    .into_iter()
                    .filter(|(edge, _)| !tiled(*edge, &tiling))
                    .map(|(edge, zone)| {
                        (edge, window.insert_hitbox(zone, HitboxBehavior::BlockMouse))
                    })
                    .collect::<Vec<(ResizeEdge, Hitbox)>>()
            },
            |_, zones, window, _| {
                for (edge, hitbox) in &zones {
                    window.set_cursor_style(cursor(*edge), hitbox);
                }
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                        return;
                    }
                    if let Some((edge, _)) =
                        zones.iter().find(|(_, hitbox)| hitbox.is_hovered(window))
                    {
                        window.start_window_resize(*edge);
                        cx.stop_propagation();
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .into_any_element(),
    )
}

fn tiled(edge: ResizeEdge, tiling: &gpui::Tiling) -> bool {
    match edge {
        ResizeEdge::Top => tiling.top,
        ResizeEdge::Bottom => tiling.bottom,
        ResizeEdge::Left => tiling.left,
        ResizeEdge::Right => tiling.right,
        ResizeEdge::TopLeft => tiling.top || tiling.left,
        ResizeEdge::TopRight => tiling.top || tiling.right,
        ResizeEdge::BottomLeft => tiling.bottom || tiling.left,
        ResizeEdge::BottomRight => tiling.bottom || tiling.right,
    }
}

fn edges(bounds: Bounds<Pixels>) -> [(ResizeEdge, Bounds<Pixels>); 8] {
    let b = RESIZE_BORDER;
    let corner = b * 2.;
    let o = bounds.origin;
    let w = bounds.size.width;
    let h = bounds.size.height;
    let rect = |x: Pixels, y: Pixels, width: Pixels, height: Pixels| Bounds {
        origin: point(o.x + x, o.y + y),
        size: gpui::size(width, height),
    };
    [
        (ResizeEdge::TopLeft, rect(px(0.), px(0.), corner, corner)),
        (
            ResizeEdge::TopRight,
            rect(w - corner, px(0.), corner, corner),
        ),
        (
            ResizeEdge::BottomLeft,
            rect(px(0.), h - corner, corner, corner),
        ),
        (
            ResizeEdge::BottomRight,
            rect(w - corner, h - corner, corner, corner),
        ),
        (ResizeEdge::Top, rect(corner, px(0.), w - corner * 2., b)),
        (ResizeEdge::Bottom, rect(corner, h - b, w - corner * 2., b)),
        (ResizeEdge::Left, rect(px(0.), corner, b, h - corner * 2.)),
        (ResizeEdge::Right, rect(w - b, corner, b, h - corner * 2.)),
    ]
}

fn cursor(edge: ResizeEdge) -> CursorStyle {
    match edge {
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resize_zones_cover_the_border_without_overlapping() {
        let bounds = Bounds {
            origin: point(px(0.), px(0.)),
            size: gpui::size(px(800.), px(600.)),
        };
        let zones = edges(bounds);
        let area: f32 = zones
            .iter()
            .map(|(_, zone)| f32::from(zone.size.width) * f32::from(zone.size.height))
            .sum();
        let corners = 4. * 12. * 12.;
        let sides = 2. * (800. - 24.) * 6. + 2. * (600. - 24.) * 6.;
        assert_eq!(area, corners + sides);
        for (edge, zone) in zones {
            let inside = |x: f32, y: f32| {
                let x = px(x);
                let y = px(y);
                x >= zone.origin.x
                    && x < zone.origin.x + zone.size.width
                    && y >= zone.origin.y
                    && y < zone.origin.y + zone.size.height
            };
            let probe = match edge {
                ResizeEdge::TopLeft => (1., 1.),
                ResizeEdge::TopRight => (799., 1.),
                ResizeEdge::BottomLeft => (1., 599.),
                ResizeEdge::BottomRight => (799., 599.),
                ResizeEdge::Top => (400., 1.),
                ResizeEdge::Bottom => (400., 599.),
                ResizeEdge::Left => (1., 300.),
                ResizeEdge::Right => (799., 300.),
            };
            assert!(inside(probe.0, probe.1), "{edge:?}");
            assert!(!inside(400., 300.), "{edge:?}");
        }
    }
}
