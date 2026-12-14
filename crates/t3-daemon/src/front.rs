use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Arc;

use anyhow::{Context, Result};
use bytes::Bytes;
use http::{header, HeaderMap, Request, Response, StatusCode};
use http_body_util::{combinators::BoxBody, BodyExt, Empty, Full};
use hyper::body::Incoming;
use hyper::client::conn::http1::SendRequest;
use hyper::service::service_fn;
use hyper_util::rt::TokioIo;
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpStream, UnixStream};
use tokio::sync::Mutex;

pub type Body = BoxBody<Bytes, hyper::Error>;

pub struct Peer {
    pub remote: SocketAddr,
    pub local: SocketAddr,
}

struct Connection {
    peer: Peer,
    upstream_path: Arc<PathBuf>,
    sender: Mutex<Option<SendRequest<Incoming>>>,
}

pub async fn serve_connection(
    stream: TcpStream,
    remote: SocketAddr,
    upstream_path: Arc<PathBuf>,
) -> Result<()> {
    let local = stream.local_addr()?;
    let connection = Arc::new(Connection {
        peer: Peer { remote, local },
        upstream_path,
        sender: Mutex::new(None),
    });
    let service = service_fn(move |request| {
        let connection = connection.clone();
        async move { Ok::<_, std::convert::Infallible>(connection.handle(request).await) }
    });
    hyper::server::conn::http1::Builder::new()
        .preserve_header_case(true)
        .title_case_headers(false)
        .serve_connection(TokioIo::new(stream), service)
        .with_upgrades()
        .await?;
    Ok(())
}

impl Connection {
    async fn handle(&self, request: Request<Incoming>) -> Response<Body> {
        match self.forward(request).await {
            Ok(response) => response,
            Err(error) => {
                tracing::warn!("upstream request failed: {error:#}");
                plain(StatusCode::BAD_GATEWAY, "Bad Gateway")
            }
        }
    }

    async fn forward(&self, request: Request<Incoming>) -> Result<Response<Body>> {
        if is_websocket_upgrade(request.headers()) && request.uri().path() == "/ws" {
            let sender = self.take_sender().await?;
            return crate::ws::bridge(request, sender).await;
        }
        if is_upgrade(request.headers()) {
            let sender = self.take_sender().await?;
            return tunnel(request, sender).await;
        }
        let mut guard = self.sender.lock().await;
        let mut sender = match guard.take() {
            Some(sender) => match ready(sender).await {
                Some(sender) => sender,
                None => self.connect().await?,
            },
            None => self.connect().await?,
        };
        let response = sender.send_request(request).await;
        *guard = Some(sender);
        Ok(response?.map(BodyExt::boxed))
    }

    async fn take_sender(&self) -> Result<SendRequest<Incoming>> {
        let mut guard = self.sender.lock().await;
        match guard.take() {
            Some(sender) => match ready(sender).await {
                Some(sender) => Ok(sender),
                None => self.connect().await,
            },
            None => self.connect().await,
        }
    }

    async fn connect(&self) -> Result<SendRequest<Incoming>> {
        let mut stream = UnixStream::connect(self.upstream_path.as_path())
            .await
            .context("connecting to the T3 Code server")?;
        stream.write_all(peer_header(&self.peer).as_bytes()).await?;
        let (sender, connection) = hyper::client::conn::http1::Builder::new()
            .preserve_header_case(true)
            .handshake(TokioIo::new(stream))
            .await?;
        tokio::spawn(async move {
            if let Err(error) = connection.with_upgrades().await {
                tracing::debug!("upstream connection ended: {error}");
            }
        });
        Ok(sender)
    }
}

async fn ready(mut sender: SendRequest<Incoming>) -> Option<SendRequest<Incoming>> {
    sender.ready().await.ok().map(|()| sender)
}

pub fn peer_header(peer: &Peer) -> String {
    let family = if peer.local.is_ipv4() { "IPv4" } else { "IPv6" };
    format!(
        "T3PEER {family} {} {} {} {}\r\n",
        crate::handoff::node_address(peer.remote.ip()),
        peer.remote.port(),
        crate::handoff::node_address(peer.local.ip()),
        peer.local.port()
    )
}

async fn tunnel(
    mut request: Request<Incoming>,
    mut sender: SendRequest<Incoming>,
) -> Result<Response<Body>> {
    let client_upgrade = hyper::upgrade::on(&mut request);
    let (parts, body) = request.into_parts();
    let mut response = sender
        .send_request(Request::from_parts(parts, body))
        .await?;
    if response.status() != StatusCode::SWITCHING_PROTOCOLS {
        return Ok(response.map(BodyExt::boxed));
    }
    let upstream_upgrade = hyper::upgrade::on(&mut response);
    tokio::spawn(async move {
        let (client, upstream) = match tokio::try_join!(client_upgrade, upstream_upgrade) {
            Ok(pair) => pair,
            Err(error) => {
                tracing::debug!("upgrade failed: {error}");
                return;
            }
        };
        let mut client = TokioIo::new(client);
        let mut upstream = TokioIo::new(upstream);
        let _ = tokio::io::copy_bidirectional(&mut client, &mut upstream).await;
    });
    let (parts, _) = response.into_parts();
    Ok(Response::from_parts(parts, empty()))
}

pub fn is_upgrade(headers: &HeaderMap) -> bool {
    headers.contains_key(header::UPGRADE)
        && headers
            .get_all(header::CONNECTION)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .any(|token| token.trim().eq_ignore_ascii_case("upgrade"))
}

pub fn is_websocket_upgrade(headers: &HeaderMap) -> bool {
    is_upgrade(headers)
        && headers
            .get(header::UPGRADE)
            .and_then(|v| v.to_str().ok())
            .is_some_and(|v| v.eq_ignore_ascii_case("websocket"))
}

pub fn empty() -> Body {
    Empty::<Bytes>::new()
        .map_err(|never| match never {})
        .boxed()
}

pub fn plain(status: StatusCode, text: &'static str) -> Response<Body> {
    let mut response = Response::new(
        Full::new(Bytes::from_static(text.as_bytes()))
            .map_err(|never| match never {})
            .boxed(),
    );
    *response.status_mut() = status;
    response
}
