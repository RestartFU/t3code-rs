use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use bytes::Bytes;
use http::{HeaderMap, HeaderValue};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use sha2::{Digest, Sha256};
use t3_auth::signer::Signer;
use t3_auth::{iso, DEVICE_TYPES, REUSABLE_DEV_SESSION_PREFIX, SCOPES, SESSION_METHODS};

pub struct Template {
    pub status: http::StatusCode,
    pub version: http::Version,
    pub headers: HeaderMap,
    pub extensions: http::Extensions,
}

impl Template {
    pub fn from_parts(parts: &http::response::Parts) -> Self {
        Self {
            status: parts.status,
            version: parts.version,
            headers: parts.headers.clone(),
            extensions: parts.extensions.clone(),
        }
    }
}

pub type DescriptorKey = (Option<HeaderValue>, Option<HeaderValue>);

pub struct Cached {
    pub template: Template,
    pub body: Bytes,
}

pub struct DevToken {
    hash: [u8; 32],
    pub session_id: String,
}

pub struct SessionRow {
    pub subject: String,
    pub expires_ms: i64,
    pub revoked: bool,
}

#[derive(Default)]
pub struct Shared {
    state_dir: OnceLock<PathBuf>,
    signer: OnceLock<Signer>,
    database: Mutex<Option<Connection>>,
    pub dev_token: Option<DevToken>,
    pub dev_token_active: AtomicBool,
    pub ticket_templates: Mutex<HashMap<Option<HeaderValue>, Arc<Template>>>,
    pub upgrade_template: Mutex<Option<Arc<Template>>>,
    pub descriptors: Mutex<HashMap<DescriptorKey, Arc<Cached>>>,
    temp_counter: AtomicU64,
}

impl Shared {
    pub fn new() -> Self {
        let dev_token = std::env::var("T3CODE_DEV_AUTH_TOKEN")
            .ok()
            .map(|token| token.trim().to_owned())
            .filter(|token| token.len() >= 32)
            .map(|token| {
                let hash: [u8; 32] = Sha256::digest(token.as_bytes()).into();
                DevToken {
                    session_id: format!("{REUSABLE_DEV_SESSION_PREFIX}{}", hex(&hash)),
                    hash,
                }
            });
        Self {
            dev_token,
            ..Self::default()
        }
    }

    pub fn set_state_dir(&self, dir: PathBuf) {
        let _ = self.state_dir.set(dir);
    }

    pub fn state_dir(&self) -> Option<&Path> {
        self.state_dir.get().map(PathBuf::as_path)
    }

    pub fn signer(&self) -> Option<&Signer> {
        if let Some(signer) = self.signer.get() {
            return Some(signer);
        }
        let path = self.state_dir()?.join("secrets/server-signing-key.bin");
        let key = std::fs::read(path).ok().filter(|key| !key.is_empty())?;
        Some(self.signer.get_or_init(|| Signer::new(key)))
    }

    pub fn is_dev_token(&self, token: &str) -> bool {
        self.dev_token.as_ref().is_some_and(|dev| {
            let hash: [u8; 32] = Sha256::digest(token.as_bytes()).into();
            subtle::ConstantTimeEq::ct_eq(&hash[..], &dev.hash[..]).into()
        })
    }

    pub fn dev_session_usable(&self, session_id: &str) -> bool {
        self.dev_token_active.load(Ordering::Acquire)
            && self
                .dev_token
                .as_ref()
                .is_some_and(|dev| dev.session_id == session_id)
    }

    pub fn session(&self, session_id: &str) -> Option<SessionRow> {
        let mut guard = self.database.lock().ok()?;
        if guard.is_none() {
            let path = self.state_dir()?.join("statev2.sqlite");
            let connection = Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
            .ok()?;
            connection
                .busy_timeout(std::time::Duration::from_millis(250))
                .ok()?;
            *guard = Some(connection);
        }
        let connection = guard.as_ref()?;
        let row = connection
            .query_row(
                "SELECT subject, scopes, method, client_device_type, issued_at, expires_at, \
                 last_connected_at, revoked_at FROM auth_sessions WHERE session_id = ?",
                [session_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                        row.get::<_, String>(5)?,
                        row.get::<_, Option<String>>(6)?,
                        row.get::<_, Option<String>>(7)?,
                    ))
                },
            )
            .optional();
        let row = match row {
            Ok(row) => row?,
            Err(error) => {
                tracing::debug!("session lookup failed: {error}");
                *guard = None;
                return None;
            }
        };
        let (subject, scopes, method, device_type, issued, expires, last_connected, revoked) = row;
        let scopes: Vec<String> = serde_json::from_str(&scopes).ok()?;
        if !scopes.iter().all(|scope| SCOPES.contains(&scope.as_str()))
            || !SESSION_METHODS.contains(&method.as_str())
            || !DEVICE_TYPES.contains(&device_type.as_str())
        {
            return None;
        }
        iso::parse_millis(&issued)?;
        let expires_ms = iso::parse_millis(&expires)?;
        if let Some(last_connected) = last_connected {
            iso::parse_millis(&last_connected)?;
        }
        let revoked = match revoked {
            Some(revoked) => {
                iso::parse_millis(&revoked)?;
                true
            }
            None => false,
        };
        Some(SessionRow {
            subject,
            expires_ms,
            revoked,
        })
    }

    fn secret_path(&self, name: &str) -> Option<PathBuf> {
        Some(
            self.state_dir()?
                .join("secrets")
                .join(format!("{name}.bin")),
        )
    }

    pub fn replay_marker_exists(&self, key: &str) -> Option<bool> {
        let path = self.secret_path(&format!("dpop-proof-{key}"))?;
        Some(path.exists())
    }

    pub fn create_replay_marker(&self, key: &str, contents: &str) -> std::io::Result<bool> {
        let path = self
            .secret_path(&format!("dpop-proof-{key}"))
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::NotFound))?;
        let temp = path.with_file_name(format!(
            "dpop-proof-{key}.bin.{}-{}.tmp",
            std::process::id(),
            self.temp_counter.fetch_add(1, Ordering::Relaxed)
        ));
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        let mut file = options.open(&temp)?;
        let written = file
            .write_all(contents.as_bytes())
            .and_then(|()| file.sync_all())
            .and_then(|()| restrict(&temp));
        drop(file);
        let linked = written.and_then(|()| std::fs::hard_link(&temp, &path));
        let _ = std::fs::remove_file(&temp);
        match linked {
            Ok(()) => Ok(true),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => Ok(false),
            Err(error) => Err(error),
        }
    }
}

#[cfg(unix)]
fn restrict(path: &std::path::Path) -> std::io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
}

#[cfg(not(unix))]
fn restrict(_path: &std::path::Path) -> std::io::Result<()> {
    Ok(())
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
