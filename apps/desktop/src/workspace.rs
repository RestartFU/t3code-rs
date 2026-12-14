use gpui::{div, prelude::*, Context, SharedString, Window};

use crate::chat;
use crate::model::{ConnectionState, SectionKind, SidebarModel, ThreadView};
use crate::sidebar;
use crate::theme::{Theme, SIDEBAR_WIDTH, UI_FONT};

pub struct Workspace {
    pub sidebar: SidebarModel,
    pub active: Option<SharedString>,
    pub thread: Option<ThreadView>,
    pub connection: ConnectionState,
    pub sidebar_width: gpui::Pixels,
}

impl Workspace {
    pub fn new(sidebar: SidebarModel) -> Self {
        Self {
            sidebar,
            active: None,
            thread: None,
            connection: ConnectionState::Disconnected,
            sidebar_width: SIDEBAR_WIDTH,
        }
    }

    pub fn select(&mut self, key: SharedString, cx: &mut Context<Self>) {
        self.active = Some(key);
        cx.notify();
    }

    pub fn toggle_section(&mut self, kind: SectionKind, cx: &mut Context<Self>) {
        if let Some(section) = self.sidebar.sections.iter_mut().find(|s| s.kind == kind) {
            section.expanded = !section.expanded;
            cx.notify();
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.global::<Theme>().clone();
        let sidebar = sidebar::render(
            &self.sidebar,
            self.active.as_ref(),
            self.sidebar_width,
            &theme,
            cx,
        );
        div()
            .flex()
            .size_full()
            .font_family(UI_FONT)
            .text_color(theme.foreground)
            .bg(theme.background)
            .child(sidebar)
            .child(chat::render(self.thread.as_ref(), &self.connection, &theme))
    }
}
