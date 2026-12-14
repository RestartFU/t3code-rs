use std::sync::atomic::Ordering;
use std::sync::Arc;

use base64::Engine;
use bytes::Bytes;
use http::{header, HeaderMap, HeaderName, HeaderValue, Method, Response};
use http_body_util::{BodyExt, Full};
use t3_auth::{b64, claims, dpop, iso, DESKTOP_BOOTSTRAP_SUBJECT, MCP_CLIENT_SUBJECT};
use t3_auth::{REUSABLE_DEV_SESSION_PREFIX, WEBSOCKET_TICKET_TTL_MS};

use crate::front::Body;
use crate::state::{now_ms, Cached, DescriptorKey, Shared, Template};

pub const DESCRIPTOR_PATH: &str = "/.well-known/t3/environment";
const TICKET_PATH: &str = "/api/auth/websocket-ticket";
const EARLY_ACCEPT_MARGIN_MS: i64 = 60_000;

static DPOP: HeaderName = HeaderName::from_static("dpop");
static X_FORWARDED_PROTO: HeaderName = HeaderName::from_static("x-forwarded-proto");

pub fn ticket_use(method: &Method, path: &str) -> Option<Option<&'static str>> {
    if method != Method::POST {
        return None;
    }
    match path.strip_prefix(TICKET_PATH)? {
        "" => Some(None),
        "/rpc" => Some(Some("rpc")),
        "/media" => Some(Some("media")),
        _ => None,
    }
}

fn single<'a>(headers: &'a HeaderMap, name: &HeaderName) -> Option<Option<&'a str>> {
    let mut values = headers.get_all(name).iter();
    let Some(first) = values.next() else {
        return Some(None);
    };
    if values.next().is_some() {
        return None;
    }
    first.to_str().ok().map(Some)
}

fn scheme_token<'a>(header: &'a str, scheme: &str) -> Option<&'a str> {
    let prefix = header.get(..scheme.len() + 1)?;
    if !prefix[..scheme.len()].eq_ignore_ascii_case(scheme) || !prefix.ends_with(' ') {
        return None;
    }
    let token = header[scheme.len() + 1..].trim();
    (!token.is_empty()).then_some(token)
}

pub fn request_url(headers: &HeaderMap, target: &str) -> Option<String> {
    if !target.starts_with('/') {
        return None;
    }
    let protocol = match single(headers, &X_FORWARDED_PROTO)? {
        Some("https") => "https",
        _ => "http",
    };
    let host = single(headers, &header::HOST)?.unwrap_or("localhost");
    let base = url::Url::parse(&format!("{protocol}://{host}")).ok()?;
    Some(base.join(&format!(".{target}")).ok()?.to_string())
}

fn has_session_cookie(headers: &HeaderMap) -> bool {
    headers
        .get_all(header::COOKIE)
        .iter()
        .any(|value| value.to_str().map_or(true, |value| value.contains("t3_")))
}

struct Session {
    session_id: String,
    subject: String,
    proof_key: Option<String>,
}

fn verify_session_token(shared: &Shared, token: &str, now: i64) -> Option<Session> {
    if shared.is_dev_token(token) {
        let dev = shared.dev_token.as_ref()?;
        if !shared.dev_session_usable(&dev.session_id) {
            return None;
        }
        let row = shared.session(&dev.session_id)?;
        if row.revoked || row.expires_ms <= now {
            return None;
        }
        return Some(Session {
            session_id: dev.session_id.clone(),
            subject: row.subject,
            proof_key: None,
        });
    }
    let payload = shared.signer()?.open(token)?;
    let claims = claims::session(&b64::decode_utf8(payload)?)?;
    let row = shared.session(&claims.sid)?;
    if row.revoked || (!claims.peer_link && claims.exp <= now as f64) || row.expires_ms <= now {
        return None;
    }
    Some(Session {
        session_id: claims.sid,
        subject: claims.sub,
        proof_key: claims.jkt,
    })
}

pub fn learn_dev_token(shared: &Shared, headers: &HeaderMap) {
    if shared.dev_token_active.load(Ordering::Acquire) {
        return;
    }
    let token = single(headers, &header::AUTHORIZATION)
        .flatten()
        .and_then(|value| scheme_token(value, "Bearer").or_else(|| scheme_token(value, "DPoP")));
    if token.is_some_and(|token| shared.is_dev_token(token)) {
        shared.dev_token_active.store(true, Ordering::Release);
    }
}

pub fn issue_ticket(
    shared: &Shared,
    parts: &http::request::Parts,
    use_: Option<&str>,
) -> Option<Response<Body>> {
    let template = shared
        .ticket_templates
        .lock()
        .ok()?
        .get(&parts.headers.get(header::ORIGIN).cloned())
        .cloned()?;
    let has_body = parts.headers.contains_key(header::TRANSFER_ENCODING)
        || parts
            .headers
            .get(header::CONTENT_LENGTH)
            .is_some_and(|length| length != "0");
    if has_body || has_session_cookie(&parts.headers) {
        return None;
    }
    let authorization = single(&parts.headers, &header::AUTHORIZATION)??;
    let bearer = scheme_token(authorization, "Bearer");
    let dpop_token = scheme_token(authorization, "DPoP");
    let token = bearer.or(dpop_token)?;
    let now = now_ms();
    let session = verify_session_token(shared, token, now)?;
    if session.subject == MCP_CLIENT_SUBJECT {
        return None;
    }
    let target = parts.uri.path_and_query()?.as_str();
    let marker = match &session.proof_key {
        Some(proof_key) => {
            if dpop_token != Some(token) {
                return None;
            }
            let proof = single(&parts.headers, &DPOP)??;
            let url = request_url(&parts.headers, target)?;
            let verified = dpop::verify(
                proof,
                &dpop::Expected {
                    method: parts.method.as_str(),
                    url: &url,
                    now_seconds: now.div_euclid(1000),
                    thumbprint: Some(proof_key),
                    access_token: Some(token),
                },
            )?;
            Some(verified)
        }
        None if dpop_token.is_some() => return None,
        None => None,
    };
    if let Some(proof) = marker {
        let contents = format!(
            "thumbprint={}\njti={}\niat={}\nconsumedAt={}",
            proof.thumbprint,
            proof.jti,
            proof.iat,
            iso::format_millis(now)
        );
        let key = dpop::replay_key(&proof.thumbprint, &proof.jti);
        if !shared.create_replay_marker(&key, &contents).ok()? {
            return None;
        }
    }
    let proof_key = match use_ {
        Some("rpc") => session.proof_key.as_deref(),
        _ => None,
    };
    let expires = now + WEBSOCKET_TICKET_TTL_MS;
    let payload = b64::encode(claims::encode_ticket(
        &session.session_id,
        use_,
        proof_key,
        now,
        expires,
    ));
    let ticket = format!("{payload}.{}", shared.signer()?.sign(&payload));
    let body = format!(
        r#"{{"ticket":{},"expiresAt":"{}"}}"#,
        serde_json::to_string(&ticket).ok()?,
        iso::format_millis(expires)
    );
    tracing::debug!("issued a websocket ticket without the server");
    Some(respond(&template, Bytes::from(body)))
}

pub fn respond(template: &Template, body: Bytes) -> Response<Body> {
    let mut response = Response::new(
        Full::new(body.clone())
            .map_err(|never| match never {})
            .boxed(),
    );
    *response.status_mut() = template.status;
    *response.version_mut() = template.version;
    *response.headers_mut() = template.headers.clone();
    *response.extensions_mut() = template.extensions.clone();
    let headers = response.headers_mut();
    if headers.contains_key(header::DATE) {
        headers.insert(header::DATE, http_date());
    }
    if headers.contains_key(header::CONTENT_LENGTH) {
        headers.insert(header::CONTENT_LENGTH, HeaderValue::from(body.len()));
    }
    response
}

fn http_date() -> HeaderValue {
    HeaderValue::from_str(&httpdate::fmt_http_date(std::time::SystemTime::now()))
        .expect("dates are valid header values")
}

pub struct EarlyAccept {
    pub compress: bool,
    pub template: Arc<Template>,
}

pub fn early_accept(shared: &Shared, parts: &http::request::Parts) -> Option<EarlyAccept> {
    let template = shared.upgrade_template.lock().ok()?.clone()?;
    if parts.method != Method::GET
        || parts.uri.path() != "/ws"
        || parts.headers.contains_key(header::SEC_WEBSOCKET_PROTOCOL)
        || single(&parts.headers, &header::SEC_WEBSOCKET_VERSION)?? != "13"
        || base64::engine::general_purpose::STANDARD
            .decode(single(&parts.headers, &header::SEC_WEBSOCKET_KEY)??)
            .ok()?
            .len()
            != 16
    {
        return None;
    }
    let query = parts.uri.query().unwrap_or("");
    let mut protocol = None;
    let mut ticket = None;
    let mut query_proof = None;
    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "orchestrationProtocol" if protocol.is_none() => protocol = Some(value),
            "wsTicket" => ticket = Some(value),
            "dpop" => query_proof = Some(value),
            _ => {}
        }
    }
    if protocol.as_deref() != Some("2") {
        return None;
    }
    let ticket = ticket.filter(|ticket| !ticket.trim().is_empty())?;
    let payload = shared.signer()?.open(&ticket)?;
    let claims = claims::ticket(&b64::decode_utf8(payload)?)?;
    if claims.sid.starts_with(REUSABLE_DEV_SESSION_PREFIX)
        && !shared.dev_session_usable(&claims.sid)
    {
        return None;
    }
    let now = now_ms();
    let deadline = now + EARLY_ACCEPT_MARGIN_MS;
    if claims.exp <= deadline as f64 {
        return None;
    }
    let row = shared.session(&claims.sid)?;
    if row.revoked || row.expires_ms <= deadline || row.subject == MCP_CLIENT_SUBJECT {
        return None;
    }
    if claims.aud.as_deref().is_some_and(|aud| aud != "rpc") {
        return None;
    }
    if let Some(proof_key) = &claims.jkt {
        let proof = match single(&parts.headers, &DPOP)? {
            Some(proof) => proof.to_owned(),
            None => query_proof?.into_owned(),
        };
        let url = request_url(&parts.headers, parts.uri.path_and_query()?.as_str())?;
        let expected = dpop::Expected {
            method: parts.method.as_str(),
            url: &url,
            now_seconds: now.div_euclid(1000),
            thumbprint: Some(proof_key),
            access_token: Some(&ticket),
        };
        let verified = dpop::verify(&proof, &expected)?;
        dpop::verify(
            &proof,
            &dpop::Expected {
                now_seconds: deadline.div_euclid(1000),
                ..expected
            },
        )?;
        if shared.replay_marker_exists(&dpop::replay_key(&verified.thumbprint, &verified.jti))? {
            return None;
        }
    }
    Some(EarlyAccept {
        compress: row.subject != DESKTOP_BOOTSTRAP_SUBJECT,
        template,
    })
}

pub fn descriptor_key(headers: &HeaderMap) -> DescriptorKey {
    (
        headers.get(header::ORIGIN).cloned(),
        headers.get(header::ACCEPT_ENCODING).cloned(),
    )
}

pub fn cached_descriptor(cached: &Cached) -> Response<Body> {
    respond(&cached.template, cached.body.clone())
}
