use p256::ecdsa::signature::hazmat::PrehashVerifier;
use p256::ecdsa::{Signature, VerifyingKey};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};

use crate::b64;

pub const MAX_CLOCK_SKEW_SECONDS: i64 = 300;
const MAX_SAFE_INTEGER: f64 = 9_007_199_254_740_991.0;

pub struct Proof {
    pub thumbprint: String,
    pub jti: String,
    pub iat: i64,
}

pub struct Expected<'a> {
    pub method: &'a str,
    pub url: &'a str,
    pub now_seconds: i64,
    pub thumbprint: Option<&'a str>,
    pub access_token: Option<&'a str>,
}

pub fn verify(proof: &str, expected: &Expected<'_>) -> Option<Proof> {
    if proof.trim().is_empty() {
        return None;
    }
    let mut parts = proof.split('.');
    let header = parts.next().filter(|part| !part.is_empty())?;
    let payload = parts.next().filter(|part| !part.is_empty())?;
    let signature = parts.next().filter(|part| !part.is_empty())?;
    if parts.next().is_some() {
        return None;
    }
    let header_json: Value = serde_json::from_str(&b64::decode_utf8(header)?).ok()?;
    let payload_json: Value = serde_json::from_str(&b64::decode_utf8(payload)?).ok()?;
    let header_object = header_json.as_object()?;
    if text(header_object, "typ")? != "dpop+jwt" || text(header_object, "alg")? != "ES256" {
        return None;
    }
    let jwk = header_object.get("jwk")?.as_object()?;
    if text(jwk, "kty")? != "EC" || text(jwk, "crv")? != "P-256" || jwk.contains_key("d") {
        return None;
    }
    let x = text(jwk, "x").filter(|x| !x.is_empty())?;
    let y = text(jwk, "y").filter(|y| !y.is_empty())?;
    let claims = payload_json.as_object()?;
    let htm = text(claims, "htm").filter(|htm| !htm.is_empty() && htm.is_ascii())?;
    let htu = text(claims, "htu").filter(|htu| !htu.is_empty())?;
    let jti = text(claims, "jti").filter(|jti| !jti.is_empty())?;
    let iat = claims
        .get("iat")?
        .as_f64()
        .filter(|iat| iat.is_finite() && iat.fract() == 0.0 && iat.abs() <= MAX_SAFE_INTEGER)?
        as i64;
    let ath = match claims.get("ath") {
        None => None,
        Some(value) => Some(value.as_str()?),
    };

    let thumbprint = thumbprint(x, y);
    if expected
        .thumbprint
        .is_some_and(|expected| !expected.is_empty() && expected != thumbprint)
    {
        return None;
    }
    if !htm.eq_ignore_ascii_case(expected.method) || !expected.method.is_ascii() {
        return None;
    }
    if normalize_htu(expected.url)? != htu {
        return None;
    }
    if let Some(token) = expected.access_token.filter(|token| !token.is_empty()) {
        if ath != Some(access_token_hash(token).as_str()) {
            return None;
        }
    }
    let signature = Signature::from_slice(&b64::decode_canonical(signature)?).ok()?;
    let x = b64::decode_canonical(x).filter(|x| x.len() == 32)?;
    let y = b64::decode_canonical(y).filter(|y| y.len() == 32)?;
    let mut point = Vec::with_capacity(65);
    point.push(0x04);
    point.extend_from_slice(&x);
    point.extend_from_slice(&y);
    let key = VerifyingKey::from_sec1_bytes(&point).ok()?;
    let digest = Sha256::digest(format!("{header}.{payload}").as_bytes());
    key.verify_prehash(&digest, &signature).ok()?;
    if (expected.now_seconds - iat).abs() > MAX_CLOCK_SKEW_SECONDS {
        return None;
    }
    Some(Proof {
        thumbprint,
        jti: jti.to_owned(),
        iat,
    })
}

pub fn thumbprint(x: &str, y: &str) -> String {
    let quote = |value: &str| serde_json::to_string(value).expect("strings serialize");
    let input = format!(
        r#"{{"crv":"P-256","kty":"EC","x":{},"y":{}}}"#,
        quote(x),
        quote(y)
    );
    b64::encode(Sha256::digest(input.as_bytes()))
}

pub fn access_token_hash(token: &str) -> String {
    b64::encode(Sha256::digest(token.as_bytes()))
}

pub fn normalize_htu(url: &str) -> Option<String> {
    let mut parsed = url::Url::parse(url).ok()?;
    parsed.set_fragment(None);
    parsed.set_query(None);
    Some(parsed.to_string())
}

pub fn replay_key(thumbprint: &str, jti: &str) -> String {
    b64::encode(Sha256::digest(format!("{thumbprint}:{jti}").as_bytes()))
}

fn text<'a>(object: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    object.get(key)?.as_str()
}
