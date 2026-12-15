use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use serde_json::json;
use t3_auth::desktop_bootstrap;
use tokio::io::AsyncWriteExt;
use tokio::process::{Child, Command};

use crate::http::Http;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const READINESS_INTERVAL: Duration = Duration::from_millis(100);
const READINESS_TIMEOUT: Duration = Duration::from_secs(60);

pub struct LocalBackend {
    pub base: url::Url,
    pub secret: String,
    _child: Child,
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as i64)
        .unwrap_or(0)
}

fn free_port() -> Result<u16> {
    Ok(TcpListener::bind(("127.0.0.1", 0))?.local_addr()?.port())
}

const DAEMON: &str = if cfg!(windows) {
    "t3code-daemon.exe"
} else {
    "t3code-daemon"
};

pub fn default_t3_home() -> PathBuf {
    t3_runtime::t3_home()
}

pub fn daemon_program() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join(DAEMON)))
        .filter(|path| path.is_file())
        .or_else(|| t3_runtime::find_on_path(DAEMON))
}

pub enum Startup<'a> {
    Downloading(&'a t3_runtime::Download),
    Starting,
}

impl LocalBackend {
    pub async fn start(t3_home: &Path, daemon: Option<&Path>) -> Result<Self> {
        Self::start_with(t3_home, daemon, |_| {}).await
    }

    pub async fn start_with(
        t3_home: &Path,
        daemon: Option<&Path>,
        mut progress: impl FnMut(Startup),
    ) -> Result<Self> {
        let port = free_port()?;
        let secret = format!(
            "{}{}",
            uuid::Uuid::new_v4().simple(),
            uuid::Uuid::new_v4().simple()
        );
        let bootstrap = json!({
            "mode": "desktop",
            "noBrowser": true,
            "port": port,
            "t3Home": t3_home,
            "host": "127.0.0.1",
            "desktopBootstrapToken": desktop_bootstrap::current_token(&secret, now_ms()),
            "desktopBootstrapSecret": secret,
            "tailscaleServeEnabled": false,
            "tailscaleServePort": 443,
        });
        let upstream = t3_runtime::ensure_upstream(t3_home, |download| {
            progress(Startup::Downloading(download))
        })
        .await?;
        progress(Startup::Starting);
        let mut command = match daemon.map(Path::to_path_buf).or_else(daemon_program) {
            Some(program) => {
                let mut command = Command::new(program);
                command.arg("--upstream").arg(upstream);
                command
            }
            None => Command::new(upstream),
        };
        command
            .args(["--bootstrap-fd", "0"])
            .stdin(Stdio::piped())
            .kill_on_drop(true);
        #[cfg(windows)]
        command.creation_flags(CREATE_NO_WINDOW);
        #[cfg(target_os = "linux")]
        unsafe {
            command.pre_exec(|| {
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        let mut child = command.spawn().context("starting the T3 Code server")?;
        let mut stdin = child.stdin.take().context("daemon stdin")?;
        stdin.write_all(format!("{bootstrap}\n").as_bytes()).await?;
        drop(stdin);
        let base = url::Url::parse(&format!("http://127.0.0.1:{port}/"))?;
        let http = Http::new(base.clone())?;
        let started = Instant::now();
        loop {
            if http.descriptor().await.is_ok() {
                break;
            }
            if let Some(status) = child.try_wait()? {
                bail!("the backend exited during startup: {status}");
            }
            if started.elapsed() > READINESS_TIMEOUT {
                bail!("the backend was not ready within {READINESS_TIMEOUT:?}");
            }
            tokio::time::sleep(READINESS_INTERVAL).await;
        }
        Ok(Self {
            base,
            secret,
            _child: child,
        })
    }
}
