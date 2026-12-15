use std::sync::Arc;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use tokio::sync::{watch, Notify};
use tokio::time::Instant;

use crate::dpop::ProofKey;
use crate::http::{now_seconds, Credential, Http, Scheme, BOOTSTRAP_TOKEN_TYPE};
use crate::rpc::{Session, StreamEvent, Subscription};

pub const ORCHESTRATION_PROTOCOL: &str = "2";
pub const CLIENT_CAPABILITIES: &str = "settingsSecretReferences,httpUsageLimitSources";
pub const ACK_WINDOW: u32 = 4;

#[derive(Clone)]
pub struct ClientInfo {
    pub surface: &'static str,
    pub app_version: String,
    pub device_type: &'static str,
    pub os: &'static str,
}

impl ClientInfo {
    pub fn desktop() -> Self {
        Self {
            surface: "desktop",
            app_version: env!("CARGO_PKG_VERSION").to_owned(),
            device_type: "desktop",
            os: std::env::consts::OS,
        }
    }
}

pub struct Environment {
    pub http: Http,
    pub environment_id: String,
    pub label: String,
    pub machine: Option<String>,
    pub credential: Credential,
    pub key: Option<Arc<ProofKey>>,
    pub client: ClientInfo,
}

pub struct Connected {
    pub session: Session,
    pub config: Subscription,
    pub initial_config: Value,
    pub timings: Timings,
}

#[derive(Debug, Clone, Default)]
pub struct Timings {
    pub ticket: Duration,
    pub open: Duration,
    pub ready: Duration,
}

pub fn server_config_input() -> Value {
    json!({
        "omitKeybindings": true,
        "usageLimitSources": true,
        "hostPressure": true,
        "usageLimitsCommand": true,
        "workspaceSnapshotsOnDemand": true,
        "providerCatalogsOnDemand": true,
        "providerCatalogDigests": true,
        "providerStatusDeltas": true,
        "discoveryDeltas": true,
        "checkStampDeltas": true,
    })
}

impl Environment {
    pub async fn pair(
        base: url::Url,
        credential: &str,
        key: Option<Arc<ProofKey>>,
        client_label: &str,
        client: ClientInfo,
    ) -> Result<Self> {
        let (http, environment_id, label, machine) = Self::describe(base).await?;
        let token = http
            .exchange(
                credential,
                BOOTSTRAP_TOKEN_TYPE,
                key.as_deref(),
                Some(client_label),
            )
            .await?;
        let scheme = if token.token_type == "DPoP" {
            Scheme::Dpop
        } else {
            Scheme::Bearer
        };
        Ok(Self {
            http,
            environment_id,
            label,
            machine,
            credential: Credential {
                token: token.access_token,
                scheme,
            },
            key,
            client,
        })
    }

    pub async fn with_session(base: url::Url, token: String, client: ClientInfo) -> Result<Self> {
        let (http, environment_id, label, machine) = Self::describe(base).await?;
        Ok(Self {
            http,
            environment_id,
            label,
            machine,
            credential: Credential {
                token,
                scheme: Scheme::Bearer,
            },
            key: None,
            client,
        })
    }

    async fn describe(base: url::Url) -> Result<(Http, String, String, Option<String>)> {
        let http = Http::new(base)?;
        let descriptor = http.descriptor().await?;
        let environment_id = descriptor
            .get("environmentId")
            .and_then(Value::as_str)
            .context("descriptor without environmentId")?
            .to_owned();
        let label = descriptor
            .get("label")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let machine = descriptor
            .pointer("/platform/machine")
            .and_then(Value::as_str)
            .map(str::to_owned);
        Ok((http, environment_id, label, machine))
    }

    fn socket_url(&self, ticket: &str) -> url::Url {
        let mut url = self.http.url("/ws");
        let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
        url.set_scheme(scheme).expect("ws schemes are valid");
        let proof_url = {
            let mut http = self.http.url("/ws");
            http.set_query(None);
            http
        };
        {
            let mut query = url.query_pairs_mut();
            query.append_pair("wsTicket", ticket);
            if let (Scheme::Dpop, Some(key)) = (self.credential.scheme, &self.key) {
                query.append_pair(
                    "dpop",
                    &key.proof("GET", proof_url.as_str(), Some(ticket), now_seconds()),
                );
            }
            query.append_pair("clientSurface", self.client.surface);
            query.append_pair("clientAppVersion", &self.client.app_version);
            query.append_pair("clientDeviceType", self.client.device_type);
            query.append_pair("clientOs", self.client.os);
            query.append_pair("connectionMethod", "direct");
            query.append_pair("orchestrationProtocol", ORCHESTRATION_PROTOCOL);
            query.append_pair("clientCapabilities", CLIENT_CAPABILITIES);
            query.append_pair("frameParts", "1");
            query.append_pair("ackWindow", &ACK_WINDOW.to_string());
        }
        url
    }

    pub async fn connect(&self) -> Result<Connected> {
        let started = Instant::now();
        let ticket = self
            .http
            .ticket(&self.credential, self.key.as_deref())
            .await?;
        let ticket_done = started.elapsed();
        let session = Session::open(self.socket_url(&ticket.ticket), &[], 1).await?;
        let open_done = started.elapsed();
        let mut config = session
            .subscribe("subscribeServerConfig", server_config_input())
            .map_err(anyhow::Error::from)?;
        let initial_config = loop {
            match config.events.recv().await {
                Some(StreamEvent::Items(items)) => {
                    if let Some(snapshot) = items
                        .into_iter()
                        .find(|item| item.get("type").and_then(Value::as_str) == Some("snapshot"))
                    {
                        break snapshot;
                    }
                }
                Some(StreamEvent::End(result)) => {
                    result?;
                    bail!("the server config stream ended before its snapshot");
                }
                None => bail!("the server config stream was dropped"),
            }
        };
        let config_value = initial_config
            .get("config")
            .context("snapshot without config")?;
        let environment = config_value
            .get("environment")
            .context("config without environment")?;
        let id = environment
            .get("environmentId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if id != self.environment_id {
            bail!(
                "connected to environment {id}, expected {}",
                self.environment_id
            );
        }
        if let Some(window) = environment
            .pointer("/capabilities/wsAckWindow")
            .and_then(Value::as_f64)
        {
            session.set_ack_window(window.floor() as u32);
        }
        Ok(Connected {
            session,
            config,
            initial_config,
            timings: Timings {
                ticket: ticket_done,
                open: open_done - ticket_done,
                ready: started.elapsed() - open_done,
            },
        })
    }
}

#[derive(Clone, Debug)]
pub enum Status {
    Connecting {
        attempt: u32,
    },
    Connected {
        timings: Timings,
    },
    Waiting {
        attempt: u32,
        delay: Duration,
        error: String,
    },
}

pub struct Supervisor {
    pub status: watch::Receiver<Status>,
    pub session: watch::Receiver<Option<Session>>,
    pub config: watch::Receiver<Option<Value>>,
    wake: Arc<Notify>,
}

pub fn retry_delay(attempt: u32) -> Duration {
    let ceiling = 250u64.saturating_mul(1 << attempt.min(3)).min(2_000);
    let jitter = rand_fraction();
    Duration::from_millis(ceiling / 2 + (ceiling as f64 / 2.0 * jitter) as u64)
}

fn rand_fraction() -> f64 {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.subsec_nanos())
        .unwrap_or(0);
    f64::from(nanos % 1000) / 1000.0
}

impl Supervisor {
    pub fn start(environment: Arc<Environment>) -> Self {
        let (status_tx, status) = watch::channel(Status::Connecting { attempt: 0 });
        let (session_tx, session) = watch::channel(None);
        let (config_tx, config) = watch::channel(None);
        let wake = Arc::new(Notify::new());
        let wake_task = wake.clone();
        tokio::spawn(async move {
            let mut attempt = 0u32;
            loop {
                let _ = status_tx.send(Status::Connecting { attempt });
                match environment.connect().await {
                    Ok(mut connected) => {
                        attempt = 0;
                        let _ = config_tx.send(Some(connected.initial_config.clone()));
                        let _ = session_tx.send(Some(connected.session.clone()));
                        let _ = status_tx.send(Status::Connected {
                            timings: connected.timings.clone(),
                        });
                        let mut closed = connected.session.closed();
                        loop {
                            tokio::select! {
                                event = connected.config.events.recv() => match event {
                                    Some(StreamEvent::Items(items)) => {
                                        for item in items {
                                            config_tx.send_modify(|current| apply_config_event(current, item));
                                        }
                                    }
                                    _ => break,
                                },
                                _ = closed.changed() => break,
                            }
                        }
                        connected.session.close();
                        let _ = session_tx.send(None);
                    }
                    Err(error) => {
                        let delay = retry_delay(attempt);
                        let _ = status_tx.send(Status::Waiting {
                            attempt,
                            delay,
                            error: format!("{error:#}"),
                        });
                        attempt = attempt.saturating_add(1);
                        tokio::select! {
                            _ = tokio::time::sleep(delay) => {}
                            _ = wake_task.notified() => attempt = 0,
                        }
                    }
                }
            }
        });
        Self {
            status,
            session,
            config,
            wake,
        }
    }

    pub fn wake(&self) {
        self.wake.notify_one();
    }
}

pub fn apply_config_event(current: &mut Option<Value>, event: Value) {
    if event.get("type").and_then(Value::as_str) == Some("snapshot") {
        *current = Some(event);
        return;
    }
    let Some(snapshot) = current.as_mut().and_then(|value| value.get_mut("config")) else {
        return;
    };
    let payload = event.get("payload").cloned().unwrap_or(Value::Null);
    match event.get("type").and_then(Value::as_str) {
        Some("providerStatuses") => {
            if let Some(providers) = payload.get("providers") {
                snapshot["providers"] = providers.clone();
            }
        }
        Some("providerStatusDeltas") => {
            if let Some(Value::Array(deltas)) = payload.get("providers") {
                let held = snapshot
                    .get("providers")
                    .and_then(Value::as_array)
                    .map(Vec::as_slice)
                    .unwrap_or_default();
                snapshot["providers"] = Value::Array(apply_provider_deltas(held, deltas));
            }
        }
        Some("settingsUpdated") => {
            if let Some(settings) = payload.get("settings") {
                snapshot["settings"] = settings.clone();
            }
        }
        _ => {}
    }
}

pub fn apply_provider_deltas(held: &[Value], deltas: &[Value]) -> Vec<Value> {
    fn instance(provider: &Value) -> Option<&str> {
        provider.get("instanceId").and_then(Value::as_str)
    }
    deltas
        .iter()
        .filter_map(|delta| {
            let base = held.iter().find(|provider| {
                instance(provider).is_some() && instance(provider) == instance(delta)
            });
            let mut provider = delta.as_object()?.clone();
            for (key, defaulted) in [("models", false), ("slashCommands", true), ("skills", true)] {
                if provider.contains_key(key) {
                    continue;
                }
                let list = match base {
                    Some(base) => base
                        .get(key)
                        .cloned()
                        .or_else(|| defaulted.then(|| Value::Array(Vec::new()))),
                    None => None,
                }?;
                provider.insert(key.to_owned(), list);
            }
            Some(Value::Object(provider))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn provider(instance: &str, status: &str) -> Value {
        json!({
            "instanceId": instance,
            "driver": instance,
            "status": status,
            "models": [{ "slug": format!("{instance}-model"), "name": "Model", "isCustom": false }],
            "slashCommands": [{ "name": "review" }],
            "skills": [],
        })
    }

    fn snapshot(providers: Value) -> Option<Value> {
        Some(
            json!({ "version": 1, "type": "snapshot", "config": { "providers": providers, "settings": {} } }),
        )
    }

    #[test]
    fn deltas_keep_held_lists_they_leave_out() {
        let codex = provider("codex", "ready");
        let claude = provider("claudeAgent", "ready");
        let mut current = snapshot(json!([codex, claude]));
        apply_config_event(
            &mut current,
            json!({
                "version": 1,
                "type": "providerStatusDeltas",
                "payload": { "providers": [
                    { "instanceId": "claudeAgent", "driver": "claudeAgent", "status": "error" },
                    { "instanceId": "codex", "driver": "codex", "status": "warning", "models": [] },
                ] },
            }),
        );
        let providers = &current.unwrap()["config"]["providers"];
        assert_eq!(
            providers,
            &json!([
                {
                    "instanceId": "claudeAgent",
                    "driver": "claudeAgent",
                    "status": "error",
                    "models": claude["models"],
                    "slashCommands": claude["slashCommands"],
                    "skills": [],
                },
                {
                    "instanceId": "codex",
                    "driver": "codex",
                    "status": "warning",
                    "models": [],
                    "slashCommands": codex["slashCommands"],
                    "skills": [],
                },
            ])
        );
    }

    #[test]
    fn a_delta_for_a_provider_never_held_needs_its_lists() {
        let held = [provider("codex", "ready")];
        let full = provider("cursor", "ready");
        let rebuilt = apply_provider_deltas(
            &held,
            &[
                json!({ "instanceId": "opencode", "driver": "opencode", "status": "ready" }),
                full.clone(),
            ],
        );
        assert_eq!(rebuilt, vec![full]);
    }

    #[test]
    fn held_providers_without_catalog_lists_read_them_as_empty() {
        let held = [json!({ "instanceId": "codex", "driver": "codex", "models": [] })];
        let rebuilt = apply_provider_deltas(
            &held,
            &[json!({ "instanceId": "codex", "driver": "codex", "status": "error" })],
        );
        assert_eq!(
            rebuilt,
            vec![json!({
                "instanceId": "codex",
                "driver": "codex",
                "status": "error",
                "models": [],
                "slashCommands": [],
                "skills": [],
            })]
        );
    }

    #[test]
    fn deltas_before_a_snapshot_are_ignored() {
        let mut current = None;
        apply_config_event(
            &mut current,
            json!({ "version": 1, "type": "providerStatusDeltas", "payload": { "providers": [] } }),
        );
        assert!(current.is_none());
    }
}
