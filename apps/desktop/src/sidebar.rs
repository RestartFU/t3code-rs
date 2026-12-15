use gpui::{
    div, img, prelude::*, px, svg, AnyElement, Context, Div, FontWeight, Hsla, SharedString,
    Stateful,
};

use crate::assets::Icon;
use crate::chrome::{self, DragState};
use crate::model::{SidebarModel, SidebarRow, SidebarSection, ThreadStatusIcon, ThreadStatusTone};
use crate::theme::{
    Appearance, TextScale, Theme, CARD_HEIGHT, HEADER_HEIGHT, MONO_FONT, SLIM_HEIGHT,
};
use crate::workspace::Workspace;

pub fn tone_color(theme: &Theme, tone: ThreadStatusTone) -> Hsla {
    match tone {
        ThreadStatusTone::Info => theme.status.working,
        ThreadStatusTone::Muted => theme.sidebar_muted,
        ThreadStatusTone::Warning => theme.status.approval,
        ThreadStatusTone::Indigo => theme.status.input,
        ThreadStatusTone::Guest => theme.status.plan,
        ThreadStatusTone::Error => theme.status.failed,
        ThreadStatusTone::Success => theme.status.done,
    }
}

fn status_icon(icon: ThreadStatusIcon) -> Icon {
    match icon {
        ThreadStatusIcon::Working => Icon::CircleDashed,
        ThreadStatusIcon::Waiting => Icon::CircleDotDashed,
        ThreadStatusIcon::Approval => Icon::ShieldQuestion,
        ThreadStatusIcon::Input => Icon::MessageCircleQuestion,
        ThreadStatusIcon::Request => Icon::UserRound,
        ThreadStatusIcon::Failed => Icon::CircleAlert,
        ThreadStatusIcon::Woke => Icon::AlarmClock,
        ThreadStatusIcon::Done => Icon::CircleCheck,
    }
}

fn icon_button(
    id: &'static str,
    icon: Icon,
    size: f32,
    color: Hsla,
    theme: &Theme,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(theme.row_hover))
        .child(icon.render(px(16.)).text_color(color))
}

fn header(theme: &Theme, drag: &DragState, cx: &mut Context<Workspace>) -> Stateful<Div> {
    chrome::titlebar(div().id("sidebar-header"), drag)
        .flex()
        .flex_none()
        .items_center()
        .h(HEADER_HEIGHT)
        .px(px(10.))
        .gap(px(12.))
        .child(chrome::no_drag(
            icon_button(
                "toggle-sidebar",
                Icon::PanelLeftClose,
                28.,
                theme.muted_foreground,
                theme,
            )
            .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx))),
        ))
        .child(
            div()
                .text_sm_lh()
                .font_weight(FontWeight::MEDIUM)
                .text_color(theme.sidebar_foreground)
                .child("t3code-rs"),
        )
}

fn search_row(theme: &Theme, cx: &mut Context<Workspace>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(32.))
        .mx(px(8.))
        .mt(px(8.))
        .mb(px(7.5))
        .pl(px(8.))
        .child(
            div()
                .id("search")
                .flex()
                .flex_1()
                .items_center()
                .gap(px(8.))
                .h_full()
                .cursor_pointer()
                .text_sm_lh()
                .text_color(theme.sidebar_muted)
                .child(Icon::Search.render(px(16.)).text_color(theme.sidebar_icon))
                .child("Search"),
        )
        .child(icon_button(
            "add-project",
            Icon::Folder,
            28.,
            theme.sidebar_icon,
            theme,
        ))
        .child(
            icon_button(
                "new-thread",
                Icon::SquarePen,
                28.,
                theme.sidebar_icon,
                theme,
            )
            .on_click(cx.listener(|this, _, _, cx| this.new_thread(cx))),
        )
}

pub fn provider_icon(instance_id: &str) -> Icon {
    match instance_id {
        "codex" | "openai" => Icon::ProviderOpenAI,
        "claudeAgent" | "claude" => Icon::ProviderClaude,
        _ => Icon::Bot,
    }
}

pub fn machine_icon(machine: Option<&str>) -> Icon {
    match machine {
        Some("cloud") => Icon::Cloud,
        Some("laptop") => Icon::Laptop,
        Some("desktop") | Some("mac-mini") | Some("mac-studio") => Icon::Monitor,
        _ => Icon::Server,
    }
}

pub fn project_badge(
    monogram: &SharedString,
    color: &'static str,
    size: f32,
    theme: &Theme,
) -> Div {
    let color = theme.project_color(color);
    let tile = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded(px(size / 4.))
        .bg(Theme::with_alpha(color, 0.14))
        .text_color(color);
    match crate::monogram::supported(monogram) {
        true => tile.child(
            svg()
                .path(crate::monogram::asset_path(monogram))
                .size(px(size))
                .text_color(color),
        ),
        false => tile
            .font_family(MONO_FONT)
            .font_weight(FontWeight::BOLD)
            .text_size(px(size * 8.25 / 16.))
            .line_height(px(size))
            .child(monogram.clone()),
    }
}

fn time_or_status(row: &SidebarRow, theme: &Theme) -> AnyElement {
    match &row.status {
        Some(status) => {
            let color = tone_color(theme, status.tone);
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(4.))
                .text_xs_lh()
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .child(status_icon(status.icon).render(px(14.)).text_color(color))
                .child(status.label.clone())
                .into_any_element()
        }
        None => div()
            .flex_none()
            .text_xs_block()
            .text_color(theme.secondary_label)
            .child(row.time.clone())
            .into_any_element(),
    }
}

fn row_surface(row: &SidebarRow, active: bool, theme: &Theme) -> Stateful<Div> {
    let surface = div()
        .id(row.key.clone())
        .w_full()
        .rounded_md()
        .overflow_hidden()
        .cursor_pointer();
    if active && theme.appearance == Appearance::Light {
        surface.relative().bg(theme.row_active).child(
            div()
                .absolute()
                .inset_0()
                .rounded_md()
                .border_1()
                .border_color(Theme::with_alpha(theme.sidebar_border, 0.7)),
        )
    } else if active {
        surface.bg(theme.row_active)
    } else {
        surface.hover(|style| style.bg(theme.row_hover))
    }
}

fn title_color(row: &SidebarRow, theme: &Theme) -> Hsla {
    if row.recedes {
        Theme::with_alpha(theme.sidebar_foreground, 0.75)
    } else {
        theme.sidebar_foreground
    }
}

fn card_row(row: &SidebarRow, active: bool, theme: &Theme) -> Stateful<Div> {
    let weight = if row.recedes {
        FontWeight::NORMAL
    } else {
        FontWeight::MEDIUM
    };
    let top = div()
        .flex()
        .items_center()
        .h(px(16.))
        .gap(px(6.))
        .min_w_0()
        .child(project_badge(
            &row.project_monogram,
            row.project_color,
            16.,
            theme,
        ))
        .children(row.pinned.then(|| {
            Icon::Pin
                .render(px(12.))
                .text_color(Theme::with_alpha(theme.sidebar_muted, 0.65))
        }))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_xs_block()
                .text_color(theme.secondary_label)
                .child(row.project_name.clone()),
        )
        .child(div().flex_1())
        .child(time_or_status(row, theme));
    let middle = div()
        .flex()
        .items_center()
        .mt(px(6.))
        .h(px(20.))
        .min_w_0()
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_sm_lh()
                .font_weight(weight)
                .text_color(title_color(row, theme))
                .child(row.title.clone()),
        );
    let mut bottom = div()
        .flex()
        .items_center()
        .mt(px(2.))
        .h(px(16.))
        .gap(px(6.))
        .min_w_0()
        .text_xs_lh()
        .text_color(theme.secondary_label);
    if let Some(environment) = &row.environment {
        bottom = bottom.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .min_w_0()
                .child(
                    machine_icon(row.machine.as_deref())
                        .render(px(14.))
                        .text_color(theme.icon_muted),
                )
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_xs_block()
                        .child(environment.clone()),
                ),
        );
    }
    bottom = bottom.child(div().flex_1());
    if row.terminals > 0 {
        bottom = bottom.child(
            Icon::SquareTerminal
                .render(px(12.))
                .text_color(theme.status.working),
        );
    }
    if row.subagents > 0 {
        bottom = bottom.child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(Icon::Bot.render(px(14.)).text_color(theme.icon_muted))
                .child(row.subagents.to_string()),
        );
    }
    if let Some(number) = row.pull_request {
        bottom = bottom.child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    Icon::GitPullRequest
                        .render(px(12.))
                        .text_color(theme.status.done),
                )
                .child(format!("#{number}")),
        );
    }
    if row.issues > 0 {
        bottom = bottom.child(Icon::CircleDot.render(px(12.)).text_color(theme.icon_muted));
    }
    bottom = bottom.child(
        provider_icon(&row.provider)
            .render(px(14.))
            .text_color(Theme::with_alpha(theme.secondary_label, 0.6)),
    );
    row_surface(row, active, theme).child(
        div()
            .flex()
            .flex_col()
            .h(CARD_HEIGHT)
            .px(px(10.))
            .pt(px(10.))
            .pb(px(8.))
            .child(top)
            .child(middle)
            .child(bottom),
    )
}

fn slim_row(row: &SidebarRow, active: bool, theme: &Theme) -> Stateful<Div> {
    let title_color = if active {
        theme.foreground
    } else {
        Theme::with_alpha(theme.secondary_label, 0.7)
    };
    row_surface(row, active, theme).child(
        div()
            .flex()
            .items_center()
            .h(SLIM_HEIGHT)
            .px(px(10.))
            .gap(px(8.))
            .child(Icon::Folder.render(px(16.)).text_color(theme.icon_muted))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_sm_lh()
                    .text_color(title_color)
                    .child(row.title.clone()),
            )
            .child(time_or_status(row, theme)),
    )
}

fn shelf_header(
    section: &SidebarSection,
    first_shelf: bool,
    theme: &Theme,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let kind = section.kind;
    let chevron = if section.expanded {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    let header = div()
        .id(SharedString::from(format!(
            "shelf-{}",
            section.kind.label()
        )))
        .flex()
        .flex_none()
        .items_center()
        .h(px(32.))
        .px(px(10.))
        .gap(px(8.))
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(theme.row_hover))
        .text_xs_lh()
        .text_color(theme.sidebar_muted)
        .child(
            div()
                .flex_1()
                .text_xs_block()
                .font_weight(FontWeight::MEDIUM)
                .child(section.kind.label()),
        )
        .child(div().text_xs_block().child(section.total.to_string()))
        .child(chevron.render(px(12.)).text_color(theme.sidebar_muted))
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_section(kind, cx)));
    if first_shelf {
        header.mt_auto().into_any_element()
    } else {
        header.into_any_element()
    }
}

fn section_rows(
    section: &SidebarSection,
    first_shelf: bool,
    active: Option<&SharedString>,
    theme: &Theme,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let mut out = Vec::new();
    if section.kind.is_shelf() {
        out.push(shelf_header(section, first_shelf, theme, cx));
        if !section.expanded {
            return out;
        }
    }
    for row in &section.rows {
        let is_active = active == Some(&row.key);
        let surface = if section.kind.uses_slim_rows() {
            slim_row(row, is_active, theme)
        } else {
            card_row(row, is_active, theme)
        };
        let key = row.key.clone();
        out.push(
            div()
                .flex_none()
                .py(px(2.5))
                .child(
                    surface
                        .on_click(cx.listener(move |this, _, _, cx| this.select(key.clone(), cx))),
                )
                .into_any_element(),
        );
    }
    out
}

const GRAIN_TILE: f32 = 256.;

fn grain() -> Div {
    let tiles = (0..8).flat_map(|row| {
        (0..3).map(move |column| {
            img(crate::assets::GRAIN_PATH)
                .absolute()
                .left(px(column as f32 * GRAIN_TILE))
                .top(px(row as f32 * GRAIN_TILE))
                .size(px(GRAIN_TILE))
        })
    });
    div().absolute().inset_0().children(tiles)
}

fn footer(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .p(px(8.))
        .child(icon_button(
            "settings",
            Icon::Settings,
            32.,
            theme.sidebar_icon,
            theme,
        ))
        .child(icon_button(
            "pull-requests",
            Icon::GitPullRequestArrow,
            32.,
            theme.sidebar_icon,
            theme,
        ))
        .child(icon_button(
            "issues",
            Icon::CircleDot,
            32.,
            theme.sidebar_icon,
            theme,
        ))
        .child(icon_button(
            "usage",
            Icon::ChartNoAxesColumn,
            32.,
            theme.sidebar_icon,
            theme,
        ))
}

pub fn render(
    model: &SidebarModel,
    active: Option<&SharedString>,
    width: gpui::Pixels,
    drag: &DragState,
    theme: &Theme,
    cx: &mut Context<Workspace>,
) -> Div {
    let first_shelf = model
        .sections
        .iter()
        .position(|section| section.kind.is_shelf());
    let rows: Vec<AnyElement> = model
        .sections
        .iter()
        .enumerate()
        .flat_map(|(index, section)| {
            section_rows(section, Some(index) == first_shelf, active, theme, cx)
        })
        .collect();
    div()
        .relative()
        .overflow_hidden()
        .flex()
        .flex_col()
        .flex_none()
        .w(width)
        .h_full()
        .bg(theme.sidebar)
        .child(grain())
        .border_r_1()
        .border_color(theme.sidebar_border)
        .child(header(theme, drag, cx))
        .child(search_row(theme, cx))
        .child(
            div()
                .id("sidebar-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .min_h_full()
                        .px(px(8.))
                        .pb(px(4.))
                        .children(rows),
                ),
        )
        .child(footer(theme))
}
