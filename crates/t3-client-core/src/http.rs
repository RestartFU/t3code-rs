use std::time::Duration;

use anyhow::{bail, Context, Result};
use serde::Deserialize;
use serde_json::Value;

use crate::dpop::ProofKey;

pub const ROUTE_CHECK_TIMEOUT: Duration = Duration::from_millis(2_500);

#[derive(Clone)]
pub struct Credential {
    pub token: String,
    pub scheme: Scheme,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scheme {
    Bearer,
    Dpop,
}

#[derive(Deserialize)]
pub struct Ticket {
    pub ticket: String,
    #[serde(rename = "expiresAt")]
    pub expires_at: String,
}

#[derive(Deserialize)]
pub struct AccessToken {
    pub access_token: String,
    pub token_type: String,
    pub expires_in: f64,
    pub scope: String,
}

pub struct Http {
    client: reqwest::Client,
    base: url::Url,
}

pub fn now_seconds() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs() as i64)
        .unwrap_or(0)
}

impl Http {
    pub fn new(base: url::Url) -> Result<Self> {
        let client = reqwest::Client::builder()
            .tcp_nodelay(true)
            .pool_idle_timeout(Duration::from_secs(90))
            .build()?;
        Ok(Self { client, base })
    }

    pub fn url(&self, path: &str) -> url::Url {
        self.base.join(path).expect("paths join onto the base url")
    }

    pub async fn descriptor(&self) -> Result<Value> {
        let response = self
            .client
            .get(self.url("/.well-known/t3/environment"))
            .timeout(ROUTE_CHECK_TIMEOUT)
            .send()
            .await?;
        if !response.status().is_success() {
            bail!("descriptor {}", response.status());
        }
        Ok(response.json().await?)
    }

    fn authorize(
        &self,
        request: reqwest::RequestBuilder,
        method: &str,
        url: &url::Url,
        credential: &Credential,
        key: Option<&ProofKey>,
    ) -> Result<reqwest::RequestBuilder> {
        Ok(match credential.scheme {
            Scheme::Bearer => {
                request.header("authorization", format!("Bearer {}", credential.token))
            }
            Scheme::Dpop => {
                let key = key.context("a DPoP session needs its proof key")?;
                request
                    .header("authorization", format!("DPoP {}", credential.token))
                    .header(
                        "dpop",
                        key.proof(method, url.as_str(), Some(&credential.token), now_seconds()),
                    )
            }
        })
    }

    pub async fn ticket(&self, credential: &Credential, key: Option<&ProofKey>) -> Result<Ticket> {
        let url = self.url("/api/auth/websocket-ticket/rpc");
        let request =
            self.authorize(self.client.post(url.clone()), "POST", &url, credential, key)?;
        let response = request.send().await?;
        if !response.status().is_success() {
            bail!(
                "ticket {}: {}",
                response.status(),
                response.text().await.unwrap_or_default()
            );
        }
        Ok(response.json().await?)
    }

    pub async fn exchange(
        &self,
        subject_token: &str,
        subject_token_type: &str,
        key: Option<&ProofKey>,
        label: Option<&str>,
    ) -> Result<AccessToken> {
        let url = self.url("/oauth/token");
        let mut form = vec![
            (
                "grant_type",
                "urn:ietf:params:oauth:grant-type:token-exchange",
            ),
            ("subject_token", subject_token),
            ("subject_token_type", subject_token_type),
            (
                "requested_token_type",
                "urn:ietf:params:oauth:token-type:access_token",
            ),
        ];
        if let Some(label) = label {
            form.push(("client_label", label));
        }
        let mut request = self.client.post(url.clone()).form(&form);
        if let Some(key) = key {
            let access = (subject_token_type == ACCESS_TOKEN_TYPE).then_some(subject_token);
            request = request.header(
                "dpop",
                key.proof("POST", url.as_str(), access, now_seconds()),
            );
        }
        let response = request.send().await?;
        if !response.status().is_success() {
            bail!(
                "token exchange {}: {}",
                response.status(),
                response.text().await.unwrap_or_default()
            );
        }
        Ok(response.json().await?)
    }
}

pub const BOOTSTRAP_TOKEN_TYPE: &str = "urn:t3:params:oauth:token-type:environment-bootstrap";
pub const ACCESS_TOKEN_TYPE: &str = "urn:ietf:params:oauth:token-type:access_token";
