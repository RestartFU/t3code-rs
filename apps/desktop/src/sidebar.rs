use gpui::{
    div, prelude::*, px, AnyElement, Context, Div, FontWeight, Hsla, SharedString, Stateful,
};

use crate::assets::Icon;
use crate::model::{SidebarModel, SidebarRow, SidebarSection, ThreadStatusIcon, ThreadStatusTone};
use crate::theme::{Theme, CARD_HEIGHT, HEADER_HEIGHT, SLIM_HEIGHT};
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

fn icon_button(id: &'static str, icon: Icon, size: f32, theme: &Theme) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(size))
        .rounded_md()
        .cursor_pointer()
        .text_color(theme.sidebar_muted)
        .hover(|style| style.bg(theme.row_hover))
        .child(icon.render(px(16.)).text_color(theme.sidebar_muted))
}

fn header(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(HEADER_HEIGHT)
        .px(px(12.))
        .gap(px(4.))
        .child(
            div()
                .size(px(18.))
                .rounded(px(5.))
                .bg(theme.sidebar_foreground)
                .flex_none(),
        )
        .child(div().flex_1())
        .child(icon_button("back", Icon::ChevronLeft, 28., theme))
        .child(icon_button("forward", Icon::ChevronRight, 28., theme))
}

fn fixed_group(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_none()
        .px(px(8.))
        .gap(px(6.))
        .pb(px(8.))
        .child(
            div()
                .flex()
                .items_center()
                .h(px(32.))
                .px(px(10.))
                .gap(px(8.))
                .rounded_md()
                .bg(theme.muted)
                .border_1()
                .border_color(theme.border)
                .text_size(px(13.))
                .text_color(theme.sidebar_muted)
                .child(Icon::Search.render(px(14.)).text_color(theme.sidebar_muted))
                .child("Search threads"),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(4.))
                .child(
                    div()
                        .id("scope")
                        .flex()
                        .flex_1()
                        .items_center()
                        .gap(px(6.))
                        .h(px(28.))
                        .px(px(8.))
                        .rounded_md()
                        .cursor_pointer()
                        .hover(|style| style.bg(theme.row_hover))
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(theme.sidebar_foreground)
                        .child(Icon::Folder.render(px(14.)).text_color(theme.icon_muted))
                        .child("All projects")
                        .child(
                            Icon::ChevronDown
                                .render(px(14.))
                                .text_color(theme.icon_muted),
                        ),
                )
                .child(icon_button("new-thread", Icon::SquarePen, 28., theme)),
        )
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
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .child(status_icon(status.icon).render(px(14.)).text_color(color))
                .child(status.label.clone())
                .into_any_element()
        }
        None => div()
            .flex_none()
            .text_size(px(12.))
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
    if active {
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
        .h(px(20.))
        .gap(px(6.))
        .min_w_0()
        .child(Icon::Folder.render(px(16.)).text_color(theme.icon_muted))
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(12.))
                .text_color(theme.secondary_label)
                .child(row.project_name.clone()),
        )
        .children(row.pinned.then(|| {
            Icon::Pin
                .render(px(12.))
                .text_color(Theme::with_alpha(theme.sidebar_muted, 0.65))
        }))
        .child(div().flex_1())
        .child(time_or_status(row, theme));
    let middle = div()
        .flex()
        .items_center()
        .mt(px(4.))
        .h(px(20.))
        .min_w_0()
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(14.))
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
        .text_size(px(12.))
        .text_color(theme.secondary_label);
    if let Some(environment) = &row.environment {
        bottom = bottom.child(
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .min_w_0()
                .child(Icon::Laptop.render(px(14.)).text_color(theme.icon_muted))
                .child(div().min_w_0().truncate().child(environment.clone())),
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
    row_surface(row, active, theme).child(
        div()
            .flex()
            .flex_col()
            .h(CARD_HEIGHT)
            .px(px(10.))
            .py(px(8.))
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
                    .text_size(px(14.))
                    .text_color(title_color)
                    .child(row.title.clone()),
            )
            .child(time_or_status(row, theme)),
    )
}

fn shelf_header(
    section: &SidebarSection,
    theme: &Theme,
    cx: &mut Context<Workspace>,
) -> AnyElement {
    let kind = section.kind;
    let chevron = if section.expanded {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    };
    div()
        .id(SharedString::from(format!(
            "shelf-{}",
            section.kind.label()
        )))
        .flex()
        .items_center()
        .h(px(32.))
        .px(px(10.))
        .gap(px(6.))
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(theme.row_hover))
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.sidebar_muted)
        .child(chevron.render(px(14.)).text_color(theme.icon_muted))
        .child(section.kind.label())
        .child(
            div()
                .text_color(Theme::with_alpha(theme.sidebar_muted, 0.7))
                .child(section.total.to_string()),
        )
        .on_click(cx.listener(move |this, _, _, cx| this.toggle_section(kind, cx)))
        .into_any_element()
}

fn section_rows(
    section: &SidebarSection,
    active: Option<&SharedString>,
    theme: &Theme,
    cx: &mut Context<Workspace>,
) -> Vec<AnyElement> {
    let mut out = Vec::new();
    if section.kind.is_shelf() {
        out.push(shelf_header(section, theme, cx));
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
                .py(px(2.))
                .child(
                    surface
                        .on_click(cx.listener(move |this, _, _, cx| this.select(key.clone(), cx))),
                )
                .into_any_element(),
        );
    }
    out
}

fn footer_item(id: &'static str, icon: Icon, label: &'static str, theme: &Theme) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .items_center()
        .h(px(32.))
        .px(px(10.))
        .gap(px(8.))
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(theme.row_hover))
        .text_size(px(13.))
        .text_color(theme.sidebar_foreground)
        .child(icon.render(px(16.)).text_color(theme.icon_muted))
        .child(label)
}

pub fn render(
    model: &SidebarModel,
    active: Option<&SharedString>,
    width: gpui::Pixels,
    theme: &Theme,
    cx: &mut Context<Workspace>,
) -> Div {
    let rows: Vec<AnyElement> = model
        .sections
        .iter()
        .flat_map(|section| section_rows(section, active, theme, cx))
        .collect();
    div()
        .flex()
        .flex_col()
        .flex_none()
        .w(width)
        .h_full()
        .bg(theme.sidebar)
        .border_r_1()
        .border_color(theme.sidebar_border)
        .child(header(theme))
        .child(fixed_group(theme))
        .child(
            div()
                .id("sidebar-list")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .px(px(8.))
                .children(rows),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .p(px(8.))
                .border_t_1()
                .border_color(theme.sidebar_border)
                .child(footer_item("settings", Icon::Settings, "Settings", theme))
                .child(footer_item(
                    "pull-requests",
                    Icon::GitPullRequest,
                    "Pull requests",
                    theme,
                ))
                .child(footer_item("issues", Icon::CircleDot, "Issues", theme))
                .child(footer_item("usage", Icon::Gauge, "Usage", theme)),
        )
}
