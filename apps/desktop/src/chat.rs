use gpui::{div, prelude::*, px, relative, AnyElement, Div, Entity, FontWeight, SharedString};

use crate::assets::Icon;
use crate::editor::Editor;
use crate::model::{ConnectionState, ThreadView, TimelineEntry};
use crate::sidebar;
use crate::theme::{Theme, HEADER_HEIGHT, LANE_WIDTH, MONO_FONT};
use crate::workspace::{runtime_mode_label, DEFAULT_RUNTIME_MODE};

pub const COMPOSER_PLACEHOLDER: &str = "Ask anything. @ files, $ skills, / commands";

fn header(thread: Option<&ThreadView>, connection: &ConnectionState, theme: &Theme) -> Div {
    let crumbs = match thread {
        Some(thread) => div()
            .flex()
            .items_center()
            .gap(px(8.))
            .min_w_0()
            .text_size(px(15.))
            .child(sidebar::project_badge(
                &thread.project_monogram,
                thread.project_color,
                theme,
            ))
            .child(
                div()
                    .flex_none()
                    .text_color(theme.muted_foreground)
                    .child(thread.project_name.clone()),
            )
            .child(
                div()
                    .px(px(4.))
                    .text_color(theme.muted_foreground)
                    .child("/"),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_color(theme.foreground)
                    .child(thread.title.clone()),
            ),
        None => div(),
    };
    let connection_label: Option<SharedString> = match connection {
        ConnectionState::Connected => None,
        ConnectionState::Disconnected => Some("Offline".into()),
        ConnectionState::Connecting => Some("Connecting".into()),
        ConnectionState::Reconnecting { .. } => Some("Reconnecting".into()),
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .h(HEADER_HEIGHT)
        .pl(px(20.))
        .pr(px(12.))
        .gap(px(4.))
        .child(crumbs)
        .child(div().flex_1())
        .children(connection_label.map(|label| {
            div()
                .text_size(px(12.))
                .text_color(theme.muted_foreground)
                .child(label)
        }))
        .child(toolbar_button("toggle-plan", Icon::SquareMenu, theme))
        .child(toolbar_button("toggle-terminal", Icon::PanelBottom, theme))
        .child(toolbar_button("toggle-panel", Icon::PanelRight, theme))
}

fn toolbar_button(id: &'static str, icon: Icon, theme: &Theme) -> impl IntoElement {
    div()
        .id(id)
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(theme.accent))
        .child(icon.render(px(16.)).text_color(theme.muted_foreground))
}

fn lane(child: impl IntoElement) -> Div {
    div()
        .flex()
        .justify_center()
        .w_full()
        .px(px(20.))
        .child(div().w_full().max_w(LANE_WIDTH).child(child))
}

fn entry(entry: &TimelineEntry, theme: &Theme) -> AnyElement {
    match entry {
        TimelineEntry::User { text, time } => lane(
            div()
                .flex()
                .flex_col()
                .items_end()
                .gap(px(4.))
                .child(
                    div()
                        .max_w(relative(0.8))
                        .rounded(px(16.))
                        .bg(theme.message_surface)
                        .p(px(12.))
                        .text_size(px(14.))
                        .line_height(px(22.))
                        .text_color(theme.foreground)
                        .child(text.clone()),
                )
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme.muted_foreground)
                        .child(time.clone()),
                ),
        )
        .py(px(8.))
        .into_any_element(),
        TimelineEntry::Assistant { text } => lane(
            div()
                .text_size(px(14.))
                .line_height(px(22.75))
                .text_color(Theme::with_alpha(theme.foreground, 0.9))
                .child(text.clone()),
        )
        .py(px(8.))
        .into_any_element(),
        TimelineEntry::Work { label, detail } => lane(
            div()
                .flex()
                .items_center()
                .min_h(px(24.))
                .gap(px(8.))
                .text_size(px(13.))
                .child(
                    div().flex().flex_none().w(px(24.)).justify_center().child(
                        Icon::SquareTerminal
                            .render(px(16.))
                            .text_color(theme.icon_muted),
                    ),
                )
                .child(
                    div()
                        .text_color(theme.secondary_label)
                        .flex_none()
                        .child(label.clone()),
                )
                .children(detail.clone().map(|detail| {
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(MONO_FONT)
                        .text_size(px(12.))
                        .text_color(theme.muted_foreground)
                        .child(detail)
                })),
        )
        .into_any_element(),
        TimelineEntry::Working { label } => lane(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(28.))
                .text_size(px(13.))
                .text_color(theme.muted_foreground)
                .child(
                    Icon::CircleDashed
                        .render(px(14.))
                        .text_color(theme.icon_muted),
                )
                .child(label.clone()),
        )
        .into_any_element(),
        TimelineEntry::WorkedFor { label } => lane(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .h(px(28.))
                .text_size(px(13.))
                .text_color(theme.secondary_label)
                .child(
                    Icon::ChevronRight
                        .render(px(14.))
                        .text_color(theme.icon_muted),
                )
                .child(label.clone())
                .child(div().flex_1().h(px(1.)).bg(theme.border)),
        )
        .py(px(4.))
        .into_any_element(),
    }
}

fn pill(label: SharedString, theme: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(4.))
        .h(px(28.))
        .px(px(8.))
        .rounded_md()
        .text_size(px(12.))
        .text_color(theme.muted_foreground)
        .child(label)
        .child(
            Icon::ChevronDown
                .render(px(12.))
                .text_color(theme.icon_muted),
        )
}

fn model_picker(model: SharedString, theme: &Theme) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(32.))
        .px(px(8.))
        .rounded_md()
        .text_size(px(15.))
        .text_color(theme.foreground)
        .child(
            Icon::Sparkles
                .render(px(16.))
                .text_color(theme.muted_foreground),
        )
        .child(model)
}

fn composer(
    thread: Option<&ThreadView>,
    editor: Option<Entity<Editor>>,
    can_send: bool,
    theme: &Theme,
) -> Div {
    let model = thread
        .map(|thread| thread.model_label.clone())
        .unwrap_or_else(|| "Model".into());
    let runtime = thread
        .map(|thread| thread.runtime_mode.clone())
        .filter(|mode| mode.as_ref() != DEFAULT_RUNTIME_MODE && !mode.is_empty())
        .map(|mode| SharedString::from(runtime_mode_label(&mode)));
    let card = div()
        .flex()
        .flex_col()
        .w_full()
        .rounded(px(16.))
        .border_1()
        .border_color(theme.border)
        .bg(Theme::with_alpha(theme.card, 0.8))
        .child(
            div()
                .px(px(16.))
                .pt(px(16.))
                .pb(px(6.))
                .min_h(px(70.))
                .max_h(px(320.))
                .text_size(px(14.))
                .line_height(px(22.))
                .text_color(theme.muted_foreground)
                .map(|field| match editor {
                    Some(editor) => field.child(editor),
                    None => field.child(COMPOSER_PLACEHOLDER),
                }),
        )
        .child(
            div()
                .flex()
                .items_center()
                .gap(px(2.))
                .px(px(8.))
                .pb(px(8.))
                .child(toolbar_button("attach", Icon::Paperclip, theme))
                .child(div().flex_1())
                .child(model_picker(model, theme))
                .children(runtime.map(|runtime| pill(runtime, theme)))
                .child(toolbar_button("voice", Icon::Mic, theme))
                .child(
                    div()
                        .id("send")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(32.))
                        .ml(px(4.))
                        .rounded_full()
                        .cursor_pointer()
                        .bg(if can_send { theme.primary } else { theme.muted })
                        .child(Icon::ArrowUp.render(px(16.)).text_color(if can_send {
                            theme.primary_foreground
                        } else {
                            theme.muted_foreground
                        })),
                ),
        );
    let branch = thread
        .and_then(|thread| thread.branch.clone())
        .map(|branch| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .px(px(8.))
                .pt(px(6.))
                .text_size(px(12.))
                .text_color(theme.muted_foreground)
                .child(Icon::GitBranch.render(px(12.)).text_color(theme.icon_muted))
                .child(branch)
        });
    lane(div().flex().flex_col().child(card).children(branch)).pb(px(20.))
}

fn no_messages(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_col()
        .flex_1()
        .items_center()
        .justify_center()
        .gap(px(4.))
        .child(
            div()
                .flex()
                .items_center()
                .justify_center()
                .size(px(40.))
                .mb(px(8.))
                .rounded(px(10.))
                .border_1()
                .border_color(theme.border)
                .bg(theme.card)
                .child(
                    Icon::MessageSquare
                        .render(px(18.))
                        .text_color(theme.foreground),
                ),
        )
        .child(
            div()
                .text_size(px(18.))
                .line_height(px(24.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.foreground)
                .child("No messages yet"),
        )
        .child(
            div()
                .text_size(px(14.))
                .line_height(px(20.))
                .text_color(theme.muted_foreground)
                .child("Send a message to start the conversation."),
        )
}

fn empty_state(theme: &Theme) -> Div {
    div()
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .text_size(px(14.))
        .text_color(theme.muted_foreground)
        .child("Select a thread or start a new one")
}

pub fn render(
    thread: Option<&ThreadView>,
    connection: &ConnectionState,
    editor: Option<Entity<Editor>>,
    can_send: bool,
    theme: &Theme,
) -> Div {
    let body = match thread {
        Some(thread) if thread.entries.is_empty() => no_messages(theme).into_any_element(),
        Some(thread) => div()
            .id("timeline")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .pt(px(16.))
            .children(thread.entries.iter().map(|item| entry(item, theme)))
            .into_any_element(),
        None => empty_state(theme).into_any_element(),
    };
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(theme.background)
        .child(header(thread, connection, theme))
        .child(body)
        .child(composer(thread, editor, can_send, theme))
}
