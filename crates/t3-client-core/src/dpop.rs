use p256::ecdsa::signature::hazmat::PrehashSigner;
use p256::ecdsa::{Signature, SigningKey};
use p256::elliptic_curve::rand_core::OsRng;
use sha2::{Digest, Sha256};
use t3_auth::{b64, dpop};

pub struct ProofKey {
    key: SigningKey,
    x: String,
    y: String,
}

impl ProofKey {
    pub fn generate() -> Self {
        Self::from_signing_key(SigningKey::random(&mut OsRng))
    }

    pub fn from_secret(bytes: &[u8]) -> Option<Self> {
        SigningKey::from_slice(bytes)
            .ok()
            .map(Self::from_signing_key)
    }

    pub fn secret(&self) -> Vec<u8> {
        self.key.to_bytes().to_vec()
    }

    fn from_signing_key(key: SigningKey) -> Self {
        let point = key.verifying_key().to_encoded_point(false);
        let x = b64::encode(point.x().expect("uncompressed point"));
        let y = b64::encode(point.y().expect("uncompressed point"));
        Self { key, x, y }
    }

    pub fn thumbprint(&self) -> String {
        dpop::thumbprint(&self.x, &self.y)
    }

    pub fn proof(
        &self,
        method: &str,
        url: &str,
        access_token: Option<&str>,
        now_seconds: i64,
    ) -> String {
        let header = serde_json::json!({
            "typ": "dpop+jwt",
            "alg": "ES256",
            "jwk": { "kty": "EC", "crv": "P-256", "x": self.x, "y": self.y },
        });
        let mut claims = serde_json::json!({
            "htm": method,
            "htu": dpop::normalize_htu(url).unwrap_or_else(|| url.to_owned()),
            "jti": uuid::Uuid::new_v4().to_string(),
            "iat": now_seconds,
        });
        if let Some(token) = access_token {
            claims["ath"] = dpop::access_token_hash(token).into();
        }
        let signing_input = format!(
            "{}.{}",
            b64::encode(header.to_string()),
            b64::encode(claims.to_string())
        );
        let signature: Signature = self
            .key
            .sign_prehash(&Sha256::digest(signing_input.as_bytes()))
            .expect("P-256 signing does not fail");
        format!("{signing_input}.{}", b64::encode(signature.to_bytes()))
    }
}
