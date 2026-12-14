use serde_json::{Map, Value};

use crate::{is_entity_id, SCOPES, SESSION_METHODS};

const MAX_DATE_MS: f64 = 8.64e15;
const RUNTIME_MODES: [&str; 4] = [
    "approval-required",
    "auto-accept-edits",
    "auto",
    "full-access",
];
const TICKET_USES: [&str; 2] = ["rpc", "media"];

pub struct SessionClaims {
    pub sid: String,
    pub sub: String,
    pub method: String,
    pub jkt: Option<String>,
    pub peer_link: bool,
    pub exp: f64,
}

pub struct TicketClaims {
    pub sid: String,
    pub aud: Option<String>,
    pub jkt: Option<String>,
    pub exp: f64,
}

pub fn session(json: &str) -> Option<SessionClaims> {
    let value: Value = serde_json::from_str(json).ok()?;
    let claims = value.as_object()?;
    let version = number(claims, "v")?;
    if version != 1.0 && version != 2.0 {
        return None;
    }
    if text(claims, "kind")? != "session" {
        return None;
    }
    let sid = text(claims, "sid").filter(|sid| is_entity_id(sid))?;
    let sub = text(claims, "sub")?;
    let scopes = claims.get("scopes")?.as_array()?;
    if !scopes
        .iter()
        .all(|scope| scope.as_str().is_some_and(|scope| SCOPES.contains(&scope)))
    {
        return None;
    }
    let method = text(claims, "method").filter(|method| SESSION_METHODS.contains(method))?;
    let jkt = optional_text(claims, "jkt")?;
    if let Some(mode) = optional_text(claims, "rtc")? {
        if !RUNTIME_MODES.contains(&mode) {
            return None;
        }
    }
    let peer_link = optional_one(claims, "plk")?;
    optional_one(claims, "rnw")?;
    number(claims, "iat")?;
    let exp = date_number(claims, "exp")?;
    Some(SessionClaims {
        sid: sid.to_owned(),
        sub: sub.to_owned(),
        method: method.to_owned(),
        jkt: jkt.map(str::to_owned),
        peer_link,
        exp,
    })
}

pub fn ticket(json: &str) -> Option<TicketClaims> {
    let value: Value = serde_json::from_str(json).ok()?;
    let claims = value.as_object()?;
    if number(claims, "v")? != 1.0 || text(claims, "kind")? != "websocket" {
        return None;
    }
    let sid = text(claims, "sid").filter(|sid| is_entity_id(sid))?;
    let aud = optional_text(claims, "aud")?;
    if aud.is_some_and(|aud| !TICKET_USES.contains(&aud)) {
        return None;
    }
    let jkt = optional_text(claims, "jkt")?;
    number(claims, "iat")?;
    let exp = date_number(claims, "exp")?;
    Some(TicketClaims {
        sid: sid.to_owned(),
        aud: aud.map(str::to_owned),
        jkt: jkt.map(str::to_owned),
        exp,
    })
}

pub fn encode_ticket(
    sid: &str,
    aud: Option<&str>,
    jkt: Option<&str>,
    iat: i64,
    exp: i64,
) -> String {
    let quote = |value: &str| serde_json::to_string(value).expect("strings serialize");
    let mut json = format!(r#"{{"v":1,"kind":"websocket","sid":{}"#, quote(sid));
    if let Some(aud) = aud {
        json.push_str(&format!(r#","aud":{}"#, quote(aud)));
    }
    if let Some(jkt) = jkt {
        json.push_str(&format!(r#","jkt":{}"#, quote(jkt)));
    }
    json.push_str(&format!(r#","iat":{iat},"exp":{exp}}}"#));
    json
}

fn text<'a>(claims: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    claims.get(key)?.as_str()
}

fn number(claims: &Map<String, Value>, key: &str) -> Option<f64> {
    claims.get(key)?.as_f64().filter(|value| value.is_finite())
}

fn date_number(claims: &Map<String, Value>, key: &str) -> Option<f64> {
    number(claims, key).filter(|value| value.abs() <= MAX_DATE_MS)
}

fn optional_text<'a>(claims: &'a Map<String, Value>, key: &str) -> Option<Option<&'a str>> {
    match claims.get(key) {
        None => Some(None),
        Some(value) => value.as_str().map(Some),
    }
}

fn optional_one(claims: &Map<String, Value>, key: &str) -> Option<bool> {
    match claims.get(key) {
        None => Some(false),
        Some(value) => (value.as_f64() == Some(1.0)).then_some(true),
    }
}
