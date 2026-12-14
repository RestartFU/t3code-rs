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
        _ => bail!("usage: t3code-client reconnect <base-url> <pairing-credential> <bearer|dpop> <rounds> [stall-pid]\n       t3code-client local <t3-home> [daemon-path]"),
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
