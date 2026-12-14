use std::ffi::{OsStr, OsString};
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use anyhow::{Context, Result};
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::process::{Child, Command};

const PRELOAD: &str = include_str!("../assets/preload.cjs");

pub struct Upstream {
    child: Child,
    control: platform::Control,
    socket_path: PathBuf,
    runtime_dir: PathBuf,
}

pub async fn default_program() -> Result<OsString> {
    let interactive = std::io::stderr().is_terminal();
    let mut shown = None;
    let program = t3_runtime::ensure_upstream(&t3_runtime::t3_home(), |download| {
        if !interactive {
            return;
        }
        let step = match download.total {
            Some(total) if total > 0 => download.received * 100 / total,
            _ => download.received >> 20,
        };
        if shown == Some(step) {
            return;
        }
        shown = Some(step);
        let percent = download
            .total
            .filter(|total| *total > 0)
            .map(|_| format!(" {step}%"))
            .unwrap_or_default();
        eprint!(
            "\r\x1b[2Kt3code-rs: downloading the T3 Code server {}{percent} ({:.1} MB)",
            download.version,
            download.received as f64 / 1_048_576.0
        );
    })
    .await;
    if interactive && shown.is_some() {
        eprint!("\r\x1b[2K");
    }
    Ok(program?.into_os_string())
}

pub fn spawn(program: &OsStr, args: &[OsString]) -> Result<Upstream> {
    let tag = format!("t3code-daemon-{}", std::process::id());
    let runtime_dir = std::env::temp_dir().join(&tag);
    let _ = std::fs::remove_dir_all(&runtime_dir);
    platform::create_private_dir(&runtime_dir)
        .with_context(|| format!("creating {}", runtime_dir.display()))?;
    let preload_path = runtime_dir.join("preload.cjs");
    std::fs::write(&preload_path, PRELOAD)?;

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
        .kill_on_drop(false);
    let (control, socket_path) = platform::prepare(&mut command, &runtime_dir, &tag)?;
    let child = command
        .spawn()
        .with_context(|| format!("running {}", program.to_string_lossy()))?;
    let control = platform::adopt(&child, control)?;
    Ok(Upstream {
        child,
        control,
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
        control,
        socket_path,
        runtime_dir,
    } = upstream;
    let front = tokio::spawn(async move {
        let control = platform::open_control(control).await?;
        crate::handoff::serve(control, socket_path).await
    });
    let status = platform::wait(&mut child).await?;
    front.abort();
    let _ = std::fs::remove_dir_all(&runtime_dir);
    Ok(platform::exit_code(status))
}

pub async fn connect(path: &Path) -> std::io::Result<impl AsyncRead + AsyncWrite + Unpin + Send> {
    platform::connect(path).await
}

#[cfg(unix)]
mod platform {
    use std::os::fd::AsRawFd;
    use std::os::unix::fs::DirBuilderExt;
    use std::os::unix::net::UnixStream as StdUnixStream;
    use std::os::unix::process::ExitStatusExt;
    use std::path::{Path, PathBuf};
    use std::process::{ExitCode, ExitStatus};

    use anyhow::Result;
    use tokio::net::UnixStream;
    use tokio::process::{Child, Command};
    use tokio::signal::unix::{signal, SignalKind};

    const HANDOFF_FD: i32 = 3;

    pub type Control = StdUnixStream;

    pub fn create_private_dir(path: &Path) -> std::io::Result<()> {
        std::fs::DirBuilder::new().mode(0o700).create(path)
    }

    pub fn prepare(
        command: &mut Command,
        runtime_dir: &Path,
        _tag: &str,
    ) -> Result<(StdUnixStream, PathBuf)> {
        let socket_path = runtime_dir.join("upstream.sock");
        let (ours, theirs) = StdUnixStream::pair()?;
        command.env(
            "T3CODE_DAEMON_HANDOFF",
            format!("{HANDOFF_FD}:{}", socket_path.display()),
        );
        let their_fd = theirs.as_raw_fd();
        unsafe {
            command.pre_exec(move || {
                let _ = &theirs;
                if their_fd == HANDOFF_FD {
                    if libc::fcntl(HANDOFF_FD, libc::F_SETFD, 0) == -1 {
                        return Err(std::io::Error::last_os_error());
                    }
                } else if libc::dup2(their_fd, HANDOFF_FD) == -1 {
                    return Err(std::io::Error::last_os_error());
                }
                #[cfg(target_os = "linux")]
                libc::prctl(libc::PR_SET_PDEATHSIG, libc::SIGTERM);
                Ok(())
            });
        }
        Ok((ours, socket_path))
    }

    pub fn adopt(_child: &Child, control: StdUnixStream) -> Result<StdUnixStream> {
        Ok(control)
    }

    pub async fn open_control(control: StdUnixStream) -> Result<UnixStream> {
        control.set_nonblocking(true)?;
        Ok(UnixStream::from_std(control)?)
    }

    pub async fn connect(path: &Path) -> std::io::Result<UnixStream> {
        UnixStream::connect(path).await
    }

    pub async fn wait(child: &mut Child) -> Result<ExitStatus> {
        let pid = child.id();
        let mut terminate = signal(SignalKind::terminate())?;
        let mut interrupt = signal(SignalKind::interrupt())?;
        let mut hangup = signal(SignalKind::hangup())?;
        loop {
            let forwarded = tokio::select! {
                status = child.wait() => return Ok(status?),
                _ = terminate.recv() => libc::SIGTERM,
                _ = interrupt.recv() => libc::SIGINT,
                _ = hangup.recv() => libc::SIGHUP,
            };
            if let Some(pid) = pid {
                unsafe {
                    libc::kill(pid as libc::pid_t, forwarded);
                }
            }
        }
    }

    pub fn exit_code(status: ExitStatus) -> ExitCode {
        match (status.code(), status.signal()) {
            (Some(code), _) => ExitCode::from(code as u8),
            (None, Some(signal)) => ExitCode::from((128 + signal) as u8),
            _ => ExitCode::from(1),
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::path::{Path, PathBuf};
    use std::process::{ExitCode, ExitStatus};
    use std::time::Duration;

    use anyhow::{Context, Result};
    use tokio::net::windows::named_pipe::{
        ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
    };
    use tokio::process::{Child, Command};
    use windows_sys::Win32::Foundation::{ERROR_PIPE_BUSY, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    pub type Control = NamedPipeServer;

    pub fn create_private_dir(path: &Path) -> std::io::Result<()> {
        std::fs::create_dir(path)
    }

    pub fn prepare(
        command: &mut Command,
        _runtime_dir: &Path,
        tag: &str,
    ) -> Result<(NamedPipeServer, PathBuf)> {
        let control_name = format!(r"\\.\pipe\{tag}-control");
        let socket_path = PathBuf::from(format!(r"\\.\pipe\{tag}-upstream"));
        let control = ServerOptions::new()
            .first_pipe_instance(true)
            .reject_remote_clients(true)
            .max_instances(1)
            .create(&control_name)
            .with_context(|| format!("creating {control_name}"))?;
        command.env(
            "T3CODE_DAEMON_HANDOFF",
            format!("{control_name}:{}", socket_path.display()),
        );
        Ok((control, socket_path))
    }

    pub fn adopt(child: &Child, control: NamedPipeServer) -> Result<NamedPipeServer> {
        let Some(process) = child.raw_handle() else {
            return Ok(control);
        };
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() {
                return Err(std::io::Error::last_os_error().into());
            }
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            ) == 0
                || AssignProcessToJobObject(job, process as HANDLE) == 0
            {
                return Err(std::io::Error::last_os_error().into());
            }
        }
        Ok(control)
    }

    pub async fn open_control(control: NamedPipeServer) -> Result<NamedPipeServer> {
        control.connect().await?;
        Ok(control)
    }

    pub async fn connect(path: &Path) -> std::io::Result<NamedPipeClient> {
        loop {
            match ClientOptions::new().open(path) {
                Ok(client) => return Ok(client),
                Err(error) if error.raw_os_error() == Some(ERROR_PIPE_BUSY as i32) => {
                    tokio::time::sleep(Duration::from_millis(2)).await;
                }
                Err(error) => return Err(error),
            }
        }
    }

    pub async fn wait(child: &mut Child) -> Result<ExitStatus> {
        let mut interrupt = tokio::signal::windows::ctrl_c()?;
        let mut brk = tokio::signal::windows::ctrl_break()?;
        let mut close = tokio::signal::windows::ctrl_close()?;
        loop {
            tokio::select! {
                status = child.wait() => return Ok(status?),
                _ = interrupt.recv() => {}
                _ = brk.recv() => {}
                _ = close.recv() => {
                    let _ = child.start_kill();
                }
            }
        }
    }

    pub fn exit_code(status: ExitStatus) -> ExitCode {
        match status.code() {
            Some(code) => ExitCode::from(code as u8),
            None => ExitCode::from(1),
        }
    }
}
