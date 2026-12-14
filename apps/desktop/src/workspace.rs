use gpui::{div, prelude::*, Context, Entity, SharedString, Window};
use t3_shell_model::store::ShellStore;

use crate::backend::{Command, Update};
use crate::chat;
use crate::editor::{Editor, EditorEvent};
use crate::model::{ConnectionState, SectionKind, SidebarModel, ThreadView};
use crate::projection::{self, Shelves};
use crate::sidebar;
use crate::theme::{Theme, SIDEBAR_WIDTH, UI_FONT};

pub struct Workspace {
    pub sidebar: SidebarModel,
    pub active: Option<SharedString>,
    pub thread: Option<ThreadView>,
    pub connection: ConnectionState,
    pub sidebar_width: gpui::Pixels,
    pub error: Option<SharedString>,
    pub store: ShellStore,
    pub environment: Option<(String, String)>,
    pub shelves: Shelves,
    pub clock: fn() -> i64,
    pub commands: Option<tokio::sync::mpsc::UnboundedSender<Command>>,
    pub thread_items: Vec<serde_json::Value>,
    pub editor: Option<Entity<Editor>>,
    next_request: u64,
}

pub fn message_dispatch(thread_id: &str, text: &str) -> serde_json::Value {
    serde_json::json!({
        "type": "message.dispatch",
        "commandId": uuid::Uuid::new_v4().to_string(),
        "createdBy": "user",
        "creationSource": "web",
        "threadId": thread_id,
        "messageId": uuid::Uuid::new_v4().to_string(),
        "text": text,
        "attachments": [],
        "dispatchMode": { "type": "start_immediately" },
    })
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

impl Workspace {
    pub fn new(sidebar: SidebarModel) -> Self {
        Self {
            sidebar,
            active: None,
            thread: None,
            connection: ConnectionState::Disconnected,
            sidebar_width: SIDEBAR_WIDTH,
            error: None,
            store: ShellStore::new(),
            environment: None,
            shelves: Shelves::default(),
            clock: now_ms,
            commands: None,
            thread_items: Vec::new(),
            editor: None,
            next_request: 0,
        }
    }

    pub fn attach_editor(&mut self, cx: &mut Context<Self>) {
        let theme = cx.global::<Theme>().clone();
        let editor = cx.new(|cx| {
            let mut editor = Editor::new(chat::COMPOSER_PLACEHOLDER, cx);
            editor.text_color = theme.foreground;
            editor.placeholder_color = theme.muted_foreground;
            editor.cursor_color = theme.foreground;
            editor.selection_color = Theme::with_alpha(theme.primary, 0.3);
            editor
        });
        cx.subscribe(&editor, |this, _, event: &EditorEvent, cx| match event {
            EditorEvent::Submit(text) => this.send_message(text.clone(), cx),
        })
        .detach();
        self.editor = Some(editor);
    }

    pub fn send_message(&mut self, text: String, cx: &mut Context<Self>) {
        let (Some(commands), Some(thread_id)) = (&self.commands, self.active_thread_id()) else {
            return;
        };
        self.next_request += 1;
        let _ = commands.send(Command::Request {
            id: self.next_request,
            method: "orchestration.dispatchCommand".into(),
            payload: message_dispatch(&thread_id, &text),
        });
        cx.notify();
    }

    pub fn refresh(&mut self) {
        let Some((id, label)) = &self.environment else {
            return;
        };
        self.sidebar = projection::sidebar(
            &projection::Environment {
                id,
                label,
                store: &self.store,
            },
            &self.shelves,
            self.active.as_deref(),
            (self.clock)(),
        );
        self.thread = self.active.as_ref().and_then(|key| {
            self.sidebar
                .sections
                .iter()
                .flat_map(|section| section.rows.iter())
                .find(|row| &row.key == key)
                .map(|row| ThreadView {
                    project_name: row.project_name.clone(),
                    title: row.title.clone(),
                    branch: row.branch.clone(),
                    ..Default::default()
                })
        });
    }

    pub fn apply(&mut self, update: Update, cx: &mut Context<Self>) {
        match update {
            Update::Connecting { attempt } => {
                self.connection = if attempt == 0 && self.store.snapshot().is_none() {
                    ConnectionState::Connecting
                } else {
                    ConnectionState::Reconnecting { attempt }
                };
            }
            Update::Connected => {
                self.connection = ConnectionState::Connected;
                self.error = None;
            }
            Update::Waiting { attempt, error } => {
                self.connection = ConnectionState::Reconnecting { attempt };
                self.error = Some(error.into());
            }
            Update::Failed(error) => {
                self.connection = ConnectionState::Disconnected;
                self.error = Some(error.into());
            }
            Update::Environment { id, label } => {
                self.environment = Some((id, label));
                self.refresh();
            }
            Update::ShellSubscribed { after } => self.store.begin_subscription(after),
            Update::ThreadSubscribed { after, .. } => {
                if after.is_none() {
                    self.thread_items.clear();
                }
            }
            Update::Thread { thread_id, items } => {
                if self.active_thread_id().as_deref() == Some(thread_id.as_str()) {
                    self.thread_items.extend(items);
                }
            }
            Update::Response { .. } => {}
            Update::Shell(items) => {
                if let Err(error) = self.store.apply_items(&items) {
                    self.error = Some(format!("{error:?}").into());
                }
                self.refresh();
            }
        }
        cx.notify();
    }

    fn active_thread_id(&self) -> Option<SharedString> {
        let key = self.active.as_ref()?;
        self.sidebar
            .sections
            .iter()
            .flat_map(|section| section.rows.iter())
            .find(|row| &row.key == key)
            .map(|row| row.thread_id.clone())
    }

    pub fn select(&mut self, key: SharedString, cx: &mut Context<Self>) {
        if self.active.as_ref() == Some(&key) {
            return;
        }
        self.active = Some(key);
        self.thread_items.clear();
        if let (Some(commands), Some(thread_id)) = (&self.commands, self.active_thread_id()) {
            let _ = commands.send(Command::OpenThread(thread_id.to_string()));
        }
        self.refresh();
        cx.notify();
    }

    pub fn toggle_section(&mut self, kind: SectionKind, cx: &mut Context<Self>) {
        self.shelves.toggle(kind);
        if self.environment.is_none() {
            if let Some(section) = self.sidebar.sections.iter_mut().find(|s| s.kind == kind) {
                section.expanded = !section.expanded;
            }
        }
        self.refresh();
        cx.notify();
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
            .child(chat::render(
                self.thread.as_ref(),
                &self.connection,
                self.editor.clone(),
                &theme,
            ))
    }
}
