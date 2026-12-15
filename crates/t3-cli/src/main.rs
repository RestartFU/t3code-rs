use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use t3_auth::desktop_bootstrap;
use t3_client_core::connection::{ClientInfo, Environment, Status, Supervisor};
use t3_client_core::dpop::ProofKey;
use t3_client_core::local::{now_ms, LocalBackend};
use t3_client_core::resume::advance;
use t3_client_core::rpc::StreamEvent;

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("reconnect") => reconnect(&args[1..]).await,
        Some("local") => local(&args[1..]).await,
        Some("seed") => seed(&args[1..]).await,
        Some("config") => config(&args[1..]).await,
        Some("attach") => attach(&args[1..]).await,
        Some("launch") => launch(&args[1..]).await,
        _ => bail!("usage: t3code-client attach <t3-home>\n       t3code-client launch <t3-home> <workspace-dir>\n       t3code-client reconnect <base-url> <pairing-credential> <bearer|dpop> <rounds> [stall-pid]\n       t3code-client local <t3-home> [daemon-path]\n       t3code-client seed <base-url> <pairing-credential> <workspace-dir> <shell-json-out>\n       t3code-client config <base-url> <pairing-credential> <config-json-out>"),
    }
}

async fn pair(base: &str, credential: &str, dpop: bool) -> Result<Arc<Environment>> {
    let key = dpop.then(|| Arc::new(ProofKey::generate()));
    let environment = Environment::pair(
        url::Url::parse(base)?,
        credential,
        key,
        "t3code-rs client",
        ClientInfo::desktop(),
    )
    .await?;
    Ok(Arc::new(environment))
}

async fn connected(
    environment: Arc<Environment>,
) -> Result<(Supervisor, t3_client_core::rpc::Session)> {
    let supervisor = Supervisor::start(environment);
    let mut session = supervisor.session.clone();
    let current = loop {
        if let Some(current) = session.borrow_and_update().clone() {
            break current;
        }
        tokio::time::timeout(Duration::from_secs(60), session.changed())
            .await
            .context("no session within 60 s")??;
    };
    Ok((supervisor, current))
}

fn id() -> String {
    uuid::Uuid::new_v4().to_string()
}

async fn seed(args: &[String]) -> Result<()> {
    let [base, credential, workspace, out] = args else {
        bail!("seed <base-url> <pairing-credential> <workspace-dir> <shell-json-out>");
    };
    let (_supervisor, session) = connected(pair(base, credential, false).await?).await?;
    let dispatch = |command: Value| {
        let session = session.clone();
        async move {
            session
                .request("orchestration.dispatchCommand", command)
                .await
                .map_err(|error| anyhow::anyhow!("{error}"))
        }
    };
    let mut projects = Vec::new();
    for title in ["t3code-rs", "upstream"] {
        let project_id = id();
        session
            .request(
                "projects.mutate",
                json!({
                    "type": "project.create",
                    "commandId": id(),
                    "projectId": project_id,
                    "title": title,
                    "workspaceRoot": format!("{workspace}/{title}"),
                    "createWorkspaceRootIfMissing": true,
                }),
            )
            .await
            .map_err(|error| anyhow::anyhow!("{error}"))?;
        projects.push(project_id);
    }
    let threads = [
        (0, "Release checklist for 0.2", "pin"),
        (0, "Serve the reconnect handshake in Rust", ""),
        (0, "Port the sidebar thread list", ""),
        (1, "Investigate slow git status on large repos", ""),
        (0, "Headless screenshot harness", ""),
        (0, "Fix DPoP replay markers", "settle"),
        (0, "Measure reconnect timings", "settle"),
    ];
    for (project, title, action) in threads {
        let thread_id = id();
        dispatch(json!({
            "type": "thread.create",
            "commandId": id(),
            "createdBy": "user",
            "creationSource": "web",
            "threadId": thread_id,
            "projectId": projects[project],
            "title": title,
            "modelSelection": { "instanceId": "codex", "model": "gpt-5.4" },
            "runtimeMode": "full-access",
            "interactionMode": "default",
            "branch": null,
            "worktreePath": null,
        }))
        .await?;
        match action {
            "pin" => {
                dispatch(json!({ "type": "thread.pin", "commandId": id(), "threadId": thread_id }))
                    .await?;
            }
            "settle" => {
                dispatch(
                    json!({ "type": "thread.settle", "commandId": id(), "threadId": thread_id }),
                )
                .await?;
            }
            _ => {}
        }
    }
    let mut shell = session.subscribe(
        "orchestration.subscribeShell",
        json!({ "requestCompletionMarker": true }),
    )?;
    let mut items = Vec::new();
    loop {
        match shell.events.recv().await {
            Some(StreamEvent::Items(batch)) => {
                let done = batch
                    .iter()
                    .any(|item| item.get("kind").and_then(Value::as_str) == Some("synchronized"));
                items.extend(batch);
                if done {
                    break;
                }
            }
            Some(StreamEvent::End(result)) => {
                result?;
                bail!("shell stream ended before it synchronized");
            }
            None => bail!("shell stream dropped"),
        }
    }
    std::fs::write(out, serde_json::to_vec_pretty(&Value::Array(items))?)?;
    Ok(())
}

async fn config(args: &[String]) -> Result<()> {
    let [base, credential, out] = args else {
        bail!("config <base-url> <pairing-credential> <config-json-out>");
    };
    let (supervisor, session) = connected(pair(base, credential, false).await?).await?;
    tokio::time::sleep(Duration::from_secs(15)).await;
    let config = supervisor.config.borrow().clone();
    std::fs::write(out, serde_json::to_vec_pretty(&config)?)?;
    session.close();
    Ok(())
}

async fn local(args: &[String]) -> Result<()> {
    let (home, daemon) = match args {
        [home] => (home, None),
        [home, daemon] => (home, Some(std::path::Path::new(daemon))),
        _ => bail!("local <t3-home> [daemon-path]"),
    };
    let started = Instant::now();
    let backend = LocalBackend::start(std::path::Path::new(home), daemon).await?;
    let ready = started.elapsed();
    let token = desktop_bootstrap::current_token(&backend.secret, now_ms());
    let environment = Environment::pair(
        backend.base.clone(),
        &token,
        None,
        "t3code-rs client",
        ClientInfo::desktop(),
    )
    .await?;
    let paired = started.elapsed();
    let projects = synchronized_projects(environment).await?;
    println!(
        "{}",
        json!({
            "backendReadyMs": ready.as_secs_f64() * 1000.0,
            "pairedMs": paired.as_secs_f64() * 1000.0,
            "shellSynchronizedMs": started.elapsed().as_secs_f64() * 1000.0,
            "projects": projects,
        })
    );
    Ok(())
}

async fn synchronized_projects(environment: Environment) -> Result<usize> {
    let supervisor = Supervisor::start(Arc::new(environment));
    let mut session = supervisor.session.clone();
    let current = loop {
        if let Some(current) = session.borrow_and_update().clone() {
            break current;
        }
        tokio::time::timeout(Duration::from_secs(60), session.changed())
            .await
            .context("no session within 60 s")??;
    };
    let mut shell = current.subscribe(
        "orchestration.subscribeShell",
        json!({ "requestCompletionMarker": true }),
    )?;
    let mut projects = 0usize;
    loop {
        match shell.events.recv().await {
            Some(StreamEvent::Items(items)) => {
                for item in &items {
                    if let Some(list) = item.pointer("/snapshot/projects").and_then(Value::as_array)
                    {
                        projects = list.len();
                    }
                }
                if items
                    .iter()
                    .any(|item| item.get("kind").and_then(Value::as_str) == Some("synchronized"))
                {
                    return Ok(projects);
                }
            }
            Some(StreamEvent::End(result)) => {
                result?;
                bail!("shell stream ended before it synchronized");
            }
            None => bail!("shell stream dropped"),
        }
    }
}

async fn attach(args: &[String]) -> Result<()> {
    let [home] = args else {
        bail!("attach <t3-home>");
    };
    let home = std::path::Path::new(home);
    let started = Instant::now();
    let server = t3_client_core::attach::running_server(home)
        .await
        .context("no running T3 Code server owns this home")?;
    let session = t3_client_core::attach::issue_session(home, "t3code-rs client", "bot")?;
    let environment = Environment::with_session(
        server.origin.clone(),
        session.token.clone(),
        ClientInfo::desktop(),
    )
    .await?;
    let projects = synchronized_projects(environment).await?;
    println!(
        "{}",
        json!({
            "origin": server.origin.as_str(),
            "serverVersion": server.server_version,
            "shellSynchronizedMs": started.elapsed().as_secs_f64() * 1000.0,
            "projects": projects,
        })
    );
    Ok(())
}

async fn launch(args: &[String]) -> Result<()> {
    let [home, workspace] = args else {
        bail!("launch <t3-home> <workspace-dir>");
    };
    let home = std::path::Path::new(home);
    let server = t3_client_core::attach::running_server(home)
        .await
        .context("no running T3 Code server owns this home")?;
    let issued = t3_client_core::attach::issue_session(home, "t3code-rs client", "bot")?;
    let environment = Environment::with_session(
        server.origin.clone(),
        issued.token.clone(),
        ClientInfo::desktop(),
    )
    .await?;
    let (_supervisor, session) = connected(Arc::new(environment)).await?;
    let project_id = id();
    session
        .request(
            "projects.mutate",
            json!({
                "type": "project.create",
                "commandId": id(),
                "projectId": project_id,
                "title": "launch",
                "workspaceRoot": format!("{workspace}/launch"),
                "createWorkspaceRootIfMissing": true,
            }),
        )
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let thread_id = id();
    let started = Instant::now();
    session
        .request(
            t3_thread_model::launch::LAUNCH_THREAD_METHOD,
            t3_thread_model::launch::launch_thread_input(&t3_thread_model::launch::LaunchThread {
                command_id: id(),
                thread_id: thread_id.clone(),
                project_id,
                message_id: id(),
                text: "Say hello from the launch check".into(),
                model_selection: Some(json!({ "instanceId": "codex", "model": "gpt-5.4" })),
                runtime_mode: "full-access".into(),
                ..Default::default()
            }),
        )
        .await
        .map_err(|error| anyhow::anyhow!("{error}"))?;
    let mut shell = session.subscribe(
        "orchestration.subscribeShell",
        json!({ "requestCompletionMarker": true }),
    )?;
    loop {
        match tokio::time::timeout(Duration::from_secs(30), shell.events.recv())
            .await
            .context("the launched thread never reached the shell")?
        {
            Some(StreamEvent::Items(items)) => {
                let text = serde_json::to_string(&items)?;
                if let Some(title) = text.contains(&thread_id).then(|| {
                    items
                        .iter()
                        .flat_map(|item| {
                            item.pointer("/snapshot/threads")
                                .and_then(Value::as_array)
                                .into_iter()
                                .flatten()
                                .chain(item.get("thread"))
                        })
                        .find(|thread| thread["id"] == json!(thread_id))
                        .and_then(|thread| thread["title"].as_str())
                        .map(str::to_owned)
                }) {
                    println!(
                        "{}",
                        json!({
                            "threadId": thread_id,
                            "title": title,
                            "launchedMs": started.elapsed().as_secs_f64() * 1000.0,
                        })
                    );
                    return Ok(());
                }
            }
            Some(StreamEvent::End(result)) => {
                result?;
                bail!("shell stream ended before the launched thread appeared");
            }
            None => bail!("shell stream dropped"),
        }
    }
}

async fn reconnect(args: &[String]) -> Result<()> {
    let (base, credential, kind, rounds, stall_pid) = match args {
        [base, credential, kind, rounds] => (base, credential, kind, rounds, None),
        [base, credential, kind, rounds, pid] => (base, credential, kind, rounds, Some(pid)),
        _ => bail!("reconnect <base-url> <pairing-credential> <bearer|dpop> <rounds> [stall-pid]"),
    };
    let environment = pair(base, credential, kind == "dpop").await?;
    let rounds: u32 = rounds.parse()?;
    let supervisor = Supervisor::start(environment);
    let mut status = supervisor.status.clone();
    let mut session = supervisor.session.clone();
    let mut shell_sequence: Option<u64> = None;
    for round in 0..rounds {
        if round == 1 {
            if let Some(pid) = stall_pid {
                std::process::Command::new("kill")
                    .args(["-USR2", pid])
                    .status()?;
                tokio::time::sleep(Duration::from_millis(200)).await;
            }
        }
        let started = Instant::now();
        let timings = loop {
            if let Status::Connected { timings } = status.borrow_and_update().clone() {
                break timings;
            }
            tokio::time::timeout(Duration::from_secs(120), status.changed())
                .await
                .context("no connection within 120 s")??;
        };
        let current = session
            .borrow_and_update()
            .clone()
            .context("connected without a session")?;
        let mut input = json!({ "requestCompletionMarker": true });
        if let Some(after) = shell_sequence {
            input["afterSequence"] = after.into();
        }
        let mut shell = current.subscribe("orchestration.subscribeShell", input)?;
        let mut shell_items = 0usize;
        let mut shell_snapshot = false;
        let shell_ready = loop {
            match shell.events.recv().await {
                Some(StreamEvent::Items(items)) => {
                    shell_items += items.len();
                    shell_snapshot |= items
                        .iter()
                        .any(|item| item.get("kind").and_then(Value::as_str) == Some("snapshot"));
                    shell_sequence = advance(shell_sequence, &items);
                    if items.iter().any(|item| {
                        item.get("kind").and_then(Value::as_str) == Some("synchronized")
                    }) {
                        break started.elapsed();
                    }
                }
                Some(StreamEvent::End(result)) => {
                    result?;
                    bail!("shell stream ended before it synchronized");
                }
                None => bail!("shell stream dropped"),
            }
        };
        let probe = current.request("server.probe", json!({})).await?;
        println!(
            "{}",
            json!({
                "round": round,
                "ticketMs": timings.ticket.as_secs_f64() * 1000.0,
                "openMs": timings.open.as_secs_f64() * 1000.0,
                "readyMs": timings.ready.as_secs_f64() * 1000.0,
                "shellSynchronizedMs": shell_ready.as_secs_f64() * 1000.0,
                "shellItems": shell_items,
                "shellSnapshot": shell_snapshot,
                "probe": probe.get("serverTime").is_some(),
            })
        );
        drop(shell);
        current.close();
        loop {
            if !matches!(*status.borrow_and_update(), Status::Connected { .. }) {
                break;
            }
            status.changed().await?;
        }
    }
    Ok(())
}
