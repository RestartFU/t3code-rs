use gpui::{
    div, point, prelude::*, px, relative, AnyElement, App, BoxShadow, ClickEvent, Div, Entity,
    FontWeight, Hsla, SharedString, Stateful, Window,
};
use t3_provider_model::{BannerVariant, ProviderStatusBanner};

use crate::assets::Icon;
use crate::chrome::{no_drag, DragState};
use crate::editor::Editor;
use crate::markdown::{self, Palette};
use crate::model::{ConnectionState, Disclosure, ThreadView, TimelineEntry};
use crate::sidebar;
use crate::theme::{Appearance, TextScale, Theme, HEADER_HEIGHT, LANE_WIDTH, MONO_FONT};
use crate::workspace::runtime_mode_label;
use t3_backend::draft::DEFAULT_RUNTIME_MODE;

pub type Action = std::rc::Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>;

pub struct Chrome<'a> {
    pub drag: &'a DragState,
    pub controls: Option<AnyElement>,
    pub sidebar_toggle: Option<AnyElement>,
}

pub type ToggleAction = std::rc::Rc<dyn Fn(&Disclosure, &mut Window, &mut App)>;

pub struct Actions {
    pub dismiss_banner: Action,
    pub send: Action,
    pub toggle: ToggleAction,
}

pub const COMPOSER_PLACEHOLDER: &str = "Ask anything. @ files, $ skills, / commands";

fn header(
    thread: Option<&ThreadView>,
    connection: &ConnectionState,
    chrome: Chrome,
    theme: &Theme,
) -> Stateful<Div> {
    let crumbs = match thread {
        Some(thread) => div()
            .flex()
            .items_center()
            .min_w_0()
            .text_sm_lh()
            .font_weight(FontWeight::MEDIUM)
            .child(sidebar::project_badge(
                &thread.project_monogram,
                thread.project_color,
                14.,
                theme,
            ))
            .child(
                div()
                    .flex_none()
                    .ml(px(6.))
                    .text_color(theme.muted_foreground)
                    .child(thread.project_name.clone()),
            )
            .child(
                div()
                    .px(px(12.))
                    .font_weight(FontWeight::NORMAL)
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
    let toggle = chrome.sidebar_toggle.map(|toggle| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .pl(px(10.))
            .pr(px(2.))
            .child(toggle)
    });
    let bar = div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .h_full()
        .pl(px(20.))
        .pr(px(13.))
        .gap(px(4.))
        .child(crumbs)
        .child(div().flex_1())
        .children(connection_label.map(|label| {
            div()
                .text_xs_lh()
                .text_color(theme.muted_foreground)
                .child(label)
        }))
        .child(toolbar_button(
            "toggle-plan",
            Icon::SquareMenu,
            Theme::with_alpha(theme.foreground, 0.8),
            theme,
        ))
        .child(toolbar_button(
            "toggle-terminal",
            Icon::PanelBottom,
            Theme::with_alpha(theme.foreground, 0.8),
            theme,
        ))
        .child(toolbar_button(
            "toggle-panel",
            Icon::PanelRight,
            Theme::with_alpha(theme.foreground, 0.8),
            theme,
        ));
    crate::chrome::titlebar(div().id("chat-header"), chrome.drag)
        .flex()
        .flex_none()
        .items_center()
        .h(HEADER_HEIGHT)
        .children(toggle)
        .child(bar)
        .children(chrome.controls)
}

fn toolbar_button(id: &'static str, icon: Icon, color: Hsla, theme: &Theme) -> Stateful<Div> {
    no_drag(div().id(id))
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(theme.accent))
        .child(icon.render(px(16.)).text_color(color))
}

fn attach_button(theme: &Theme) -> impl IntoElement {
    div()
        .id("attach")
        .flex()
        .items_center()
        .justify_center()
        .size(px(28.))
        .rounded_md()
        .cursor_pointer()
        .hover(|style| style.bg(theme.accent))
        .child(
            Icon::Paperclip
                .render(px(16.))
                .relative()
                .top(px(1.))
                .text_color(theme.muted_foreground),
        )
}

fn lane(child: impl IntoElement) -> Div {
    div()
        .flex()
        .justify_center()
        .w_full()
        .px(px(20.))
        .child(div().w_full().min_w_0().max_w(LANE_WIDTH).child(child))
}

fn disclosure(
    index: usize,
    toggle: &Option<(Disclosure, bool)>,
    row: Div,
    on_toggle: &ToggleAction,
) -> AnyElement {
    let Some((target, _)) = toggle.clone() else {
        return row.into_any_element();
    };
    let on_toggle = on_toggle.clone();
    row.id(("disclosure", index))
        .cursor_pointer()
        .on_click(move |_, window, cx| on_toggle(&target, window, cx))
        .into_any_element()
}

fn entry(
    index: usize,
    entry: &TimelineEntry,
    on_toggle: &ToggleAction,
    theme: &Theme,
) -> AnyElement {
    match entry {
        TimelineEntry::User { document, time } => lane(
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
                        .text_sm_lh()
                        .line_height(px(22.))
                        .text_color(theme.foreground)
                        .child(markdown::render(
                            &format!("user-{index}"),
                            document,
                            &Palette::new(theme, theme.foreground),
                        )),
                )
                .child(
                    div()
                        .text_xs_lh()
                        .text_color(theme.muted_foreground)
                        .child(time.clone()),
                ),
        )
        .py(px(8.))
        .into_any_element(),
        TimelineEntry::Assistant { document } => {
            let color = Theme::with_alpha(theme.foreground, 0.9);
            lane(
                div()
                    .text_sm_lh()
                    .line_height(px(22.75))
                    .text_color(color)
                    .child(markdown::render(
                        &format!("assistant-{index}"),
                        document,
                        &Palette::new(theme, color),
                    )),
            )
            .py(px(8.))
            .into_any_element()
        }
        TimelineEntry::Work {
            label,
            detail,
            toggle,
        } => disclosure(
            index,
            toggle,
            lane(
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
                    .children((!label.is_empty()).then(|| {
                        div()
                            .text_color(theme.secondary_label)
                            .min_w_0()
                            .truncate()
                            .child(label.clone())
                    }))
                    .children(detail.clone().map(|detail| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(MONO_FONT)
                            .text_xs_lh()
                            .text_color(theme.muted_foreground)
                            .child(detail)
                    })),
            ),
            on_toggle,
        ),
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
        TimelineEntry::WorkedFor { label, toggle } => disclosure(
            index,
            toggle,
            lane(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .h(px(28.))
                    .text_size(px(13.))
                    .text_color(theme.secondary_label)
                    .child(
                        (if toggle.as_ref().is_some_and(|(_, expanded)| *expanded) {
                            Icon::ChevronDown
                        } else {
                            Icon::ChevronRight
                        })
                        .render(px(14.))
                        .text_color(theme.icon_muted),
                    )
                    .child(label.clone())
                    .child(div().flex_1().h(px(1.)).bg(theme.border)),
            )
            .py(px(4.)),
            on_toggle,
        ),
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
        .text_xs_lh()
        .text_color(theme.muted_foreground)
        .child(label)
        .child(
            Icon::ChevronDown
                .render(px(12.))
                .text_color(theme.icon_muted),
        )
}

fn unavailable_badge(theme: &Theme) -> Div {
    let background = match theme.appearance {
        Appearance::Dark => Theme::with_alpha(theme.input, 0.32 * theme.input.a),
        Appearance::Light => theme.background,
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(16.))
        .px(px(3.))
        .rounded(px(4.))
        .border_1()
        .border_color(theme.input)
        .bg(background)
        .text_size(px(10.))
        .line_height(px(10.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.foreground)
        .child("Unavailable")
}

fn model_picker(thread: Option<&ThreadView>, theme: &Theme) -> Div {
    let (provider, model, unavailable) = match thread {
        Some(thread) => (
            thread.provider.clone(),
            thread.model_label.clone(),
            thread.model_unavailable,
        ),
        None => (SharedString::default(), "Choose model".into(), false),
    };
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(28.))
        .px(px(9.))
        .rounded(px(8.))
        .text_sm_lh()
        .font_weight(FontWeight::MEDIUM)
        .text_color(Theme::with_alpha(theme.foreground, 0.8))
        .child(
            sidebar::provider_icon(&provider)
                .render(px(16.))
                .text_color(theme.muted_foreground),
        )
        .child(model)
        .children(unavailable.then(|| unavailable_badge(theme)))
}

fn composer(
    thread: Option<&ThreadView>,
    editor: Option<Entity<Editor>>,
    can_send: bool,
    send: Action,
    theme: &Theme,
) -> Div {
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
                .text_sm_lh()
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
                .gap(px(8.))
                .px(px(8.))
                .pb(px(8.))
                .child(attach_button(theme))
                .child(div().flex_1())
                .child(model_picker(thread, theme))
                .children(runtime.map(|runtime| pill(runtime, theme)))
                .child(toolbar_button(
                    "voice",
                    Icon::Mic,
                    theme.muted_foreground,
                    theme,
                ))
                .child(
                    div()
                        .id("send")
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(32.))
                        .rounded_full()
                        .when(can_send, |button| {
                            button
                                .cursor_pointer()
                                .on_click(move |event, window, cx| send(event, window, cx))
                        })
                        .bg(if can_send {
                            theme.primary
                        } else {
                            theme.send_idle
                        })
                        .child(Icon::SendArrow.render(px(14.)).text_color(if can_send {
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
                .text_xs_lh()
                .text_color(theme.muted_foreground)
                .child(Icon::GitBranch.render(px(12.)).text_color(theme.icon_muted))
                .child(branch)
        });
    lane(div().flex().flex_col().child(card).children(branch)).pb(px(20.))
}

fn backdrop(icon: Icon, color: gpui::Hsla) -> impl IntoElement {
    div()
        .absolute()
        .left(px(-10.))
        .top(px(-10.))
        .child(icon.render(px(56.)).h(px(50.)).text_color(color))
}

fn no_messages(theme: &Theme) -> Div {
    let media = div()
        .relative()
        .size(px(36.))
        .child(backdrop(Icon::EmptyCardLeftFill, theme.card))
        .child(backdrop(Icon::EmptyCardLeftStroke, theme.border))
        .child(backdrop(Icon::EmptyCardRightFill, theme.card))
        .child(backdrop(Icon::EmptyCardRightStroke, theme.border))
        .child(
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(6.))
                .border_1()
                .border_color(theme.border)
                .bg(theme.card)
                .child(
                    Icon::MessageSquare
                        .render(px(18.))
                        .text_color(theme.foreground),
                ),
        );
    div()
        .flex()
        .flex_col()
        .flex_1()
        .items_center()
        .justify_center()
        .pb(px(8.))
        .child(media)
        .child(
            div()
                .mt(px(16.))
                .text_size(px(17.))
                .line_height(px(24.))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(theme.main_foreground)
                .child("No messages yet"),
        )
        .child(
            div()
                .mt(px(4.))
                .text_size(px(13.))
                .line_height(px(18.))
                .text_color(theme.muted_foreground)
                .child("Send a message to start the conversation."),
        )
}

fn banner_button(label: String, theme: &Theme) -> Div {
    div()
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .h(px(24.))
        .px(px(7.))
        .rounded(px(8.))
        .border_1()
        .border_color(theme.primary)
        .bg(theme.primary)
        .shadow(vec![BoxShadow {
            color: Theme::with_alpha(theme.primary, 0.24),
            offset: point(px(0.), px(1.)),
            blur_radius: px(2.),
            spread_radius: px(0.),
            inset: false,
        }])
        .text_xs_lh()
        .line_height(px(16.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme.primary_foreground)
        .cursor_pointer()
        .child(
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .bottom_0()
                .rounded(px(7.))
                .border_t_1()
                .border_color(Theme::with_alpha(gpui::white(), 0.16)),
        )
        .child(label)
}

fn banner(banner: &ProviderStatusBanner, on_dismiss: Action, theme: &Theme) -> Div {
    let (title, body, tint, title_color, body_color) = match banner {
        ProviderStatusBanner::Setup {
            title,
            description,
            button,
            ..
        } => (
            title.clone(),
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.))
                .child(description.clone())
                .child(banner_button(button.clone(), theme)),
            None,
            theme.foreground,
            theme.muted_foreground,
        ),
        ProviderStatusBanner::Status {
            variant,
            title,
            message,
            refresh_label,
            ..
        } => {
            let (tint, foreground) = match variant {
                BannerVariant::Warning => (theme.warning, theme.warning_foreground),
                BannerVariant::Error => (theme.error, theme.error_foreground),
            };
            (
                title.clone(),
                div()
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .child(message.clone())
                    .child(
                        div().flex().justify_end().child(
                            div()
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .h(px(24.))
                                .px(px(7.))
                                .rounded(px(8.))
                                .border_1()
                                .border_color(theme.input)
                                .text_xs_lh()
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(theme.foreground)
                                .child(refresh_label.clone()),
                        ),
                    ),
                Some(tint),
                foreground,
                Theme::with_alpha(foreground, 0.8),
            )
        }
    };
    let background = Theme::with_alpha(theme.background, 0.8);
    let row = div()
        .flex()
        .gap(px(8.))
        .items_start()
        .min_h(px(24.))
        .pt(px(2.))
        .child(
            div()
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .w(px(16.))
                .h(px(20.))
                .child(
                    Icon::Info
                        .render(px(16.))
                        .text_color(tint.unwrap_or(theme.muted_foreground)),
                ),
        )
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .min_w_0()
                .child(
                    div()
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(title_color)
                        .child(title),
                )
                .child(body.text_color(body_color)),
        )
        .child(
            div().flex().flex_none().items_center().h(px(20.)).child(
                div()
                    .id("dismiss-banner")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(24.))
                    .rounded(px(8.))
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.accent))
                    .on_click(move |event, window, cx| on_dismiss(event, window, cx))
                    .child(Icon::X.render(px(14.)).text_color(theme.muted_foreground)),
            ),
        );
    div()
        .px(px(14.))
        .py(px(12.))
        .rounded(px(12.))
        .border_1()
        .border_color(tint.map_or(theme.border, |tint| Theme::with_alpha(tint, 0.32)))
        .bg(background)
        .text_sm_lh()
        .line_height(px(20.))
        .child(row)
}

pub struct Notice {
    pub text: SharedString,
    pub error: bool,
}

fn empty_state(notice: Option<Notice>, theme: &Theme) -> Div {
    let placeholder = div()
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .text_sm_lh()
        .text_color(theme.muted_foreground);
    match notice {
        None => placeholder.child("Select a thread or start a new one"),
        Some(Notice { text, error: false }) => placeholder.child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(Icon::Loader.render(px(14.)).text_color(theme.icon_muted))
                .child(text),
        ),
        Some(Notice { text, error: true }) => placeholder.child(
            div()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(6.))
                .max_w(px(480.))
                .px(px(20.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .text_color(theme.error_foreground)
                        .child(
                            Icon::CircleAlert
                                .render(px(14.))
                                .text_color(theme.error_foreground),
                        )
                        .child("Couldn't connect to the T3 Code server"),
                )
                .child(div().text_xs_lh().text_center().child(text)),
        ),
    }
}

pub struct Status<'a> {
    pub connection: &'a ConnectionState,
    pub notice: Option<Notice>,
}

pub fn render(
    thread: Option<&ThreadView>,
    status: Status,
    editor: Option<Entity<Editor>>,
    can_send: bool,
    actions: Actions,
    chrome: Chrome,
    theme: &Theme,
) -> Div {
    let lane = thread
        .and_then(|thread| thread.banner.as_ref())
        .map(|item| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .right_0()
                .flex()
                .justify_center()
                .px(px(16.))
                .pt(px(12.))
                .child(banner(item, actions.dismiss_banner.clone(), theme))
        });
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
            .children(
                thread
                    .entries
                    .iter()
                    .enumerate()
                    .map(|(index, item)| entry(index, item, &actions.toggle, theme)),
            )
            .into_any_element(),
        None => empty_state(status.notice, theme).into_any_element(),
    };
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .h_full()
        .bg(theme.background)
        .child(header(thread, status.connection, chrome, theme))
        .child(
            div()
                .relative()
                .flex()
                .flex_col()
                .flex_1()
                .min_h_0()
                .child(body)
                .child(composer(thread, editor, can_send, actions.send, theme))
                .children(lane),
        )
}
