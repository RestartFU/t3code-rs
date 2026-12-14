use p256::ecdsa::signature::hazmat::PrehashSigner;
use p256::ecdsa::{Signature, SigningKey};
use sha2::{Digest, Sha256};
use t3_auth::{b64, claims, dpop, iso, signer::Signer};

#[test]
fn iso_matches_to_iso_string() {
    assert_eq!(iso::format_millis(0), "1970-01-01T00:00:00.000Z");
    assert_eq!(
        iso::format_millis(1_765_725_600_123),
        "2025-12-14T15:20:00.123Z"
    );
    assert_eq!(
        iso::format_millis(253_402_300_799_999),
        "9999-12-31T23:59:59.999Z"
    );
    assert_eq!(iso::format_millis(-1), "1969-12-31T23:59:59.999Z");
    for ms in [0, 951_782_400_000, 1_765_725_600_123, 253_402_300_799_999] {
        assert_eq!(iso::parse_millis(&iso::format_millis(ms)), Some(ms));
    }
    assert_eq!(iso::parse_millis("2026-02-29T00:00:00.000Z"), None);
    assert_eq!(iso::parse_millis("2026-12-14T04:13:44Z"), None);
}

#[test]
fn tickets_round_trip_through_the_signer() {
    let signer = Signer::new(vec![7; 32]);
    let payload = b64::encode(claims::encode_ticket("abc", Some("rpc"), None, 1, 300_001));
    let token = format!("{payload}.{}", signer.sign(&payload));
    let opened = signer.open(&token).expect("valid");
    let ticket = claims::ticket(&b64::decode_utf8(opened).unwrap()).unwrap();
    assert_eq!(ticket.sid, "abc");
    assert_eq!(ticket.aud.as_deref(), Some("rpc"));
    assert_eq!(ticket.exp, 300_001.0);
    assert!(signer.open(&format!("{token}.x")).is_none());
    assert!(signer
        .open(&format!("{payload}.{}=", signer.sign(&payload)))
        .is_none());
    assert!(Signer::new(vec![8; 32]).open(&token).is_none());
}

#[test]
fn ticket_claims_keep_struct_order() {
    assert_eq!(
        claims::encode_ticket("s", Some("rpc"), Some("k"), 1, 2),
        r#"{"v":1,"kind":"websocket","sid":"s","aud":"rpc","jkt":"k","iat":1,"exp":2}"#
    );
    assert_eq!(
        claims::encode_ticket("s", None, None, 1, 2),
        r#"{"v":1,"kind":"websocket","sid":"s","iat":1,"exp":2}"#
    );
}

#[test]
fn session_claims_reject_unknown_scopes() {
    let base = r#"{"v":1,"kind":"session","sid":"a","sub":"browser","scopes":["orchestration:read"],"method":"bearer-access-token","iat":1,"exp":2}"#;
    assert!(claims::session(base).is_some());
    assert!(claims::session(&base.replace("orchestration:read", "nope")).is_none());
    assert!(claims::session(&base.replace(r#""sid":"a""#, r#""sid":" a""#)).is_none());
}

fn proof(key: &SigningKey, htm: &str, htu: &str, iat: i64, ath: Option<&str>) -> String {
    let point = key.verifying_key().to_encoded_point(false);
    let header = format!(
        r#"{{"typ":"dpop+jwt","alg":"ES256","jwk":{{"kty":"EC","crv":"P-256","x":"{}","y":"{}"}}}}"#,
        b64::encode(point.x().unwrap()),
        b64::encode(point.y().unwrap())
    );
    let ath = ath
        .map(|ath| format!(r#","ath":"{ath}""#))
        .unwrap_or_default();
    let payload = format!(r#"{{"htm":"{htm}","htu":"{htu}","jti":"j1","iat":{iat}{ath}}}"#);
    let signing_input = format!("{}.{}", b64::encode(header), b64::encode(payload));
    let signature: Signature = key
        .sign_prehash(&Sha256::digest(signing_input.as_bytes()))
        .unwrap();
    format!("{signing_input}.{}", b64::encode(signature.to_bytes()))
}

#[test]
fn dpop_proofs_verify_like_the_server() {
    let key = SigningKey::from_slice(&[3; 32]).unwrap();
    let point = key.verifying_key().to_encoded_point(false);
    let thumbprint = dpop::thumbprint(
        &b64::encode(point.x().unwrap()),
        &b64::encode(point.y().unwrap()),
    );
    let ath = dpop::access_token_hash("ticket");
    let good = proof(&key, "get", "http://h:1/ws", 1000, Some(&ath));
    let expected = dpop::Expected {
        method: "GET",
        url: "http://h:1/ws?wsTicket=ticket#x",
        now_seconds: 1200,
        thumbprint: Some(&thumbprint),
        access_token: Some("ticket"),
    };
    let verified = dpop::verify(&good, &expected).expect("valid proof");
    assert_eq!(verified.thumbprint, thumbprint);
    assert_eq!(verified.jti, "j1");
    assert!(dpop::verify(
        &good,
        &dpop::Expected {
            now_seconds: 1301,
            ..expected
        }
    )
    .is_none());
    assert!(dpop::verify(
        &good,
        &dpop::Expected {
            method: "POST",
            ..expected
        }
    )
    .is_none());
    assert!(dpop::verify(
        &good,
        &dpop::Expected {
            thumbprint: Some("other"),
            ..expected
        }
    )
    .is_none());
    assert!(dpop::verify(
        &good,
        &dpop::Expected {
            access_token: Some("other"),
            ..expected
        }
    )
    .is_none());
    let tampered = format!("{good}A");
    assert!(dpop::verify(&tampered, &expected).is_none());
}

#[test]
fn desktop_bootstrap_tokens_match_upstream() {
    use t3_auth::desktop_bootstrap::{current_token, is_valid, WINDOW_MS};
    let now = 1_765_700_000_000;
    let token = current_token("secret-abc", now);
    assert_eq!(
        token,
        "d520f0e6a6b9fc7000a3a8a80cf4abe7b0468a73f3ed170e7f7968a10d4f5ead"
    );
    assert!(is_valid("secret-abc", &token, now + WINDOW_MS));
    assert!(!is_valid("secret-abc", &token, now + 2 * WINDOW_MS));
    assert!(!is_valid("secret-abd", &token, now));
}
