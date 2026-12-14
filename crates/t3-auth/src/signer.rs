use hmac::{Hmac, Mac};
use sha2::Sha256;

use crate::b64;

pub struct Signer {
    key: Vec<u8>,
}

impl Signer {
    pub fn new(key: Vec<u8>) -> Self {
        Self { key }
    }

    fn mac(&self) -> Hmac<Sha256> {
        Hmac::<Sha256>::new_from_slice(&self.key).expect("HMAC accepts any key length")
    }

    pub fn sign(&self, payload: &str) -> String {
        let mut mac = self.mac();
        mac.update(payload.as_bytes());
        b64::encode(mac.finalize().into_bytes())
    }

    pub fn verify(&self, payload: &str, signature: &str) -> bool {
        let Some(tag) = b64::decode_canonical(signature) else {
            return false;
        };
        let mut mac = self.mac();
        mac.update(payload.as_bytes());
        mac.verify_slice(&tag).is_ok()
    }

    pub fn open<'a>(&self, token: &'a str) -> Option<&'a str> {
        let mut parts = token.split('.');
        let payload = parts.next().filter(|part| !part.is_empty())?;
        let signature = parts.next().filter(|part| !part.is_empty())?;
        if parts.next().is_some() || !self.verify(payload, signature) {
            return None;
        }
        Some(payload)
    }
}
