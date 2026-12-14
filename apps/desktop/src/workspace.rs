use std::sync::Arc;

use gpui::{div, prelude::*, Context, Entity, SharedString, Window};
use t3_shell_model::store::ShellStore;
use t3_thread_model::projection::ThreadProjection;
use t3_thread_model::{
    derive_thread_view, message_dispatch_command, SendMessage, TimelineUiState,
    DISPATCH_COMMAND_METHOD,
};

use crate::backend::{Command, Update};
use crate::chat;
use crate::editor::{Editor, EditorEvent};
use crate::model::{ConnectionState, EnvironmentInfo, SectionKind, SidebarModel, ThreadView};
use crate::projection::{self, Shelves};
use crate::sidebar;
use crate::theme::{Theme, SIDEBAR_WIDTH, UI_FONT};
use crate::timeline;

pub struct Workspace {
    pub sidebar: SidebarModel,
    pub active: Option<SharedString>,
    pub thread: Option<ThreadView>,
    pub connection: ConnectionState,
    pub sidebar_width: gpui::Pixels,
    pub error: Option<SharedString>,
    pub store: ShellStore,
    pub environment: Option<EnvironmentInfo>,
    pub shelves: Shelves,
    pub clock: fn() -> i64,
    pub commands: Option<tokio::sync::mpsc::UnboundedSender<Command>>,
    pub projection: Option<Arc<ThreadProjection>>,
    pub timeline_ui: TimelineUiState,
    pub editor: Option<Entity<Editor>>,
    next_request: u64,
}

pub fn message_dispatch(thread_id: &str, text: &str) -> serde_json::Value {
    message_dispatch_command(&SendMessage {
        command_id: uuid::Uuid::new_v4().to_string(),
        thread_id: thread_id.into(),
        message_id: uuid::Uuid::new_v4().to_string(),
        text: text.into(),
        ..Default::default()
    })
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

pub const DEFAULT_RUNTIME_MODE: &str = "full-access";

pub fn runtime_mode_label(mode: &str) -> &'static str {
    match mode {
        "approval-required" => "Supervised",
        "auto-accept-edits" => "Auto-accept edits",
        "auto" => "Auto",
        "full-access" => "Full access",
        _ => "Supervised",
    }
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
            projection: None,
            timeline_ui: TimelineUiState::default(),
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
        let mut was_empty = true;
        cx.observe(&editor, move |_, editor, cx| {
            let empty = editor.read(cx).is_empty();
            if empty != was_empty {
                was_empty = empty;
                cx.notify();
            }
        })
        .detach();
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
            method: DISPATCH_COMMAND_METHOD.into(),
            payload: message_dispatch(&thread_id, &text),
        });
        cx.notify();
    }

    pub fn refresh(&mut self) {
        let Some(environment) = &self.environment else {
            return;
        };
        self.sidebar = projection::sidebar(
            &projection::Environment {
                id: &environment.id,
                label: &environment.label,
                machine: environment.machine.as_deref(),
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
                    project_monogram: row.project_monogram.clone(),
                    project_color: row.project_color,
                    model_label: row.model.clone(),
                    provider: row.provider.clone(),
                    runtime_mode: row.runtime_mode.clone(),
                    title: row.title.clone(),
                    branch: row.branch.clone(),
                    ..Default::default()
                })
        });
        self.refresh_timeline();
    }

    pub fn refresh_timeline(&mut self) {
        let (Some(thread), Some(projection)) = (self.thread.as_mut(), self.projection.as_ref())
        else {
            return;
        };
        let view = derive_thread_view(projection, &self.timeline_ui, (self.clock)());
        let workspace_root = projection.thread["worktreePath"]
            .as_str()
            .or_else(|| projection.thread["workspaceRoot"].as_str());
        thread.entries = timeline::entries(&view.rows, workspace_root);
        if let Some(model) = projection.thread["modelSelection"]["model"].as_str() {
            thread.model_label = model.to_owned().into();
        }
        if let Some(mode) = projection.thread["runtimeMode"].as_str() {
            thread.runtime_mode = mode.to_owned().into();
        }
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
            Update::Environment { id, label, machine } => {
                self.environment = Some(EnvironmentInfo { id, label, machine });
                self.refresh();
            }
            Update::ShellSubscribed { after } => self.store.begin_subscription(after),
            Update::Thread {
                thread_id,
                projection,
            } => {
                if self.active_thread_id().as_deref() == Some(thread_id.as_str()) {
                    self.projection = projection;
                    self.refresh();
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
        self.projection = None;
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
        let can_send = self
            .editor
            .as_ref()
            .is_some_and(|editor| !editor.read(cx).is_empty());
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
                can_send,
                &theme,
            ))
    }
}
