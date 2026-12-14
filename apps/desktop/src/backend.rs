use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use serde_json::{json, Value};
use t3_auth::desktop_bootstrap;
use t3_client_core::connection::{ClientInfo, Environment, Status, Supervisor};
use t3_client_core::local::{now_ms, LocalBackend};
use t3_client_core::resume::advance;
use t3_client_core::rpc::{Session, StreamEvent, Subscription};
use t3_thread_model::projection::ThreadProjection;
use t3_thread_model::{ApplyOutcome, ThreadStore, SUBSCRIBE_THREAD_METHOD};
use tokio::sync::{mpsc, watch};

pub use t3_client_core::local::default_t3_home;

pub const CLIENT_LABEL: &str = "t3code-rs desktop";

pub enum Target {
    Local { t3_home: PathBuf },
    Remote { base: url::Url, credential: String },
}

#[derive(Debug)]
pub enum Update {
    Environment {
        id: String,
        label: String,
        machine: Option<String>,
    },
    Connecting {
        attempt: u32,
    },
    Connected,
    Waiting {
        attempt: u32,
        error: String,
    },
    Failed(String),
    ShellSubscribed {
        after: Option<u64>,
    },
    Shell(Vec<Value>),
    Config(Arc<Value>),
    Thread {
        thread_id: String,
        projection: Option<Arc<ThreadProjection>>,
    },
    Response {
        id: u64,
        result: Result<Value, String>,
    },
}

#[derive(Debug)]
pub enum Command {
    OpenThread(String),
    CloseThread,
    Request {
        id: u64,
        method: String,
        payload: Value,
    },
}

pub struct Handle {
    pub updates: mpsc::UnboundedReceiver<Update>,
    pub commands: mpsc::UnboundedSender<Command>,
}

async fn environment(target: Target) -> Result<(Arc<Environment>, Option<LocalBackend>)> {
    match target {
        Target::Local { t3_home } => {
            let backend = LocalBackend::start(&t3_home, None).await?;
            let token = desktop_bootstrap::current_token(&backend.secret, now_ms());
            let environment = Environment::pair(
                backend.base.clone(),
                &token,
                None,
                CLIENT_LABEL,
                ClientInfo::desktop(),
            )
            .await?;
            Ok((Arc::new(environment), Some(backend)))
        }
        Target::Remote { base, credential } => {
            let environment =
                Environment::pair(base, &credential, None, CLIENT_LABEL, ClientInfo::desktop())
                    .await?;
            Ok((Arc::new(environment), None))
        }
    }
}

async fn forward_status(
    mut status: watch::Receiver<Status>,
    updates: mpsc::UnboundedSender<Update>,
) {
    loop {
        let update = match status.borrow_and_update().clone() {
            Status::Connecting { attempt } => Update::Connecting { attempt },
            Status::Connected { .. } => Update::Connected,
            Status::Waiting { attempt, error, .. } => Update::Waiting { attempt, error },
        };
        if updates.send(update).is_err() || status.changed().await.is_err() {
            return;
        }
    }
}

async fn forward_config(
    mut config: watch::Receiver<Option<Value>>,
    updates: mpsc::UnboundedSender<Update>,
) {
    loop {
        let current = config
            .borrow_and_update()
            .as_ref()
            .and_then(|event| event.get("config"))
            .cloned();
        if let Some(current) = current {
            if updates.send(Update::Config(Arc::new(current))).is_err() {
                return;
            }
        }
        if config.changed().await.is_err() {
            return;
        }
    }
}

fn subscribe_shell(session: &Session, after: Option<u64>) -> Option<Subscription> {
    let mut input = json!({ "requestCompletionMarker": true });
    if let Some(after) = after {
        input["afterSequence"] = after.into();
    }
    session
        .subscribe("orchestration.subscribeShell", input)
        .ok()
}

async fn next_event(subscription: &mut Option<Subscription>) -> Option<StreamEvent> {
    match subscription {
        Some(subscription) => subscription.events.recv().await,
        None => std::future::pending().await,
    }
}

struct Follower {
    updates: mpsc::UnboundedSender<Update>,
    shell_sequence: Option<u64>,
    thread: Option<(String, ThreadStore)>,
}

impl Follower {
    fn send(&self, update: Update) -> bool {
        self.updates.send(update).is_ok()
    }

    fn open_thread(&mut self, session: &Session) -> Option<Subscription> {
        let (thread_id, store) = self.thread.as_mut()?;
        let input = store.subscribe_input(thread_id);
        session.subscribe(SUBSCRIBE_THREAD_METHOD, input).ok()
    }

    fn thread_items(&mut self, items: &[Value], session: &Session) -> Option<Subscription> {
        let (thread_id, store) = self.thread.as_mut()?;
        let outcome = store.apply_items(items);
        let projection = store.projection().cloned().map(Arc::new);
        let thread_id = thread_id.clone();
        match outcome {
            Ok(ApplyOutcome::Unchanged) => None,
            Ok(ApplyOutcome::Applied) => {
                self.send(Update::Thread {
                    thread_id,
                    projection,
                });
                None
            }
            Ok(ApplyOutcome::Deleted) => {
                self.send(Update::Thread {
                    thread_id,
                    projection: None,
                });
                None
            }
            Ok(ApplyOutcome::SnapshotRequired) => self.open_thread(session),
            Err(error) => {
                self.send(Update::Failed(format!("thread stream: {error:?}")));
                None
            }
        }
    }

    fn command(&mut self, command: Command, session: &Session, thread: &mut Option<Subscription>) {
        match command {
            Command::OpenThread(thread_id) => {
                *thread = None;
                self.thread = Some((thread_id, ThreadStore::new()));
                *thread = self.open_thread(session);
            }
            Command::CloseThread => {
                *thread = None;
                self.thread = None;
            }
            Command::Request {
                id,
                method,
                payload,
            } => {
                let session = session.clone();
                let updates = self.updates.clone();
                tokio::spawn(async move {
                    let result = session
                        .request(&method, payload)
                        .await
                        .map_err(|error| error.to_string());
                    let _ = updates.send(Update::Response { id, result });
                });
            }
        }
    }

    async fn run(
        &mut self,
        supervisor: &Supervisor,
        commands: &mut mpsc::UnboundedReceiver<Command>,
    ) {
        let mut session = supervisor.session.clone();
        loop {
            let current = session.borrow_and_update().clone();
            let Some(current) = current else {
                tokio::select! {
                    changed = session.changed() => if changed.is_err() { return },
                    command = commands.recv() => match command {
                        Some(Command::OpenThread(thread_id)) => self.thread = Some((thread_id, ThreadStore::new())),
                        Some(Command::CloseThread) => self.thread = None,
                        Some(Command::Request { id, .. }) => {
                            self.send(Update::Response { id, result: Err("not connected".into()) });
                        }
                        None => return,
                    },
                }
                continue;
            };
            let Some(mut shell) = subscribe_shell(&current, self.shell_sequence) else {
                if session.changed().await.is_err() {
                    return;
                }
                continue;
            };
            if !self.send(Update::ShellSubscribed {
                after: self.shell_sequence,
            }) {
                return;
            }
            let mut thread = self.open_thread(&current);
            loop {
                tokio::select! {
                    event = shell.events.recv() => match event {
                        Some(StreamEvent::Items(items)) => {
                            self.shell_sequence = advance(self.shell_sequence, &items);
                            if !self.send(Update::Shell(items)) {
                                return;
                            }
                        }
                        _ => break,
                    },
                    event = next_event(&mut thread) => match event {
                        Some(StreamEvent::Items(items)) => {
                            if let Some(resubscribed) = self.thread_items(&items, &current) {
                                thread = Some(resubscribed);
                            }
                        }
                        _ => thread = None,
                    },
                    command = commands.recv() => match command {
                        Some(command) => self.command(command, &current, &mut thread),
                        None => return,
                    },
                    changed = session.changed() => {
                        if changed.is_err() {
                            return;
                        }
                        break;
                    }
                }
            }
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    }
}

pub fn spawn(target: Target) -> Handle {
    let (updates, receiver) = mpsc::unbounded_channel();
    let (commands_tx, mut commands) = mpsc::unbounded_channel();
    std::thread::Builder::new()
        .name("t3-backend".into())
        .spawn(move || {
            let runtime = tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .enable_all()
                .build()
                .expect("tokio runtime");
            runtime.block_on(async move {
                let _ = updates.send(Update::Connecting { attempt: 0 });
                let (environment, _backend) = match environment(target).await {
                    Ok(pair) => pair,
                    Err(error) => {
                        let _ = updates.send(Update::Failed(format!("{error:#}")));
                        return;
                    }
                };
                let _ = updates.send(Update::Environment {
                    id: environment.environment_id.clone(),
                    label: environment.label.clone(),
                    machine: environment.machine.clone(),
                });
                let supervisor = Supervisor::start(environment);
                tokio::spawn(forward_status(supervisor.status.clone(), updates.clone()));
                tokio::spawn(forward_config(supervisor.config.clone(), updates.clone()));
                Follower {
                    updates,
                    shell_sequence: None,
                    thread: None,
                }
                .run(&supervisor, &mut commands)
                .await;
            });
        })
        .expect("backend thread");
    Handle {
        updates: receiver,
        commands: commands_tx,
    }
}
