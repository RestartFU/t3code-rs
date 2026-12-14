use hmac::{Hmac, Mac};
use sha2::Sha256;
use subtle::ConstantTimeEq;

pub const WINDOW_MS: i64 = 12 * 60 * 60 * 1000;

fn window_index(now_ms: i64) -> i64 {
    now_ms.div_euclid(WINDOW_MS)
}

fn derive(secret: &str, window: i64) -> String {
    let mut mac = Hmac::<Sha256>::new_from_slice(secret.as_bytes()).expect("hmac takes any key");
    mac.update(format!("t3-desktop-bootstrap:{window}").as_bytes());
    mac.finalize()
        .into_bytes()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

pub fn current_token(secret: &str, now_ms: i64) -> String {
    derive(secret, window_index(now_ms))
}

pub fn is_valid(secret: &str, token: &str, now_ms: i64) -> bool {
    let current = window_index(now_ms);
    [current - 1, current, current + 1]
        .into_iter()
        .any(|window| bool::from(derive(secret, window).as_bytes().ct_eq(token.as_bytes())))
}
