use serde_json::Value;

pub const PING_FRAME: &str = r#"{"_tag":"Ping"}"#;
pub const PONG_FRAME: &str = r#"{"_tag":"Pong"}"#;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct RequestId(pub String);

impl RequestId {
    fn from_value(value: &Value) -> Option<Self> {
        match value {
            Value::String(s) => Some(Self(s.clone())),
            Value::Number(n) => Some(Self(n.to_string())),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum ClientMessage {
    Request { id: RequestId, tag: String },
    Ack { request_id: RequestId },
    Interrupt { request_id: RequestId },
    Ping,
    Eof,
    Unknown,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ClientText {
    pub messages: Vec<ClientMessage>,
    pub batched: bool,
}

impl ClientText {
    pub fn is_only_pings(&self) -> bool {
        !self.messages.is_empty() && self.messages.iter().all(|m| *m == ClientMessage::Ping)
    }
}

pub fn parse_client_text(text: &str) -> Option<ClientText> {
    let value: Value = serde_json::from_str(text).ok()?;
    Some(match value {
        Value::Array(items) => ClientText {
            messages: items.iter().map(classify).collect(),
            batched: true,
        },
        other => ClientText {
            messages: vec![classify(&other)],
            batched: false,
        },
    })
}

fn classify(value: &Value) -> ClientMessage {
    let Some(tag) = value.get("_tag").and_then(Value::as_str) else {
        return ClientMessage::Unknown;
    };
    let request_id = || value.get("requestId").and_then(RequestId::from_value);
    match tag {
        "Request" => match (
            value.get("id").and_then(RequestId::from_value),
            value.get("tag").and_then(Value::as_str),
        ) {
            (Some(id), Some(tag)) => ClientMessage::Request {
                id,
                tag: tag.to_owned(),
            },
            _ => ClientMessage::Unknown,
        },
        "Ack" => request_id().map_or(ClientMessage::Unknown, |request_id| ClientMessage::Ack {
            request_id,
        }),
        "Interrupt" => request_id().map_or(ClientMessage::Unknown, |request_id| {
            ClientMessage::Interrupt { request_id }
        }),
        "Ping" => ClientMessage::Ping,
        "Eof" => ClientMessage::Eof,
        _ => ClientMessage::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn client_ping_frame_is_only_pings() {
        assert!(parse_client_text(PING_FRAME).unwrap().is_only_pings());
        assert!(parse_client_text(r#"[{"_tag":"Ping"},{"_tag":"Ping"}]"#)
            .unwrap()
            .is_only_pings());
        assert!(
            !parse_client_text(r#"[{"_tag":"Ping"},{"_tag":"Ack","requestId":"1"}]"#)
                .unwrap()
                .is_only_pings()
        );
        assert!(!parse_client_text("[]").unwrap().is_only_pings());
    }

    #[test]
    fn requests_keep_ids_and_tags() {
        let parsed = parse_client_text(
            r#"{"_tag":"Request","id":"42","tag":"orchestration.subscribeShell","payload":{},"headers":[]}"#,
        )
        .unwrap();
        assert_eq!(
            parsed.messages,
            vec![ClientMessage::Request {
                id: RequestId("42".into()),
                tag: "orchestration.subscribeShell".into()
            }]
        );
        let ack = parse_client_text(r#"{"_tag":"Ack","requestId":7}"#).unwrap();
        assert_eq!(
            ack.messages,
            vec![ClientMessage::Ack {
                request_id: RequestId("7".into())
            }]
        );
    }

    #[test]
    fn garbage_is_not_parsed() {
        assert!(parse_client_text("not json").is_none());
    }
}
