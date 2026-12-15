mod markdown;
mod pairing;
mod view;

use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use t3_backend::draft::{self, Draft};
use t3_backend::{Client, Command, Handle, Target, Update};
use t3_client_core::connection::{ClientInfo, Environment};
use t3_client_core::http::{Credential, Http, Scheme};
use t3_client_core::local::now_ms;
use t3_shell_model::sections::{sections, Shelves};
use t3_shell_model::store::ShellStore;
use t3_shell_model::thread_shell::EnvironmentShellInput;
use t3_thread_model::commands::{interrupt_run_command, stop_thread_command};
use t3_thread_model::projection::ThreadProjection;
use t3_thread_model::{
    approval_response_command, derive_thread_view, message_dispatch_command,
    user_input_response_command, ApprovalDecision, SendMessage, TimelineUiState,
    DISPATCH_COMMAND_METHOD,
};
use tokio::sync::mpsc::UnboundedSender;

pub use markdown::*;
pub use pairing::*;
pub use view::*;

uniffi::setup_scaffolding!();

const CLIENT_LABEL: &str = "t3code-rs mobile";
const SETTLED_PAGE: usize = 25;

#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum CoreError {
    #[error("{reason}")]
    Failed { reason: String },
}

impl From<anyhow::Error> for CoreError {
    fn from(error: anyhow::Error) -> Self {
        Self::Failed {
            reason: format!("{error:#}"),
        }
    }
}

#[uniffi::export(with_foreign)]
pub trait Observer: Send + Sync {
    /// Something in `home`, `thread` or `take_notice` may have changed.
    fn changed(&self);
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SavedEnvironment {
    id: String,
    label: String,
    machine: Option<String>,
    address: String,
    token: String,
}

struct Connected {
    saved: SavedEnvironment,
    generation: u64,
    store: ShellStore,
    config: Option<Arc<Value>>,
    connection: Connection,
    error: Option<String>,
    commands: UnboundedSender<Command>,
}

struct Open {
    environment_id: String,
    thread_id: String,
    draft: Option<Draft>,
    launching: bool,
    projection: Option<Arc<ThreadProjection>>,
    ui: TimelineUiState,
    unsent: Option<String>,
}

#[derive(Default)]
struct State {
    environments: Vec<Connected>,
    shelves: Shelves,
    open: Option<Open>,
    notice: Option<String>,
    requests: HashMap<u64, Option<(String, String)>>,
    next_request: u64,
    next_generation: u64,
}

impl State {
    fn environment(&self, id: &str) -> Option<&Connected> {
        self.environments.iter().find(|entry| entry.saved.id == id)
    }

    fn saved(&self) -> String {
        let saved: Vec<&SavedEnvironment> =
            self.environments.iter().map(|entry| &entry.saved).collect();
        serde_json::to_string(&saved).expect("saved environments are plain data")
    }

    fn request(
        &mut self,
        environment_id: &str,
        method: &str,
        payload: Value,
        sent: Option<(String, String)>,
    ) {
        let Some(commands) = self
            .environment(environment_id)
            .map(|entry| entry.commands.clone())
        else {
            return;
        };
        self.next_request += 1;
        self.requests.insert(self.next_request, sent);
        let _ = commands.send(Command::Request {
            id: self.next_request,
            method: method.to_owned(),
            payload,
        });
    }

    fn dispatch(&mut self, environment_id: &str, command: Value) {
        self.request(environment_id, DISPATCH_COMMAND_METHOD, command, None);
    }

    fn apply(&mut self, environment_id: &str, generation: u64, update: Update) -> bool {
        let Some(entry) = self
            .environments
            .iter_mut()
            .find(|entry| entry.saved.id == environment_id && entry.generation == generation)
        else {
            return false;
        };
        match update {
            Update::Environment { label, machine, .. } => {
                entry.saved.label = label;
                entry.saved.machine = machine;
            }
            Update::Preparing(_) => {}
            Update::Connecting { attempt } => {
                entry.connection = if attempt == 0 && entry.store.snapshot().is_none() {
                    Connection::Connecting
                } else {
                    Connection::Reconnecting
                };
            }
            Update::Connected => {
                entry.connection = Connection::Connected;
                entry.error = None;
            }
            Update::Waiting { error, .. } => {
                entry.connection = Connection::Reconnecting;
                entry.error = Some(error);
            }
            Update::Failed(error) => {
                entry.connection = Connection::Failed;
                entry.error = Some(error);
            }
            Update::ShellSubscribed { after } => entry.store.begin_subscription(after),
            Update::Shell(items) => {
                if let Err(error) = entry.store.apply_items(&items) {
                    entry.error = Some(format!("{error:?}"));
                }
                self.open_launched();
            }
            Update::Config(config) => entry.config = Some(config),
            Update::Thread {
                thread_id,
                projection,
            } => {
                if let Some(open) = self.open.as_mut().filter(|open| {
                    open.environment_id == environment_id && open.thread_id == thread_id
                }) {
                    open.projection = projection;
                }
            }
            Update::Response { id, result } => {
                let sent = self.requests.remove(&id).flatten();
                if let Err(error) = result {
                    self.notice = Some(error);
                    if let (Some((thread_id, text)), Some(open)) = (sent, self.open.as_mut()) {
                        if open.thread_id == thread_id {
                            open.unsent = Some(text);
                            open.launching = false;
                        }
                    }
                }
            }
        }
        true
    }

    fn open_launched(&mut self) {
        let Some(open) = self.open.as_mut().filter(|open| open.launching) else {
            return;
        };
        let Some(entry) = self
            .environments
            .iter()
            .find(|entry| entry.saved.id == open.environment_id)
        else {
            return;
        };
        let listed = entry
            .store
            .threads()
            .iter()
            .any(|thread| thread.id == open.thread_id);
        if listed {
            open.launching = false;
            open.draft = None;
            let _ = entry
                .commands
                .send(Command::OpenThread(open.thread_id.clone()));
        }
    }

    fn close_open(&mut self) {
        if let Some(open) = self.open.take() {
            if let Some(entry) = self.environment(&open.environment_id) {
                let _ = entry.commands.send(Command::CloseThread);
            }
        }
    }
}

struct Shared {
    state: Mutex<State>,
    observer: Arc<dyn Observer>,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Everything the app shows and does. Reads are snapshots; `Observer::changed` says when to read.
#[derive(uniffi::Object)]
pub struct Core {
    shared: Arc<Shared>,
    client: Client,
}

fn command_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

impl Core {
    fn connect(&self, saved: SavedEnvironment) -> anyhow::Result<()> {
        let environment = Environment {
            http: Http::new(url::Url::parse(&saved.address)?)?,
            environment_id: saved.id.clone(),
            label: saved.label.clone(),
            machine: saved.machine.clone(),
            credential: Credential {
                token: saved.token.clone(),
                scheme: Scheme::Bearer,
            },
            key: None,
            client: self.client.info.clone(),
        };
        let Handle {
            mut updates,
            commands,
        } = t3_backend::spawn(Target::Paired(Arc::new(environment)), self.client.clone());
        let id = saved.id.clone();
        let mut state = self.shared.state();
        state.next_generation += 1;
        let generation = state.next_generation;
        let entry = Connected {
            saved,
            generation,
            store: ShellStore::new(),
            config: None,
            connection: Connection::Connecting,
            error: None,
            commands,
        };
        match state
            .environments
            .iter_mut()
            .find(|entry| entry.saved.id == id)
        {
            Some(existing) => *existing = entry,
            None => state.environments.push(entry),
        }
        drop(state);
        let shared = self.shared.clone();
        std::thread::Builder::new()
            .name("t3-updates".into())
            .spawn(move || {
                while let Some(update) = updates.blocking_recv() {
                    if !shared.state().apply(&id, generation, update) {
                        return;
                    }
                    shared.observer.changed();
                }
            })?;
        Ok(())
    }

    fn changed(&self) {
        self.shared.observer.changed();
    }

    fn with_open(&self, act: impl FnOnce(&mut State, &str, &str)) {
        let mut state = self.shared.state();
        if let Some((environment_id, thread_id)) = state
            .open
            .as_ref()
            .filter(|open| open.draft.is_none())
            .map(|open| (open.environment_id.clone(), open.thread_id.clone()))
        {
            act(&mut state, &environment_id, &thread_id);
        }
        drop(state);
        self.changed();
    }
}

#[uniffi::export]
impl Core {
    /// `saved` is what `saved` returned last time, or empty on first launch.
    #[uniffi::constructor]
    pub fn new(
        saved: String,
        app_version: String,
        tablet: bool,
        observer: Arc<dyn Observer>,
    ) -> Arc<Self> {
        let core = Self {
            shared: Arc::new(Shared {
                state: Mutex::default(),
                observer,
            }),
            client: Client {
                info: ClientInfo {
                    surface: "mobile",
                    app_version,
                    device_type: if tablet { "tablet" } else { "phone" },
                    os: if cfg!(target_os = "ios") {
                        "iOS"
                    } else {
                        "Android"
                    },
                },
                label: CLIENT_LABEL,
            },
        };
        let environments: Vec<SavedEnvironment> = serde_json::from_str(&saved).unwrap_or_default();
        for environment in environments {
            if let Err(error) = core.connect(environment) {
                core.shared.state().notice = Some(format!("{error:#}"));
            }
        }
        Arc::new(core)
    }

    /// The paired environments with their access tokens: store it encrypted.
    pub fn saved(&self) -> String {
        self.shared.state().saved()
    }

    pub fn remove_environment(&self, id: String) {
        let mut state = self.shared.state();
        if state
            .open
            .as_ref()
            .is_some_and(|open| open.environment_id == id)
        {
            state.open = None;
        }
        state.environments.retain(|entry| entry.saved.id != id);
        drop(state);
        self.changed();
    }

    /// Retries every lost connection now, for when the app returns to the foreground.
    pub fn wake(&self) {
        for entry in &self.shared.state().environments {
            let _ = entry.commands.send(Command::Wake);
        }
    }

    pub fn take_notice(&self) -> Option<String> {
        self.shared.state().notice.take()
    }

    pub fn home(
        &self,
        query: String,
        environment_id: Option<String>,
        project: Option<String>,
    ) -> HomeView {
        let state = self.shared.state();
        let now = now_ms();
        let query = query.trim().to_lowercase();
        let inputs: Vec<EnvironmentShellInput> = state
            .environments
            .iter()
            .map(|entry| EnvironmentShellInput {
                environment_id: &entry.saved.id,
                threads: entry.store.threads(),
                connection_phase: None,
                thread_groups_enabled: false,
            })
            .collect();
        let searching = !query.is_empty();
        let shelves = if searching {
            Shelves {
                working_expanded: true,
                snoozed_expanded: true,
                settled_expanded: true,
                settled_limit: state.shelves.settled_limit,
            }
        } else {
            state.shelves.clone()
        };
        let sections = sections(&inputs, &shelves, None, now, |thread| {
            if environment_id
                .as_ref()
                .is_some_and(|id| *id != thread.environment_id)
            {
                return false;
            }
            let Some(entry) = state.environment(&thread.environment_id) else {
                return false;
            };
            let title = project_title(&entry.store, &thread.project_id);
            if project.as_ref().is_some_and(|project| *project != title) {
                return false;
            }
            !searching
                || [
                    &thread.title,
                    &title,
                    &entry.saved.label,
                    thread.branch.as_ref().unwrap_or(&title),
                ]
                .iter()
                .any(|field| field.to_lowercase().contains(&query))
        });
        HomeView {
            loaded: state
                .environments
                .iter()
                .any(|entry| entry.store.snapshot().is_some()),
            environments: state
                .environments
                .iter()
                .map(|entry| EnvironmentView {
                    id: entry.saved.id.clone(),
                    label: entry.saved.label.clone(),
                    machine: entry.saved.machine.clone(),
                    address: entry.saved.address.trim_end_matches('/').to_owned(),
                    connection: entry.connection,
                    error: entry.error.clone(),
                })
                .collect(),
            projects: state
                .environments
                .iter()
                .flat_map(|entry| {
                    entry.store.projects().iter().map(|project| {
                        let identity = t3_shell_model::project_identity::derive_project_identity(
                            &project.title,
                        );
                        ProjectView {
                            environment_id: entry.saved.id.clone(),
                            environment_label: entry.saved.label.clone(),
                            id: project.id.clone(),
                            title: project.title.clone(),
                            monogram: identity.monogram,
                            color: identity.color.to_owned(),
                            path: project.raw["workspaceRoot"]
                                .as_str()
                                .unwrap_or_default()
                                .to_owned(),
                        }
                    })
                })
                .collect(),
            sections: sections
                .into_iter()
                .map(|section| SectionView {
                    kind: section.kind.into(),
                    total: section.total as u32,
                    expanded: section.expanded,
                    rows: section
                        .rows
                        .iter()
                        .filter_map(|thread| {
                            let entry = state.environment(&thread.environment_id)?;
                            Some(thread_row(
                                thread,
                                &entry.store,
                                entry.config.as_deref(),
                                &entry.saved.label,
                                entry.saved.machine.as_deref(),
                                ShelfKind::from(section.kind) == ShelfKind::Settled,
                                now,
                            ))
                        })
                        .collect(),
                })
                .collect(),
        }
    }

    pub fn toggle_shelf(&self, kind: ShelfKind) {
        self.shared.state().shelves.toggle(kind.into());
        self.changed();
    }

    pub fn show_more_settled(&self) {
        self.shared.state().shelves.settled_limit += SETTLED_PAGE;
        self.changed();
    }

    pub fn open_thread(&self, environment_id: String, thread_id: String) {
        let mut state = self.shared.state();
        state.close_open();
        if let Some(entry) = state.environment(&environment_id) {
            let _ = entry.commands.send(Command::OpenThread(thread_id.clone()));
            state.open = Some(Open {
                environment_id,
                thread_id,
                draft: None,
                launching: false,
                projection: None,
                ui: TimelineUiState::default(),
                unsent: None,
            });
        }
        drop(state);
        self.changed();
    }

    pub fn new_thread(&self, environment_id: String, project_id: String) {
        let mut state = self.shared.state();
        state.close_open();
        if let Some(entry) = state.environment(&environment_id) {
            let draft = Draft::new(&entry.store, &project_id);
            state.open = Some(Open {
                environment_id,
                thread_id: draft.thread_id.clone(),
                draft: Some(draft),
                launching: false,
                projection: None,
                ui: TimelineUiState::default(),
                unsent: None,
            });
        }
        drop(state);
        self.changed();
    }

    pub fn close_thread(&self) {
        self.shared.state().close_open();
        self.changed();
    }

    pub fn thread(&self) -> Option<ThreadScreen> {
        let state = self.shared.state();
        let open = state.open.as_ref()?;
        let entry = state.environment(&open.environment_id)?;
        let config = entry.config.as_deref();
        let shell = entry
            .store
            .threads()
            .iter()
            .chain(entry.store.archived_threads())
            .find(|thread| thread.id == open.thread_id);
        let project_id = match &open.draft {
            Some(draft) => draft.project_id.as_str(),
            None => shell.map(|shell| shell.project_id.as_str()).unwrap_or(""),
        };
        let model = match (&open.draft, shell) {
            (Some(draft), _) => draft.model_selection.as_ref().and_then(|selection| {
                Some(model_name(
                    config,
                    selection["instanceId"].as_str()?,
                    selection["model"].as_str()?,
                ))
            }),
            (None, Some(shell)) => Some(model_name(
                config,
                &shell.model_selection.instance_id,
                &shell.model_selection.model,
            )),
            (None, None) => None,
        }
        .unwrap_or_default();
        let view = open
            .projection
            .as_ref()
            .map(|projection| derive_thread_view(projection, &open.ui, now_ms()));
        let workspace_root = open.projection.as_ref().and_then(|projection| {
            projection.thread["worktreePath"]
                .as_str()
                .or_else(|| projection.thread["workspaceRoot"].as_str())
        });
        Some(ThreadScreen {
            environment_id: open.environment_id.clone(),
            thread_id: open.thread_id.clone(),
            title: shell
                .map(|shell| shell.title.clone())
                .unwrap_or_else(|| draft::NEW_THREAD_TITLE.to_owned()),
            project: project_title(&entry.store, project_id),
            model,
            draft: open.draft.is_some(),
            loading: view.is_none() && (open.draft.is_none() || open.launching),
            working: view.as_ref().is_some_and(|view| view.is_working),
            settled: shell.is_some_and(|shell| shell.raw["settledOverride"] == "settled"),
            pinned: shell.is_some_and(|shell| !shell.raw["pinnedAt"].is_null()),
            connection: entry.connection,
            entries: view
                .as_ref()
                .map(|view| entries(&view.rows, workspace_root))
                .unwrap_or_default(),
            approvals: view
                .as_ref()
                .map(|view| view.pending_approvals.iter().map(approval).collect())
                .unwrap_or_default(),
            questions: view
                .as_ref()
                .map(|view| view.pending_user_inputs.iter().map(questions).collect())
                .unwrap_or_default(),
            unsent: open.unsent.clone(),
        })
    }

    pub fn toggle_disclosure(&self, kind: DisclosureKind, id: String) {
        if let Some(open) = self.shared.state().open.as_mut() {
            let expanded = match kind {
                DisclosureKind::Run => &mut open.ui.expanded_run_ids,
                DisclosureKind::Attempt => &mut open.ui.expanded_attempt_ids,
                DisclosureKind::Group => &mut open.ui.expanded_work_group_ids,
            };
            if !expanded.remove(&id) {
                expanded.insert(id);
            }
        }
        self.changed();
    }

    /// Sends to the open thread, or starts the draft. Text that could not be sent comes back as
    /// `ThreadScreen::unsent`.
    pub fn send(&self, text: String) {
        let mut state = self.shared.state();
        let Some(open) = state.open.as_mut() else {
            return;
        };
        if open.launching || text.trim().is_empty() {
            return;
        }
        open.unsent = None;
        let (environment_id, thread_id) = (open.environment_id.clone(), open.thread_id.clone());
        let (method, payload) = match &open.draft {
            Some(draft) => {
                open.launching = true;
                (
                    draft::LAUNCH_THREAD_METHOD,
                    draft::launch_thread(draft, &text, "mobile"),
                )
            }
            None => (
                DISPATCH_COMMAND_METHOD,
                message_dispatch_command(&SendMessage {
                    command_id: command_id(),
                    thread_id: thread_id.clone(),
                    message_id: command_id(),
                    text: text.clone(),
                    creation_source: Some("mobile".to_owned()),
                    ..Default::default()
                }),
            ),
        };
        state.request(&environment_id, method, payload, Some((thread_id, text)));
        drop(state);
        self.changed();
    }

    pub fn clear_unsent(&self) {
        if let Some(open) = self.shared.state().open.as_mut() {
            open.unsent = None;
        }
    }

    pub fn stop(&self) {
        self.with_open(|state, environment_id, thread_id| {
            let run = state
                .open
                .as_ref()
                .and_then(|open| open.projection.as_ref())
                .map(|projection| {
                    derive_thread_view(projection, &TimelineUiState::default(), now_ms())
                })
                .and_then(|view| view.interruptible_run_id().map(str::to_owned));
            let command = match run {
                Some(run) => interrupt_run_command(&command_id(), thread_id, &run),
                None => stop_thread_command(&command_id(), thread_id),
            };
            state.dispatch(environment_id, command);
        });
    }

    pub fn respond_to_approval(&self, request_id: String, decision: Decision) {
        let decision = match decision {
            Decision::Accept => ApprovalDecision::Accept,
            Decision::AcceptForSession => ApprovalDecision::AcceptForSession,
            Decision::AcceptAlways => ApprovalDecision::AcceptAlways,
            Decision::Decline => ApprovalDecision::Decline,
            Decision::Cancel => ApprovalDecision::Cancel,
        };
        self.with_open(|state, environment_id, thread_id| {
            state.dispatch(
                environment_id,
                approval_response_command(&command_id(), thread_id, &request_id, decision, None),
            );
        });
    }

    /// `answers` maps question ids to the chosen labels; a multi-select question takes several.
    pub fn answer_questions(&self, request_id: String, answers: HashMap<String, Vec<String>>) {
        self.with_open(|state, environment_id, thread_id| {
            let multi: Vec<String> = state
                .open
                .as_ref()
                .and_then(|open| open.projection.as_ref())
                .map(|projection| t3_thread_model::context::derive_pending_requests(projection).1)
                .unwrap_or_default()
                .iter()
                .filter(|input| input.request_id == request_id)
                .flat_map(|input| input.questions.iter())
                .filter(|question| question["multiSelect"] == true)
                .filter_map(|question| question["id"].as_str().map(str::to_owned))
                .collect();
            let answers: serde_json::Map<String, Value> = answers
                .into_iter()
                .map(|(id, labels)| {
                    let value = if multi.contains(&id) {
                        json!(labels)
                    } else {
                        json!(labels.first().cloned().unwrap_or_default())
                    };
                    (id, value)
                })
                .collect();
            state.dispatch(
                environment_id,
                user_input_response_command(
                    &command_id(),
                    thread_id,
                    &request_id,
                    Value::Object(answers),
                    None,
                ),
            );
        });
    }

    pub fn set_settled(&self, environment_id: String, thread_id: String, settled: bool) {
        let mut command = json!({
            "type": if settled { "thread.settle" } else { "thread.unsettle" },
            "commandId": command_id(),
            "threadId": thread_id,
        });
        if !settled {
            command["reason"] = json!("user");
        }
        self.shared.state().dispatch(&environment_id, command);
    }

    pub fn set_pinned(&self, environment_id: String, thread_id: String, pinned: bool) {
        self.shared.state().dispatch(
            &environment_id,
            json!({
                "type": if pinned { "thread.pin" } else { "thread.unpin" },
                "commandId": command_id(),
                "threadId": thread_id,
            }),
        );
    }
}

#[uniffi::export(async_runtime = "tokio")]
impl Core {
    /// Pairs with the server at `host` and connects. Returns the environment's id.
    pub async fn pair(&self, host: String, code: String) -> Result<String, CoreError> {
        let base = base_url(&host).map_err(|_| CoreError::Failed {
            reason: "Enter a valid address, such as 192.168.1.100:3773.".into(),
        })?;
        let environment = Environment::pair(
            base.clone(),
            code.trim(),
            None,
            CLIENT_LABEL,
            self.client.info.clone(),
        )
        .await?;
        let id = environment.environment_id.clone();
        self.connect(SavedEnvironment {
            id: id.clone(),
            label: environment.label,
            machine: environment.machine,
            address: base.into(),
            token: environment.credential.token,
        })?;
        self.changed();
        Ok(id)
    }
}
