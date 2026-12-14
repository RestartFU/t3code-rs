use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use anyhow::Result;
use bytes::Bytes;
use futures_util::{SinkExt, StreamExt};
use http::{header, HeaderName, Request, Response, StatusCode};
use http_body_util::BodyExt;
use hyper::body::Incoming;
use hyper::client::conn::http1::SendRequest;
use hyper::upgrade::Upgraded;
use hyper_util::rt::TokioIo;
use t3_rpc::{is_partial_frame, parse_client_text, PONG_FRAME, SOCKET_HEARTBEAT_INTERVAL_SECS};
use tokio::sync::mpsc;
use tokio::time::{interval_at, Instant, MissedTickBehavior};
use yawc::{Frame, OpCode, Options, Role, WebSocket};

use crate::fast::EarlyAccept;
use crate::front::{empty, Body};
use crate::state::{Shared, Template};

const MAX_MESSAGE_BYTES: usize = 100 * 1024 * 1024;

fn upstream_options() -> Options {
    Options::default()
        .without_compression()
        .with_limits(MAX_MESSAGE_BYTES, MAX_MESSAGE_BYTES)
        .with_no_delay()
}

fn client_options() -> Options {
    Options::default()
        .with_balanced_compression()
        .with_limits(MAX_MESSAGE_BYTES, MAX_MESSAGE_BYTES)
        .with_no_delay()
}

const HANDSHAKE_HEADERS: [HeaderName; 5] = [
    header::CONNECTION,
    header::UPGRADE,
    header::SEC_WEBSOCKET_ACCEPT,
    header::SEC_WEBSOCKET_EXTENSIONS,
    header::SEC_WEBSOCKET_PROTOCOL,
];

fn plain_client_options() -> Options {
    Options::default()
        .without_compression()
        .with_limits(MAX_MESSAGE_BYTES, MAX_MESSAGE_BYTES)
        .with_no_delay()
}

fn upstream_handshake(request: &Request<()>, body: Incoming) -> Result<Request<Incoming>> {
    let mut upstream_request = Request::builder()
        .method(request.method().clone())
        .uri(request.uri().clone())
        .version(request.version())
        .body(body)?;
    *upstream_request.headers_mut() = request.headers().clone();
    upstream_request
        .headers_mut()
        .remove(header::SEC_WEBSOCKET_EXTENSIONS);
    Ok(upstream_request)
}

pub fn accept_early(
    request: Request<Incoming>,
    mut sender: SendRequest<Incoming>,
    early: EarlyAccept,
    shared: Arc<Shared>,
) -> Result<Response<Body>> {
    let (parts, body) = request.into_parts();
    let mut request = Request::from_parts(parts, ());
    let upstream_request = upstream_handshake(&request, body)?;
    let options = if early.compress {
        client_options()
    } else {
        plain_client_options()
    };
    let (client_response, client_upgrade) =
        match WebSocket::upgrade_with_options(&mut request, options) {
            Ok(pair) => pair,
            Err(error) => {
                tracing::debug!("client handshake rejected: {error}");
                return Ok(crate::front::plain(StatusCode::BAD_REQUEST, "Bad Request"));
            }
        };
    let (mut parts, _) = client_response.into_parts();
    for (name, value) in &early.template.headers {
        if !HANDSHAKE_HEADERS.contains(name) {
            parts.headers.append(name.clone(), value.clone());
        }
    }
    let upstream = async move {
        let rejected = || Frame::close(yawc::close::CloseCode::Error, b"");
        let mut response = sender
            .send_request(upstream_request)
            .await
            .map_err(|error| {
                tracing::debug!("upstream handshake failed: {error}");
                rejected()
            })?;
        if response.status() != StatusCode::SWITCHING_PROTOCOLS {
            tracing::warn!(
                status = %response.status(),
                "the server refused a socket the daemon had accepted"
            );
            if let Ok(mut template) = shared.upgrade_template.lock() {
                *template = None;
            }
            return Err(rejected());
        }
        let upgraded = hyper::upgrade::on(&mut response).await.map_err(|error| {
            tracing::debug!("upstream upgrade failed: {error}");
            rejected()
        })?;
        WebSocket::from_stream(TokioIo::new(upgraded), Role::Client, upstream_options()).map_err(
            |error| {
                tracing::debug!("upstream websocket setup failed: {error}");
                rejected()
            },
        )
    };
    tokio::spawn(async move {
        match client_upgrade.await {
            Ok(client) => pump(client, upstream).await,
            Err(error) => tracing::debug!("client upgrade did not complete: {error}"),
        }
    });
    tracing::debug!("accepted a socket before the server answered");
    Ok(Response::from_parts(parts, empty()))
}

pub async fn bridge(
    request: Request<Incoming>,
    mut sender: SendRequest<Incoming>,
    shared: Arc<Shared>,
) -> Result<Response<Body>> {
    let (parts, body) = request.into_parts();
    let mut request = Request::from_parts(parts, ());
    let upstream_request = upstream_handshake(&request, body)?;
    let mut upstream_response = sender.send_request(upstream_request).await?;
    if upstream_response.status() != StatusCode::SWITCHING_PROTOCOLS {
        return Ok(upstream_response.map(BodyExt::boxed));
    }
    if let Ok(mut template) = shared.upgrade_template.lock() {
        let (parts, _) = Response::new(()).into_parts();
        *template = Some(Arc::new(Template {
            headers: upstream_response.headers().clone(),
            status: upstream_response.status(),
            version: upstream_response.version(),
            extensions: parts.extensions,
        }));
    }
    let upstream_upgrade = hyper::upgrade::on(&mut upstream_response);
    let (client_response, client_upgrade) =
        match WebSocket::upgrade_with_options(&mut request, client_options()) {
            Ok(pair) => pair,
            Err(error) => {
                tracing::debug!("client handshake rejected after upstream accepted: {error}");
                return Ok(crate::front::plain(StatusCode::BAD_REQUEST, "Bad Request"));
            }
        };
    let (mut parts, _) = client_response.into_parts();
    for (name, value) in upstream_response.headers() {
        if !HANDSHAKE_HEADERS.contains(name) {
            parts.headers.append(name.clone(), value.clone());
        }
    }
    if let Some(protocol) = upstream_response
        .headers()
        .get(header::SEC_WEBSOCKET_PROTOCOL)
    {
        parts
            .headers
            .insert(header::SEC_WEBSOCKET_PROTOCOL, protocol.clone());
    }
    tokio::spawn(async move {
        let (client, upstream) = match tokio::join!(client_upgrade, upstream_upgrade) {
            (Ok(client), Ok(upstream)) => (client, upstream),
            (client, upstream) => {
                tracing::debug!(
                    client_ok = client.is_ok(),
                    upstream_ok = upstream.is_ok(),
                    "websocket upgrade did not complete"
                );
                return;
            }
        };
        let upstream = match WebSocket::from_stream(
            TokioIo::new(upstream),
            Role::Client,
            upstream_options(),
        ) {
            Ok(upstream) => upstream,
            Err(error) => {
                tracing::debug!("upstream websocket setup failed: {error}");
                return;
            }
        };
        pump(client, std::future::ready(Ok(upstream))).await;
    });
    Ok(Response::from_parts(parts, empty()))
}

enum ToClient {
    Upstream(Frame),
    LocalPongs(usize),
    Close(Frame),
}

pub type UpstreamSocket = WebSocket<TokioIo<Upgraded>>;

async fn pump<C, F>(client: WebSocket<C>, upstream: F)
where
    C: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin + Send + 'static,
    F: Future<Output = Result<UpstreamSocket, Frame>> + Send + 'static,
{
    let (mut client_tx, mut client_rx) = client.split();
    let (to_client, mut queue) = mpsc::channel::<ToClient>(256);
    let (to_upstream, mut from_client) = mpsc::channel::<Frame>(1024);

    let writer = tokio::spawn(async move {
        let heartbeat = Duration::from_secs(SOCKET_HEARTBEAT_INTERVAL_SECS);
        let mut ticker = interval_at(Instant::now() + heartbeat, Duration::from_secs(1));
        ticker.set_missed_tick_behavior(MissedTickBehavior::Delay);
        let mut last_write = Instant::now();
        let mut mid_split = false;
        let mut pending_pongs = 0usize;
        loop {
            let item = tokio::select! {
                item = queue.recv() => item,
                _ = ticker.tick() => {
                    if !mid_split && last_write.elapsed() >= heartbeat {
                        if client_tx.send(Frame::text(PONG_FRAME)).await.is_err() {
                            break;
                        }
                        last_write = Instant::now();
                    }
                    continue;
                }
            };
            let Some(item) = item else { break };
            let result = match item {
                ToClient::Upstream(frame) => {
                    if frame.opcode() == OpCode::Text {
                        mid_split = is_partial_frame(frame.as_str());
                    }
                    let sent = client_tx.send(frame).await;
                    if sent.is_ok() && !mid_split {
                        flush_pongs(&mut client_tx, &mut pending_pongs).await
                    } else {
                        sent
                    }
                }
                ToClient::LocalPongs(count) => {
                    pending_pongs += count;
                    if mid_split {
                        Ok(())
                    } else {
                        flush_pongs(&mut client_tx, &mut pending_pongs).await
                    }
                }
                ToClient::Close(frame) => {
                    let _ = client_tx.send(frame).await;
                    break;
                }
            };
            if result.is_err() {
                break;
            }
            last_write = Instant::now();
        }
        let _ = client_tx.close().await;
    });

    let upstream_side = {
        let to_client = to_client.clone();
        tokio::spawn(async move {
            let upstream = match upstream.await {
                Ok(upstream) => upstream,
                Err(close) => {
                    let _ = to_client.send(ToClient::Close(close)).await;
                    return;
                }
            };
            let (mut upstream_tx, mut upstream_rx) = upstream.split();
            let reader = tokio::spawn(async move {
                while let Some(frame) = upstream_rx.next().await {
                    let item = match frame.opcode() {
                        OpCode::Text => ToClient::Upstream(Frame::text(frame.payload().clone())),
                        OpCode::Binary => {
                            ToClient::Upstream(Frame::binary(frame.payload().clone()))
                        }
                        OpCode::Close => ToClient::Close(close_like(&frame)),
                        _ => continue,
                    };
                    let closing = matches!(item, ToClient::Close(_));
                    if to_client.send(item).await.is_err() || closing {
                        return;
                    }
                }
                let _ = to_client
                    .send(ToClient::Close(Frame::close(
                        yawc::close::CloseCode::Away,
                        b"",
                    )))
                    .await;
            });
            while let Some(frame) = from_client.recv().await {
                let closing = frame.opcode() == OpCode::Close;
                if upstream_tx.send(frame).await.is_err() || closing {
                    break;
                }
            }
            let _ = upstream_tx.close().await;
            let _ = reader.await;
        })
    };

    while let Some(frame) = client_rx.next().await {
        let forward = match frame.opcode() {
            OpCode::Text => {
                if let Some(parsed) = parse_client_text(frame.as_str()) {
                    if parsed.is_only_pings() {
                        if to_client
                            .send(ToClient::LocalPongs(parsed.messages.len()))
                            .await
                            .is_err()
                        {
                            break;
                        }
                        continue;
                    }
                }
                Frame::text(frame.payload().clone())
            }
            OpCode::Binary => Frame::binary(frame.payload().clone()),
            OpCode::Close => {
                let _ = to_upstream.send(close_like(&frame)).await;
                break;
            }
            _ => continue,
        };
        if to_upstream.send(forward).await.is_err() {
            break;
        }
    }
    drop(to_upstream);
    drop(to_client);
    let _ = upstream_side.await;
    let _ = writer.await;
}

async fn flush_pongs<S>(sink: &mut S, pending: &mut usize) -> Result<(), yawc::WebSocketError>
where
    S: futures_util::Sink<Frame, Error = yawc::WebSocketError> + Unpin,
{
    while *pending > 0 {
        sink.send(Frame::text(Bytes::from_static(PONG_FRAME.as_bytes())))
            .await?;
        *pending -= 1;
    }
    Ok(())
}

fn close_like(frame: &Frame) -> Frame {
    let code = frame.close_code().unwrap_or(yawc::close::CloseCode::Normal);
    let reason = frame.close_reason().ok().flatten().unwrap_or("").to_owned();
    Frame::close(code, reason)
}
