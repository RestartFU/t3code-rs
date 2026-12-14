use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::os::unix::net::UnixStream as StdUnixStream;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::Result;
use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpSocket, UnixStream};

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

pub async fn serve(handoff: StdUnixStream, socket_path: PathBuf) -> Result<()> {
    handoff.set_nonblocking(true)?;
    let stream = UnixStream::from_std(handoff)?;
    let (read, mut write) = stream.into_split();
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
        Err(error) => (
            ListenReply::Failed {
                ok: false,
                code: errno_code(&error),
                errno: -error.raw_os_error().unwrap_or(0),
                message: error.to_string(),
            },
            None,
        ),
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
    let socket = if address.is_ipv4() {
        TcpSocket::new_v4()?
    } else {
        let socket = TcpSocket::new_v6()?;
        set_ipv6_only(&socket, ipv6_only)?;
        socket
    };
    socket.set_reuseaddr(true)?;
    socket.bind(address)?;
    socket.listen(511)
}

fn set_ipv6_only(socket: &TcpSocket, enabled: bool) -> std::io::Result<()> {
    use std::os::fd::AsRawFd;
    let value: libc::c_int = enabled.into();
    let result = unsafe {
        libc::setsockopt(
            socket.as_raw_fd(),
            libc::IPPROTO_IPV6,
            libc::IPV6_V6ONLY,
            (&value as *const libc::c_int).cast(),
            std::mem::size_of::<libc::c_int>() as libc::socklen_t,
        )
    };
    if result == -1 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

pub fn node_address(ip: IpAddr) -> String {
    ip.to_string()
}

fn errno_code(error: &std::io::Error) -> String {
    match error.raw_os_error() {
        Some(libc::EADDRINUSE) => "EADDRINUSE",
        Some(libc::EADDRNOTAVAIL) => "EADDRNOTAVAIL",
        Some(libc::EACCES) => "EACCES",
        Some(libc::EAFNOSUPPORT) => "EAFNOSUPPORT",
        _ => match error.kind() {
            std::io::ErrorKind::NotFound => "ENOTFOUND",
            _ => "EINVAL",
        },
    }
    .to_owned()
}
