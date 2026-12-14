use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use serde_json::{json, Value};
use t3_auth::desktop_bootstrap;
use t3_client_core::connection::{ClientInfo, Environment, Status, Supervisor};
use t3_client_core::local::{now_ms, LocalBackend};
use t3_client_core::rpc::StreamEvent;
use tokio::sync::{mpsc, watch};

pub use t3_client_core::local::default_t3_home;

pub const CLIENT_LABEL: &str = "t3code-rs desktop";

pub enum Target {
    Local { t3_home: PathBuf },
    Remote { base: url::Url, credential: String },
}

#[derive(Debug)]
pub enum Update {
    Environment { id: String, label: String },
    Connecting { attempt: u32 },
    Connected,
    Waiting { attempt: u32, error: String },
    Failed(String),
    ShellReset,
    Shell(Vec<Value>),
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

async fn follow_shell(supervisor: &Supervisor, updates: &mpsc::UnboundedSender<Update>) {
    let mut session = supervisor.session.clone();
    loop {
        let current = session.borrow_and_update().clone();
        let Some(current) = current else {
            if session.changed().await.is_err() {
                return;
            }
            continue;
        };
        let mut shell = match current.subscribe(
            "orchestration.subscribeShell",
            json!({ "requestCompletionMarker": true }),
        ) {
            Ok(shell) => shell,
            Err(_) => {
                if session.changed().await.is_err() {
                    return;
                }
                continue;
            }
        };
        let _ = updates.send(Update::ShellReset);
        loop {
            tokio::select! {
                event = shell.events.recv() => match event {
                    Some(StreamEvent::Items(items)) => {
                        if updates.send(Update::Shell(items)).is_err() {
                            return;
                        }
                    }
                    _ => break,
                },
                changed = session.changed() => {
                    if changed.is_err() {
                        return;
                    }
                    break;
                }
            }
        }
    }
}

pub fn spawn(target: Target) -> mpsc::UnboundedReceiver<Update> {
    let (updates, receiver) = mpsc::unbounded_channel();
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
                });
                let supervisor = Supervisor::start(environment);
                tokio::spawn(forward_status(supervisor.status.clone(), updates.clone()));
                follow_shell(&supervisor, &updates).await;
            });
        })
        .expect("backend thread");
    receiver
}
