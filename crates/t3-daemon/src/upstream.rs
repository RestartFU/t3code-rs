use std::ffi::{OsStr, OsString};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::os::unix::net::UnixStream as StdUnixStream;
use std::os::unix::process::ExitStatusExt;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{bail, Context, Result};
use tokio::process::{Child, Command};
use tokio::signal::unix::{signal, SignalKind};

const PRELOAD: &str = include_str!("../assets/preload.cjs");
const HANDOFF_FD: i32 = 3;

pub struct Upstream {
    child: Child,
    handoff: StdUnixStream,
    socket_path: PathBuf,
    runtime_dir: PathBuf,
}

pub fn default_program() -> Result<OsString> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    for dir in std::env::split_paths(&path) {
        let candidate = dir.join("t3");
        if is_executable(&candidate) {
            return Ok(candidate.into_os_string());
        }
    }
    bail!("could not find the T3 Code server `t3` on PATH; pass --upstream <path>")
}

fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

pub fn spawn(program: &OsStr, args: &[OsString]) -> Result<Upstream> {
    let runtime_dir = std::env::temp_dir().join(format!("t3code-daemon-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&runtime_dir);
    std::fs::DirBuilder::new()
        .mode(0o700)
        .create(&runtime_dir)
        .with_context(|| format!("creating {}", runtime_dir.display()))?;
    let preload_path = runtime_dir.join("preload.cjs");
    std::fs::write(&preload_path, PRELOAD)?;
    let socket_path = runtime_dir.join("upstream.sock");

    let (ours, theirs) = StdUnixStream::pair()?;
    let original_node_options = std::env::var_os("NODE_OPTIONS").unwrap_or_default();
    let mut node_options = original_node_options.clone();
    if !node_options.is_empty() {
        node_options.push(" ");
    }
    node_options.push(format!("--require {}", quote_node_option(&preload_path)));

    let mut command = Command::new(program);
    command
        .args(args)
        .env("NODE_OPTIONS", node_options)
        .env("T3CODE_DAEMON_NODE_OPTIONS", original_node_options)
        .env(
            "T3CODE_DAEMON_HANDOFF",
            format!("{HANDOFF_FD}:{}", socket_path.display()),
        )
        .kill_on_drop(false);
    let their_fd = theirs.as_raw_fd();
    unsafe {
        command.pre_exec(move || {
            if their_fd == HANDOFF_FD {
                if libc::fcntl(HANDOFF_FD, libc::F_SETFD, 0) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
            } else if libc::dup2(their_fd, HANDOFF_FD) == -1 {
                return Err(std::io::Error::last_os_error());
            }
            libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
            Ok(())
        });
    }
    let child = command
        .spawn()
        .with_context(|| format!("running {}", program.to_string_lossy()))?;
    drop(theirs);
    Ok(Upstream {
        child,
        handoff: ours,
        socket_path,
        runtime_dir,
    })
}

fn quote_node_option(path: &Path) -> String {
    let text = path.display().to_string();
    if text.contains([' ', '"', '\\']) {
        format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
    } else {
        text
    }
}

pub async fn supervise(upstream: Upstream) -> Result<ExitCode> {
    let Upstream {
        mut child,
        handoff,
        socket_path,
        runtime_dir,
    } = upstream;
    let front = tokio::spawn(crate::handoff::serve(handoff, socket_path));

    let pid = child.id();
    let mut terminate = signal(SignalKind::terminate())?;
    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut hangup = signal(SignalKind::hangup())?;
    let status = loop {
        let forwarded = tokio::select! {
            status = child.wait() => break status?,
            _ = terminate.recv() => libc::SIGTERM,
            _ = interrupt.recv() => libc::SIGINT,
            _ = hangup.recv() => libc::SIGHUP,
        };
        if let Some(pid) = pid {
            unsafe {
                libc::kill(pid as libc::pid_t, forwarded);
            }
        }
    };
    front.abort();
    let _ = std::fs::remove_dir_all(&runtime_dir);
    Ok(match (status.code(), status.signal()) {
        (Some(code), _) => ExitCode::from(code as u8),
        (None, Some(signal)) => ExitCode::from((128 + signal) as u8),
        _ => ExitCode::from(1),
    })
}
