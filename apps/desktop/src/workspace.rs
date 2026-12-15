use std::sync::Arc;

use gpui::{div, prelude::*, px, Context, Entity, SharedString, Window};
use t3_provider_model::{
    derive_composer_provider_view, get_provider_status_dismissal_key, provider_status_banner,
    ComposerContext, ComposerModelControl, ComposerThread, DismissedProviderStatusBanners,
    ModelSelection,
};
use t3_shell_model::store::ShellStore;
use t3_thread_model::projection::ThreadProjection;
use t3_thread_model::{
    derive_thread_view, message_dispatch_command, SendMessage, TimelineUiState,
    DISPATCH_COMMAND_METHOD,
};

use crate::assets::Icon;
use crate::backend::{Command, Update};
use crate::chat;
use crate::chrome::{self, DragState};
use crate::draft::{self, Draft};
use crate::editor::{Editor, EditorEvent};
use crate::model::{
    ConnectionState, Disclosure, EnvironmentInfo, SectionKind, SidebarModel, ThreadView,
};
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
    pub startup: Option<SharedString>,
    pub store: ShellStore,
    pub environment: Option<EnvironmentInfo>,
    pub shelves: Shelves,
    pub clock: fn() -> i64,
    pub commands: Option<tokio::sync::mpsc::UnboundedSender<Command>>,
    pub projection: Option<Arc<ThreadProjection>>,
    pub timeline_ui: TimelineUiState,
    pub editor: Option<Entity<Editor>>,
    pub server_config: Option<Arc<serde_json::Value>>,
    pub dismissed_banners: DismissedProviderStatusBanners,
    pub sidebar_open: bool,
    pub draft: Option<Draft>,
    pub pending_open: Option<String>,
    drag: DragState,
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

fn model_selection(value: &serde_json::Value) -> Option<ModelSelection> {
    Some(ModelSelection::new(
        value["instanceId"].as_str()?,
        value["model"].as_str()?,
    ))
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
            startup: None,
            store: ShellStore::new(),
            environment: None,
            shelves: Shelves::default(),
            clock: now_ms,
            commands: None,
            projection: None,
            timeline_ui: TimelineUiState::default(),
            editor: None,
            server_config: None,
            dismissed_banners: DismissedProviderStatusBanners::default(),
            sidebar_open: true,
            draft: None,
            pending_open: None,
            drag: DragState::default(),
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
        if let (Some(commands), Some(draft)) = (&self.commands, &self.draft) {
            self.next_request += 1;
            let _ = commands.send(Command::Request {
                id: self.next_request,
                method: draft::LAUNCH_THREAD_METHOD.into(),
                payload: draft::launch_thread(draft, &text),
            });
            self.pending_open = Some(draft.thread_id.clone());
            cx.notify();
            return;
        }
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
        if self.thread.is_none() {
            self.thread = self.draft_view();
        }
        self.refresh_timeline();
        self.refresh_provider();
    }

    pub fn refresh_provider(&mut self) {
        let Some(thread_id) = self.active_thread_id() else {
            return;
        };
        let Some(shell) = self
            .store
            .threads()
            .iter()
            .find(|thread| thread.id == thread_id.as_ref())
        else {
            return;
        };
        let null = serde_json::Value::Null;
        let config = self.server_config.as_deref().unwrap_or(&null);
        let providers = config["providers"].as_array().map(Vec::as_slice);
        let project_default = self
            .store
            .projects()
            .iter()
            .find(|project| project.id == shell.project_id)
            .and_then(|project| project.raw.get("defaultModelSelection"))
            .and_then(model_selection);
        let runtime = shell
            .raw
            .get("runtime")
            .filter(|runtime| !runtime.is_null());
        let composer_thread = ComposerThread {
            model_selection: Some(ModelSelection::new(
                shell.model_selection.instance_id.clone(),
                shell.model_selection.model.clone(),
            )),
            started: shell.latest_run_id.is_some() || shell.item_count > 0 || runtime.is_some(),
            runtime_provider_instance_id: runtime
                .and_then(|runtime| runtime["providerInstanceId"].as_str())
                .map(str::to_owned),
            runtime_provider_name: runtime
                .and_then(|runtime| runtime["providerName"].as_str())
                .map(str::to_owned),
            supports_provider_handoff: false,
        };
        let view = derive_composer_provider_view(ComposerContext {
            providers,
            settings: &config["settings"],
            project_id: Some(&shell.project_id),
            project_default_model_selection: project_default.as_ref(),
            thread: Some(&composer_thread),
        });
        let environment = self.environment.as_ref();
        let status = view.active_provider_status.as_ref();
        let dismissal_key =
            get_provider_status_dismissal_key(environment.map(|env| env.id.as_str()), status);
        let Some(thread) = self.thread.as_mut() else {
            return;
        };
        if let ComposerModelControl::Picker(trigger) = &view.control {
            thread.model_label = trigger.title.clone().into();
            thread.model_unavailable = trigger.show_unavailable_badge;
            if let Some(provider) = &trigger.provider {
                thread.provider = provider.driver_kind.clone().into();
            }
        }
        thread.banner = if self
            .dismissed_banners
            .is_dismissed(dismissal_key.as_deref())
        {
            None
        } else {
            provider_status_banner(status, environment.map(|env| env.label.as_str()), true)
        };
        thread.banner_dismissal_key = dismissal_key;
    }

    pub fn dismiss_banner(&mut self, cx: &mut Context<Self>) {
        let key = self
            .thread
            .as_ref()
            .and_then(|thread| thread.banner_dismissal_key.clone());
        if self.dismissed_banners.dismiss(key.as_deref()) {
            self.refresh();
            cx.notify();
        }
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
        if let Some(mode) = projection.thread["runtimeMode"].as_str() {
            thread.runtime_mode = mode.to_owned().into();
        }
    }

    fn notice(&self) -> Option<chat::Notice> {
        if self.connection == ConnectionState::Connected {
            return None;
        }
        if let Some(error) = &self.error {
            return Some(chat::Notice {
                text: error.clone(),
                error: true,
            });
        }
        self.startup
            .clone()
            .map(|text| chat::Notice { text, error: false })
    }

    pub fn apply(&mut self, update: Update, cx: &mut Context<Self>) {
        match update {
            Update::Preparing(label) => self.startup = Some(label.into()),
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
                self.startup = None;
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
            Update::Config(config) => {
                self.server_config = Some(config);
                self.refresh();
            }
            Update::Shell(items) => {
                if let Err(error) = self.store.apply_items(&items) {
                    self.error = Some(format!("{error:?}").into());
                }
                self.refresh();
                self.open_launched_thread(cx);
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
        self.draft = None;
        self.pending_open = None;
        self.active = Some(key);
        self.projection = None;
        if let (Some(commands), Some(thread_id)) = (&self.commands, self.active_thread_id()) {
            let _ = commands.send(Command::OpenThread(thread_id.to_string()));
        }
        self.refresh();
        cx.notify();
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        cx.notify();
    }

    pub fn send_from_composer(&mut self, cx: &mut Context<Self>) {
        if let Some(editor) = &self.editor {
            editor.update(cx, |editor, cx| editor.submit_text(cx));
        }
    }

    pub fn new_thread(&mut self, cx: &mut Context<Self>) {
        let threads = self.store.threads();
        let current = self.active_thread_id().and_then(|id| {
            threads
                .iter()
                .find(|thread| thread.id == id.as_ref())
                .map(|thread| thread.project_id.clone())
        });
        let Some(project_id) = current
            .or_else(|| threads.first().map(|thread| thread.project_id.clone()))
            .or_else(|| {
                self.store
                    .projects()
                    .first()
                    .map(|project| project.id.clone())
            })
        else {
            return;
        };
        let source = threads
            .iter()
            .find(|thread| thread.project_id == project_id);
        let project_default = self
            .store
            .projects()
            .iter()
            .find(|project| project.id == project_id)
            .and_then(|project| project.raw.get("defaultModelSelection"))
            .filter(|selection| !selection.is_null())
            .cloned();
        let model_selection = project_default.or_else(|| {
            source
                .and_then(|thread| thread.raw.get("modelSelection"))
                .filter(|selection| !selection.is_null())
                .cloned()
        });
        let runtime_mode = source
            .map(|thread| thread.runtime_mode.clone())
            .unwrap_or_else(|| DEFAULT_RUNTIME_MODE.to_owned());
        self.draft = Some(Draft {
            thread_id: uuid::Uuid::new_v4().to_string(),
            project_id,
            model_selection,
            runtime_mode,
        });
        self.pending_open = None;
        self.active = None;
        self.projection = None;
        let _ = self
            .commands
            .as_ref()
            .map(|commands| commands.send(Command::CloseThread));
        self.refresh();
        cx.notify();
    }

    fn open_launched_thread(&mut self, cx: &mut Context<Self>) {
        let Some(pending) = self.pending_open.clone() else {
            return;
        };
        let key = self
            .sidebar
            .sections
            .iter()
            .flat_map(|section| section.rows.iter())
            .find(|row| row.thread_id.as_ref() == pending)
            .map(|row| row.key.clone());
        if let Some(key) = key {
            self.pending_open = None;
            self.draft = None;
            self.select(key, cx);
        }
    }

    fn draft_view(&self) -> Option<ThreadView> {
        let draft = self.draft.as_ref()?;
        let project_name = self
            .store
            .projects()
            .iter()
            .find(|project| project.id == draft.project_id)
            .map(|project| project.title.clone())
            .unwrap_or_default();
        let identity = t3_shell_model::project_identity::derive_project_identity(&project_name);
        let selection = draft.model_selection.as_ref();
        Some(ThreadView {
            project_name: project_name.into(),
            project_monogram: identity.monogram.into(),
            project_color: identity.color,
            title: draft::NEW_THREAD_TITLE.into(),
            model_label: selection
                .and_then(|selection| selection["model"].as_str())
                .unwrap_or_default()
                .to_owned()
                .into(),
            provider: selection
                .and_then(|selection| selection["instanceId"].as_str())
                .unwrap_or_default()
                .to_owned()
                .into(),
            runtime_mode: draft.runtime_mode.clone().into(),
            ..Default::default()
        })
    }

    pub fn toggle_disclosure(&mut self, target: &Disclosure, cx: &mut Context<Self>) {
        let (set, id) = match target {
            Disclosure::Run(id) => (&mut self.timeline_ui.expanded_run_ids, id),
            Disclosure::Attempt(id) => (&mut self.timeline_ui.expanded_attempt_ids, id),
            Disclosure::Group(id) => (&mut self.timeline_ui.expanded_work_group_ids, id),
        };
        if !set.remove(id) {
            set.insert(id.clone());
        }
        self.refresh_timeline();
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::text::set_scale(window.scale_factor());
        let theme = cx.global::<Theme>().clone();
        let can_send = self
            .editor
            .as_ref()
            .is_some_and(|editor| !editor.read(cx).is_empty());
        let sidebar = self.sidebar_open.then(|| {
            sidebar::render(
                &self.sidebar,
                self.active.as_ref(),
                self.sidebar_width,
                &self.drag,
                &theme,
                cx,
            )
        });
        let sidebar_toggle = (!self.sidebar_open).then(|| {
            chrome::no_drag(
                div()
                    .id("toggle-sidebar")
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(28.))
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|style| style.bg(theme.accent))
                    .child(
                        Icon::PanelLeft
                            .render(px(16.))
                            .text_color(theme.muted_foreground),
                    ),
            )
            .on_click(cx.listener(|this, _, _, cx| this.toggle_sidebar(cx)))
            .into_any_element()
        });
        let chrome = chat::Chrome {
            drag: &self.drag,
            controls: chrome::window_controls(window, &theme),
            sidebar_toggle,
        };
        let actions = chat::Actions {
            dismiss_banner: std::rc::Rc::new(cx.listener(|this, _, _, cx| this.dismiss_banner(cx))),
            send: std::rc::Rc::new(cx.listener(|this, _, _, cx| this.send_from_composer(cx))),
            toggle: std::rc::Rc::new(
                cx.listener(|this, target: &Disclosure, _, cx| this.toggle_disclosure(target, cx)),
            ),
        };
        div()
            .relative()
            .flex()
            .size_full()
            .font_family(UI_FONT)
            .text_color(theme.foreground)
            .bg(theme.background)
            .children(sidebar)
            .child(chat::render(
                self.thread.as_ref(),
                chat::Status {
                    connection: &self.connection,
                    notice: self.notice(),
                },
                self.editor.clone(),
                can_send,
                actions,
                chrome,
                &theme,
            ))
            .children(chrome::resize_handles(window))
    }
}
