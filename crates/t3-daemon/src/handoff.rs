use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use socket2::{Domain, Protocol, Socket, Type};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;

use crate::state::Shared;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ListenRequest {
    host: Option<String>,
    port: u16,
    #[serde(default)]
    ipv6_only: bool,
}

#[derive(Serialize)]
#[serde(untagged)]
enum ListenReply {
    Bound {
        ok: bool,
        address: String,
        family: &'static str,
        port: u16,
    },
    Failed {
        ok: bool,
        code: String,
        errno: i32,
        message: String,
    },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StateDirNotice {
    state_dir: PathBuf,
}

pub async fn serve<S>(control: S, socket_path: PathBuf) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Send + 'static,
{
    let (read, mut write) = tokio::io::split(control);
    let mut lines = BufReader::new(read).lines();
    let shared = Arc::new(Shared::new());
    let request: ListenRequest = loop {
        let Some(line) = lines.next_line().await? else {
            return Ok(());
        };
        if let Ok(notice) = serde_json::from_str::<StateDirNotice>(&line) {
            shared.set_state_dir(notice.state_dir);
            continue;
        }
        break serde_json::from_str(&line)?;
    };
    {
        let shared = shared.clone();
        tokio::spawn(async move {
            while let Ok(Some(line)) = lines.next_line().await {
                if let Ok(notice) = serde_json::from_str::<StateDirNotice>(&line) {
                    shared.set_state_dir(notice.state_dir);
                }
            }
        });
    }
    let (reply, listener) = match bind(&request).await {
        Ok(listener) => {
            let local = listener.local_addr()?;
            (
                ListenReply::Bound {
                    ok: true,
                    address: node_address(local.ip()),
                    family: if local.is_ipv4() { "IPv4" } else { "IPv6" },
                    port: local.port(),
                },
                Some(listener),
            )
        }
        Err(error) => {
            let (code, errno) = listen_error(&error);
            (
                ListenReply::Failed {
                    ok: false,
                    code: code.to_owned(),
                    errno,
                    message: error.to_string(),
                },
                None,
            )
        }
    };
    let mut payload = serde_json::to_vec(&reply)?;
    payload.push(b'\n');
    write.write_all(&payload).await?;
    let Some(listener) = listener else {
        return Ok(());
    };
    let upstream = Arc::new(socket_path);
    loop {
        let (stream, peer) = listener.accept().await?;
        let _ = stream.set_nodelay(true);
        let upstream = upstream.clone();
        let shared = shared.clone();
        tokio::spawn(async move {
            if let Err(error) = crate::front::serve_connection(stream, peer, upstream, shared).await
            {
                tracing::debug!(%peer, "connection ended: {error:#}");
            }
        });
    }
}

async fn bind(request: &ListenRequest) -> std::io::Result<TcpListener> {
    let addresses: Vec<SocketAddr> = match request.host.as_deref() {
        None => vec![
            SocketAddr::new(IpAddr::V6(Ipv6Addr::UNSPECIFIED), request.port),
            SocketAddr::new(IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED), request.port),
        ],
        Some(host) => {
            let host = host.trim_start_matches('[').trim_end_matches(']');
            tokio::net::lookup_host((host, request.port))
                .await?
                .take(1)
                .collect()
        }
    };
    let mut last_error = None;
    for address in addresses {
        match bind_one(address, request.ipv6_only) {
            Ok(listener) => return Ok(listener),
            Err(error) => last_error = Some(error),
        }
    }
    Err(last_error.unwrap_or_else(|| std::io::Error::from(std::io::ErrorKind::AddrNotAvailable)))
}

fn bind_one(address: SocketAddr, ipv6_only: bool) -> std::io::Result<TcpListener> {
    let socket = Socket::new(
        Domain::for_address(address),
        Type::STREAM,
        Some(Protocol::TCP),
    )?;
    if address.is_ipv6() {
        socket.set_only_v6(ipv6_only)?;
    }
    #[cfg(unix)]
    socket.set_reuse_address(true)?;
    socket.set_nonblocking(true)?;
    socket.bind(&address.into())?;
    socket.listen(511)?;
    TcpListener::from_std(socket.into())
}

pub fn node_address(ip: IpAddr) -> String {
    ip.to_string()
}

#[cfg(unix)]
fn listen_error(error: &std::io::Error) -> (&'static str, i32) {
    let code = match error.raw_os_error() {
        Some(libc::EADDRINUSE) => "EADDRINUSE",
        Some(libc::EADDRNOTAVAIL) => "EADDRNOTAVAIL",
        Some(libc::EACCES) => "EACCES",
        Some(libc::EAFNOSUPPORT) => "EAFNOSUPPORT",
        _ => match error.kind() {
            std::io::ErrorKind::NotFound => "ENOTFOUND",
            _ => "EINVAL",
        },
    };
    (code, -error.raw_os_error().unwrap_or(0))
}

#[cfg(windows)]
fn listen_error(error: &std::io::Error) -> (&'static str, i32) {
    const WSAEACCES: i32 = 10013;
    const WSAEAFNOSUPPORT: i32 = 10047;
    const WSAEADDRINUSE: i32 = 10048;
    const WSAEADDRNOTAVAIL: i32 = 10049;
    match error.raw_os_error() {
        Some(WSAEADDRINUSE) => ("EADDRINUSE", -4091),
        Some(WSAEADDRNOTAVAIL) => ("EADDRNOTAVAIL", -4090),
        Some(WSAEACCES) => ("EACCES", -4092),
        Some(WSAEAFNOSUPPORT) => ("EAFNOSUPPORT", -4089),
        _ => match error.kind() {
            std::io::ErrorKind::NotFound => ("ENOTFOUND", -3008),
            _ => ("EINVAL", -4071),
        },
    }
}
