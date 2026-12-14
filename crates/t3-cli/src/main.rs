use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use t3_client_core::connection::{ClientInfo, Environment, Status, Supervisor};
use t3_client_core::dpop::ProofKey;
use t3_client_core::http::{Credential, Http, Scheme, BOOTSTRAP_TOKEN_TYPE};
use t3_client_core::rpc::StreamEvent;

#[tokio::main]
async fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("reconnect") => reconnect(&args[1..]).await,
        _ => bail!("usage: t3code-client reconnect <base-url> <pairing-credential> <bearer|dpop> <rounds> [stall-pid]"),
    }
}

async fn pair(base: &str, credential: &str, dpop: bool) -> Result<Arc<Environment>> {
    let http = Http::new(url::Url::parse(base)?)?;
    let descriptor = http.descriptor().await?;
    let environment_id = descriptor
        .get("environmentId")
        .and_then(Value::as_str)
        .context("descriptor without environmentId")?
        .to_owned();
    let key = dpop.then(|| Arc::new(ProofKey::generate()));
    let token = http
        .exchange(
            credential,
            BOOTSTRAP_TOKEN_TYPE,
            key.as_deref(),
            Some("t3code-rs client"),
        )
        .await?;
    let scheme = if token.token_type == "DPoP" {
        Scheme::Dpop
    } else {
        Scheme::Bearer
    };
    Ok(Arc::new(Environment {
        http,
        environment_id,
        credential: Credential {
            token: token.access_token,
            scheme,
        },
        key,
        client: ClientInfo::desktop(),
    }))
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
        let mut shell = current.subscribe(
            "orchestration.subscribeShell",
            json!({ "requestCompletionMarker": true }),
        )?;
        let mut shell_items = 0usize;
        let shell_ready = loop {
            match shell.events.recv().await {
                Some(StreamEvent::Items(items)) => {
                    shell_items += items.len();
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
