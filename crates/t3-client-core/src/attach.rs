use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use serde_json::{json, Value};
use t3_auth::{b64, iso, signer::Signer};

use crate::http::Http;
use crate::local::now_ms;

pub const STANDARD_CLIENT_SCOPES: [&str; 16] = [
    "orchestration:read",
    "orchestration:operate",
    "settings:write",
    "providers:manage",
    "environment:maintain",
    "preview:operate",
    "diagnostics:read",
    "terminal:read",
    "terminal:operate",
    "source-control:write",
    "filesystem:read",
    "filesystem:write",
    "relay:read",
    "access:read",
    "access:write",
    "relay:write",
];

const SESSION_SUBJECT: &str = "cli-issued-session";
const SESSION_METHOD: &str = "bearer-access-token";
const SESSION_TTL: Duration = Duration::from_secs(30 * 24 * 60 * 60);
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);

pub struct RunningServer {
    pub origin: url::Url,
    pub pid: i64,
    pub server_version: Option<String>,
}

pub struct IssuedSession {
    pub session_id: String,
    pub token: String,
    state_dir: PathBuf,
}

pub fn state_dir(t3_home: &Path) -> PathBuf {
    t3_home.join("userdata")
}

pub fn read_runtime_state(t3_home: &Path) -> Option<RunningServer> {
    let raw = std::fs::read_to_string(state_dir(t3_home).join("server-runtime.json")).ok()?;
    parse_runtime_state(&raw)
}

fn parse_runtime_state(raw: &str) -> Option<RunningServer> {
    let state: Value = serde_json::from_str(raw).ok()?;
    if state.get("version").and_then(Value::as_i64) != Some(1) {
        return None;
    }
    let origin = state
        .get("devUrl")
        .or_else(|| state.get("origin"))
        .and_then(Value::as_str)?;
    Some(RunningServer {
        origin: url::Url::parse(origin).ok()?,
        pid: state.get("pid").and_then(Value::as_i64)?,
        server_version: state
            .get("serverVersion")
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

pub async fn running_server(t3_home: &Path) -> Option<RunningServer> {
    let server = read_runtime_state(t3_home)?;
    let http = Http::new(server.origin.clone()).ok()?;
    match tokio::time::timeout(PROBE_TIMEOUT, http.descriptor()).await {
        Ok(Ok(_)) => Some(server),
        _ => None,
    }
}

fn session_claims(session_id: &str, issued_at: i64, expires_at: i64) -> Value {
    json!({
        "v": 1,
        "kind": "session",
        "sid": session_id,
        "sub": SESSION_SUBJECT,
        "scopes": STANDARD_CLIENT_SCOPES,
        "method": SESSION_METHOD,
        "iat": issued_at,
        "exp": expires_at,
    })
}

fn sign(signer: &Signer, claims: &Value) -> String {
    let payload = b64::encode(claims.to_string());
    let signature = signer.sign(&payload);
    format!("{payload}.{signature}")
}

fn open_database(state_dir: &Path) -> Result<Connection> {
    let connection = Connection::open(state_dir.join("statev2.sqlite"))
        .context("opening the T3 Code server database")?;
    connection.busy_timeout(Duration::from_secs(5))?;
    Ok(connection)
}

pub fn issue_session(t3_home: &Path, label: &str, device_type: &str) -> Result<IssuedSession> {
    let state_dir = state_dir(t3_home);
    let key = std::fs::read(state_dir.join("secrets/server-signing-key.bin"))
        .context("reading the T3 Code server signing key")?;
    let signer = Signer::new(key);
    let session_id = uuid::Uuid::new_v4().to_string();
    let issued_at = now_ms();
    let expires_at = issued_at + SESSION_TTL.as_millis() as i64;
    let token = sign(&signer, &session_claims(&session_id, issued_at, expires_at));
    open_database(&state_dir)?
        .execute(
            "INSERT INTO auth_sessions (
                session_id, subject, scopes, method, client_label, client_ip_address,
                client_user_agent, client_device_type, client_os, client_browser,
                issued_at, expires_at, revoked_at, proof_key_thumbprint
            ) VALUES (?1, ?2, ?3, ?4, ?5, NULL, NULL, ?6, ?7, NULL, ?8, ?9, NULL, NULL)",
            params![
                session_id,
                SESSION_SUBJECT,
                serde_json::to_string(&STANDARD_CLIENT_SCOPES)?,
                SESSION_METHOD,
                label,
                device_type,
                std::env::consts::OS,
                iso::format_millis(issued_at),
                iso::format_millis(expires_at),
            ],
        )
        .context("recording the session in the T3 Code server database")?;
    Ok(IssuedSession {
        session_id,
        token,
        state_dir,
    })
}

impl IssuedSession {
    pub fn revoke(&self) -> Result<()> {
        open_database(&self.state_dir)?.execute(
            "UPDATE auth_sessions SET revoked_at = ?1 WHERE session_id = ?2 AND revoked_at IS NULL",
            params![iso::format_millis(now_ms()), self.session_id],
        )?;
        Ok(())
    }
}

impl Drop for IssuedSession {
    fn drop(&mut self) {
        let _ = self.revoke();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_runtime_state_upstream_writes() {
        let server = parse_runtime_state(
            r#"{"version":1,"pid":4242,"host":"100.106.54.69","port":3773,"origin":"http://100.106.54.69:3773","startedAt":"2026-12-14T00:00:00.000Z","serverVersion":"0.1.16"}"#,
        )
        .unwrap();
        assert_eq!(server.origin.as_str(), "http://100.106.54.69:3773/");
        assert_eq!(server.pid, 4242);
        assert_eq!(server.server_version.as_deref(), Some("0.1.16"));
        assert!(parse_runtime_state(r#"{"version":2,"pid":1,"origin":"http://x"}"#).is_none());
    }

    #[test]
    fn issued_tokens_verify_and_decode_as_session_claims() {
        let signer = Signer::new(vec![7; 32]);
        let token = sign(&signer, &session_claims("4b1d", 1_000, 2_000));
        let payload = signer.open(&token).unwrap();
        let claims = t3_auth::claims::session(&b64::decode_utf8(payload).unwrap()).unwrap();
        assert_eq!(claims.sid, "4b1d");
        assert_eq!(claims.sub, SESSION_SUBJECT);
        assert_eq!(claims.method, SESSION_METHOD);
        assert_eq!(claims.exp, 2_000.);
    }

    #[test]
    fn issues_and_revokes_a_session_row() {
        let home = std::env::temp_dir().join(format!("t3-attach-{}", uuid::Uuid::new_v4()));
        let state = state_dir(&home);
        std::fs::create_dir_all(state.join("secrets")).unwrap();
        std::fs::write(state.join("secrets/server-signing-key.bin"), [9u8; 32]).unwrap();
        Connection::open(state.join("statev2.sqlite"))
            .unwrap()
            .execute_batch(
                "CREATE TABLE auth_sessions (
                    session_id TEXT PRIMARY KEY, subject TEXT NOT NULL, scopes TEXT, method TEXT NOT NULL,
                    client_label TEXT, client_ip_address TEXT, client_user_agent TEXT,
                    client_device_type TEXT NOT NULL, client_os TEXT, client_browser TEXT,
                    issued_at TEXT NOT NULL, expires_at TEXT NOT NULL, revoked_at TEXT,
                    proof_key_thumbprint TEXT)",
            )
            .unwrap();
        let session = issue_session(&home, "t3code-rs desktop", "desktop").unwrap();
        let read = |id: &str| -> (String, Option<String>) {
            open_database(&state)
                .unwrap()
                .query_row(
                    "SELECT client_label, revoked_at FROM auth_sessions WHERE session_id = ?1",
                    [id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap()
        };
        let id = session.session_id.clone();
        assert_eq!(read(&id), ("t3code-rs desktop".to_owned(), None));
        drop(session);
        assert!(read(&id).1.is_some());
        std::fs::remove_dir_all(home).unwrap();
    }
}
