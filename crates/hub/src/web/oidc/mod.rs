//! The OIDC client (D46): discovery, authorization code flow with PKCE.
//!
//! The ID token comes straight from the token endpoint over HTTPS, so its
//! issuer, audience, expiry and nonce are checked but not its signature
//! (OIDC Core 3.1.3.7, item 6).

use crate::time::Millis;
use anyhow::{anyhow, bail, Context, Result};
use base64::engine::general_purpose::{URL_SAFE, URL_SAFE_NO_PAD};
use base64::Engine as _;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::sync::Mutex;
use tokio::sync::OnceCell;

#[derive(Debug, Clone)]
pub struct OidcConfig {
    pub issuer: String,
    pub client_id: String,
    pub client_secret: String,
    /// Members of this group are Lockdown admins.
    pub admin_group: String,
    /// The claim that lists the person's groups.
    pub groups_claim: String,
}

#[derive(Debug, Clone, Deserialize)]
struct Discovery {
    authorization_endpoint: String,
    token_endpoint: String,
    #[serde(default)]
    userinfo_endpoint: Option<String>,
}

pub struct Oidc {
    cfg: OidcConfig,
    redirect_uri: String,
    http: reqwest::Client,
    meta: OnceCell<Discovery>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Claims {
    pub sub: String,
    pub name: Option<String>,
    pub email: Option<String>,
    pub username: Option<String>,
    pub groups: Vec<String>,
}

impl Claims {
    pub fn display_name(&self) -> String {
        self.name
            .clone()
            .or_else(|| self.username.clone())
            .or_else(|| self.email.clone())
            .unwrap_or_else(|| self.sub.clone())
    }
}

pub(super) struct PendingLogin {
    pub verifier: String,
    pub nonce: String,
    pub next: String,
    pub at: Millis,
}

/// Sign-ins in progress, and people who signed in but aren't linked to a
/// hub person yet. Kept in memory: a restart only means signing in again.
#[derive(Default)]
pub struct Pending {
    pub(super) logins: Mutex<HashMap<String, PendingLogin>>,
    pub(super) links: Mutex<HashMap<String, (Claims, String, Millis)>>,
}

fn random_b64(n: usize) -> String {
    use rand::RngCore;
    let mut b = vec![0u8; n];
    rand::thread_rng().fill_bytes(&mut b);
    URL_SAFE_NO_PAD.encode(b)
}

fn pkce_challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn strings(v: &Value) -> Vec<String> {
    match v {
        Value::Array(a) => a
            .iter()
            .filter_map(|x| x.as_str().map(str::to_string))
            .collect(),
        Value::String(s) => s
            .split([',', ' '])
            .filter(|x| !x.is_empty())
            .map(str::to_string)
            .collect(),
        _ => vec![],
    }
}

/// Reads and checks the ID token's claims.
pub fn check_id_token(
    id_token: &str,
    issuer: &str,
    client_id: &str,
    nonce: &str,
    now_secs: i64,
) -> Result<Value> {
    let payload = id_token
        .split('.')
        .nth(1)
        .context("the ID token isn't a JWT")?;
    let bytes = URL_SAFE_NO_PAD
        .decode(payload.trim_end_matches('='))
        .or_else(|_| URL_SAFE.decode(payload))
        .context("the ID token's payload isn't base64")?;
    let c: Value = serde_json::from_slice(&bytes).context("the ID token's payload isn't JSON")?;
    let iss = c["iss"].as_str().unwrap_or_default();
    if iss.trim_end_matches('/') != issuer.trim_end_matches('/') {
        bail!("the ID token is from {iss:?}, not {issuer:?}");
    }
    if !strings(&c["aud"]).iter().any(|a| a == client_id) {
        bail!("the ID token isn't for this client");
    }
    if c["exp"].as_i64().unwrap_or(0) < now_secs - 60 {
        bail!("the ID token has expired");
    }
    if c["nonce"].as_str() != Some(nonce) {
        bail!("the ID token's nonce doesn't match");
    }
    if c["sub"].as_str().unwrap_or_default().is_empty() {
        bail!("the ID token has no subject");
    }
    Ok(c)
}

impl Oidc {
    pub fn new(cfg: OidcConfig, public_url: &str) -> Result<Self> {
        Ok(Oidc {
            redirect_uri: format!("{public_url}/auth/callback"),
            cfg,
            http: reqwest::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build()?,
            meta: OnceCell::new(),
        })
    }

    pub fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    async fn meta(&self) -> Result<&Discovery> {
        self.meta
            .get_or_try_init(|| async {
                let url = format!(
                    "{}/.well-known/openid-configuration",
                    self.cfg.issuer.trim_end_matches('/')
                );
                let d: Discovery = self
                    .http
                    .get(&url)
                    .send()
                    .await
                    .with_context(|| format!("reading {url}"))?
                    .error_for_status()?
                    .json()
                    .await
                    .with_context(|| format!("reading {url}"))?;
                Ok::<_, anyhow::Error>(d)
            })
            .await
    }

    pub async fn authorize_url(
        &self,
        pending: &Pending,
        next: &str,
        now: Millis,
    ) -> Result<String> {
        let meta = self.meta().await?;
        let state = random_b64(24);
        let verifier = random_b64(48);
        let nonce = random_b64(24);
        let mut u = url::Url::parse(&meta.authorization_endpoint)?;
        u.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.cfg.client_id)
            .append_pair("redirect_uri", &self.redirect_uri)
            .append_pair("scope", "openid profile email groups")
            .append_pair("state", &state)
            .append_pair("nonce", &nonce)
            .append_pair("code_challenge", &pkce_challenge(&verifier))
            .append_pair("code_challenge_method", "S256");
        let mut logins = pending.logins.lock().unwrap();
        logins.retain(|_, p| now - p.at < 15 * 60_000);
        logins.insert(
            state,
            PendingLogin {
                verifier,
                nonce,
                next: next.to_string(),
                at: now,
            },
        );
        Ok(u.to_string())
    }

    pub async fn finish(
        &self,
        code: &str,
        verifier: &str,
        nonce: &str,
        now: Millis,
    ) -> Result<Claims> {
        let meta = self.meta().await?;
        let resp = self
            .http
            .post(&meta.token_endpoint)
            .basic_auth(&self.cfg.client_id, Some(&self.cfg.client_secret))
            .form(&[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", &self.redirect_uri),
                ("client_id", &self.cfg.client_id),
                ("code_verifier", verifier),
            ])
            .send()
            .await
            .context("calling the token endpoint")?;
        if !resp.status().is_success() {
            let status = resp.status();
            let body = resp.text().await.unwrap_or_default();
            bail!(
                "the token endpoint said {status}: {}",
                body.chars().take(300).collect::<String>()
            );
        }
        let tokens: Value = resp.json().await?;
        let id_token = tokens["id_token"].as_str().ok_or_else(|| {
            anyhow!("the provider returned no ID token (is the openid scope allowed?)")
        })?;
        let mut c = check_id_token(
            id_token,
            &self.cfg.issuer,
            &self.cfg.client_id,
            nonce,
            now / 1000,
        )?;

        // Fill in from userinfo, which some providers use for groups.
        if let (Some(ui), Some(at)) = (&meta.userinfo_endpoint, tokens["access_token"].as_str()) {
            if let Ok(r) = self.http.get(ui).bearer_auth(at).send().await {
                if let Ok(info) = r.json::<Value>().await {
                    if info["sub"] == c["sub"] {
                        if let (Some(obj), Some(extra)) = (c.as_object_mut(), info.as_object()) {
                            for (k, v) in extra {
                                obj.entry(k.clone()).or_insert_with(|| v.clone());
                            }
                        }
                    }
                }
            }
        }
        let s = |k: &str| c[k].as_str().filter(|v| !v.is_empty()).map(str::to_string);
        Ok(Claims {
            sub: s("sub").unwrap_or_default(),
            name: s("name"),
            email: s("email"),
            username: s("preferred_username"),
            groups: strings(&c[self.cfg.groups_claim.as_str()]),
        })
    }

    pub fn is_admin(&self, c: &Claims) -> bool {
        c.groups.iter().any(|g| g == &self.cfg.admin_group)
    }
}

#[cfg(test)]
mod tests;
