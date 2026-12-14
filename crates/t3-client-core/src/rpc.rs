use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::{mpsc, oneshot, watch};
use tokio::time::Instant;
use yawc::{Frame, OpCode, Options, WebSocket};

use crate::frames::FrameJoiner;

pub const PING_INTERVAL: Duration = Duration::from_secs(5);
pub const LIVENESS_TIMEOUT: Duration = Duration::from_secs(15);
pub const OPEN_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_MESSAGE_BYTES: usize = 100 * 1024 * 1024;
const BYTE_WINDOWED_STREAMS: [&str; 2] = ["terminal.attach", "terminal.observe"];

static NEXT_REQUEST_ID: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone)]
pub enum RpcError {
    Failure(Value),
    Defect(Value),
    Closed(String),
}

impl std::fmt::Display for RpcError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RpcError::Failure(cause) => write!(f, "request failed: {cause}"),
            RpcError::Defect(defect) => write!(f, "server defect: {defect}"),
            RpcError::Closed(reason) => write!(f, "connection closed: {reason}"),
        }
    }
}

impl std::error::Error for RpcError {}

pub enum StreamEvent {
    Items(Vec<Value>),
    End(Result<(), RpcError>),
}

enum Pending {
    Unary(oneshot::Sender<Result<Value, RpcError>>),
    Stream {
        events: mpsc::UnboundedSender<StreamEvent>,
        chunks: u32,
        byte_windowed: bool,
    },
}

struct Inner {
    out: mpsc::UnboundedSender<String>,
    pending: Mutex<HashMap<u64, Pending>>,
    ack_window: AtomicU32,
    closed: watch::Sender<Option<String>>,
}

#[derive(Clone)]
pub struct Session {
    inner: Arc<Inner>,
}

pub struct Subscription {
    pub id: u64,
    pub events: mpsc::UnboundedReceiver<StreamEvent>,
    session: Session,
}

impl Drop for Subscription {
    fn drop(&mut self) {
        let removed = self.session.inner.pending.lock().unwrap().remove(&self.id);
        if removed.is_some() {
            let _ = self
                .session
                .inner
                .out
                .send(json!({ "_tag": "Interrupt", "requestId": self.id }).to_string());
        }
    }
}

fn client_options() -> Options {
    Options::default()
        .with_balanced_compression()
        .with_limits(MAX_MESSAGE_BYTES, MAX_MESSAGE_BYTES)
        .with_no_delay()
}

impl Session {
    pub async fn open(
        url: url::Url,
        headers: &[(String, String)],
        ack_window: u32,
    ) -> Result<Self> {
        let mut request = yawc::HttpRequestBuilder::new();
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let socket = tokio::time::timeout(
            OPEN_TIMEOUT,
            WebSocket::connect(url)
                .with_options(client_options())
                .with_request(request),
        )
        .await
        .context("opening the socket timed out")??;
        let (mut sink, mut stream) = socket.split();
        let (out, mut outgoing) = mpsc::unbounded_channel::<String>();
        let (closed, _) = watch::channel(None);
        let inner = Arc::new(Inner {
            out,
            pending: Mutex::new(HashMap::new()),
            ack_window: AtomicU32::new(ack_window.clamp(1, 4)),
            closed,
        });
        let last_inbound = Arc::new(Mutex::new(Instant::now()));

        let writer_inner = inner.clone();
        tokio::spawn(async move {
            let mut closed = writer_inner.closed.subscribe();
            loop {
                tokio::select! {
                    message = outgoing.recv() => {
                        let Some(message) = message else { break };
                        if sink.send(Frame::text(message)).await.is_err() {
                            break;
                        }
                    }
                    _ = closed.changed() => break,
                }
            }
            let _ = sink.close().await;
        });

        let reader_inner = inner.clone();
        let reader_inbound = last_inbound.clone();
        tokio::spawn(async move {
            let mut joiner = FrameJoiner::default();
            let reason = loop {
                let Some(frame) = stream.next().await else {
                    break "socket ended".to_owned();
                };
                *reader_inbound.lock().unwrap() = Instant::now();
                match frame.opcode() {
                    OpCode::Text => {
                        let text = joiner.join(frame.as_str());
                        reader_inner.dispatch(&text);
                    }
                    OpCode::Close => {
                        break format!(
                            "closed by the server ({})",
                            frame.close_code().map(u16::from).unwrap_or(1005)
                        )
                    }
                    _ => {}
                }
            };
            reader_inner.close(reason);
        });

        let pinger_inner = inner.clone();
        tokio::spawn(async move {
            let mut closed = pinger_inner.closed.subscribe();
            let mut last_ping: Option<Instant> = None;
            loop {
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(250)) => {}
                    _ = closed.changed() => return,
                }
                let inbound = *last_inbound.lock().unwrap();
                let idle = inbound.elapsed();
                if idle >= LIVENESS_TIMEOUT {
                    pinger_inner.close("ping timeout".to_owned());
                    return;
                }
                let due = idle >= PING_INTERVAL
                    && last_ping
                        .is_none_or(|sent| sent < inbound || sent.elapsed() >= PING_INTERVAL);
                if due {
                    last_ping = Some(Instant::now());
                    let _ = pinger_inner.out.send(r#"{"_tag":"Ping"}"#.to_owned());
                }
            }
        });

        Ok(Self { inner })
    }

    pub fn set_ack_window(&self, window: u32) {
        self.inner
            .ack_window
            .store(window.clamp(1, 4), Ordering::Relaxed);
    }

    pub fn closed(&self) -> watch::Receiver<Option<String>> {
        self.inner.closed.subscribe()
    }

    pub fn is_closed(&self) -> bool {
        self.inner.closed.borrow().is_some()
    }

    pub fn close(&self) {
        self.inner.close("closed by the client".to_owned());
    }

    fn send_request(&self, id: u64, tag: &str, payload: Value) -> Result<(), RpcError> {
        if let Some(reason) = self.inner.closed.borrow().clone() {
            return Err(RpcError::Closed(reason));
        }
        let message =
            json!({ "_tag": "Request", "id": id, "tag": tag, "payload": payload, "headers": [] });
        self.inner
            .out
            .send(message.to_string())
            .map_err(|_| RpcError::Closed("socket writer ended".to_owned()))
    }

    pub async fn request(&self, tag: &str, payload: Value) -> Result<Value, RpcError> {
        let id = NEXT_REQUEST_ID.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.inner
            .pending
            .lock()
            .unwrap()
            .insert(id, Pending::Unary(tx));
        if let Err(error) = self.send_request(id, tag, payload) {
            self.inner.pending.lock().unwrap().remove(&id);
            return Err(error);
        }
        rx.await
            .unwrap_or_else(|_| Err(RpcError::Closed("session dropped".to_owned())))
    }

    pub fn subscribe(&self, tag: &str, payload: Value) -> Result<Subscription, RpcError> {
        let id = NEXT_REQUEST_ID.fetch_add(1, Ordering::Relaxed);
        let (events, rx) = mpsc::unbounded_channel();
        self.inner.pending.lock().unwrap().insert(
            id,
            Pending::Stream {
                events,
                chunks: 0,
                byte_windowed: BYTE_WINDOWED_STREAMS.contains(&tag),
            },
        );
        if let Err(error) = self.send_request(id, tag, payload) {
            self.inner.pending.lock().unwrap().remove(&id);
            return Err(error);
        }
        Ok(Subscription {
            id,
            events: rx,
            session: self.clone(),
        })
    }
}

impl Inner {
    fn close(&self, reason: String) {
        let first = self.closed.send_if_modified(|current| {
            if current.is_some() {
                return false;
            }
            *current = Some(reason.clone());
            true
        });
        if !first {
            return;
        }
        let pending: Vec<Pending> = self
            .pending
            .lock()
            .unwrap()
            .drain()
            .map(|(_, p)| p)
            .collect();
        for entry in pending {
            let error = RpcError::Closed(reason.clone());
            match entry {
                Pending::Unary(tx) => {
                    let _ = tx.send(Err(error));
                }
                Pending::Stream { events, .. } => {
                    let _ = events.send(StreamEvent::End(Err(error)));
                }
            }
        }
    }

    fn dispatch(&self, text: &str) {
        let Ok(value) = serde_json::from_str::<Value>(text) else {
            return;
        };
        match value {
            Value::Array(messages) => messages
                .into_iter()
                .for_each(|message| self.message(message)),
            message => self.message(message),
        }
    }

    fn message(&self, mut message: Value) {
        let tag = message
            .get("_tag")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let request_id = message.get("requestId").and_then(Value::as_u64);
        match (tag.as_str(), request_id) {
            ("Chunk", Some(id)) => {
                let values = match message.get_mut("values").map(Value::take) {
                    Some(Value::Array(values)) => values,
                    _ => return,
                };
                let mut pending = self.pending.lock().unwrap();
                if let Some(Pending::Stream {
                    events,
                    chunks,
                    byte_windowed,
                }) = pending.get_mut(&id)
                {
                    let _ = events.send(StreamEvent::Items(values));
                    *chunks += 1;
                    let window = if *byte_windowed {
                        1
                    } else {
                        self.ack_window.load(Ordering::Relaxed)
                    };
                    if *chunks % window == 0 {
                        let _ = self
                            .out
                            .send(json!({ "_tag": "Ack", "requestId": id }).to_string());
                    }
                }
            }
            ("Exit", Some(id)) => {
                let Some(entry) = self.pending.lock().unwrap().remove(&id) else {
                    return;
                };
                let exit = message
                    .get_mut("exit")
                    .map(Value::take)
                    .unwrap_or(Value::Null);
                let result = match exit.get("_tag").and_then(Value::as_str) {
                    Some("Success") => Ok(exit.get("value").cloned().unwrap_or(Value::Null)),
                    _ => Err(RpcError::Failure(
                        exit.get("cause").cloned().unwrap_or(exit),
                    )),
                };
                match entry {
                    Pending::Unary(tx) => {
                        let _ = tx.send(result);
                    }
                    Pending::Stream { events, .. } => {
                        let _ = events.send(StreamEvent::End(result.map(|_| ())));
                    }
                }
            }
            ("Defect", _) => {
                let defect = message.get("defect").cloned().unwrap_or(Value::Null);
                let pending: Vec<Pending> = self
                    .pending
                    .lock()
                    .unwrap()
                    .drain()
                    .map(|(_, p)| p)
                    .collect();
                for entry in pending {
                    match entry {
                        Pending::Unary(tx) => {
                            let _ = tx.send(Err(RpcError::Defect(defect.clone())));
                        }
                        Pending::Stream { events, .. } => {
                            let _ = events
                                .send(StreamEvent::End(Err(RpcError::Defect(defect.clone()))));
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

pub fn closed_error(reason: Option<String>) -> anyhow::Error {
    anyhow!(reason.unwrap_or_else(|| "connection closed".to_owned()))
}
