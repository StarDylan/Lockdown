//! Pairing a computer (D47, P34): the loopback flow with PKCE. The hub page
//! hands the browser a one-time code for the agent's loopback port; the
//! agent swaps it, with its verifier, for its own token.

use super::AgentHub;
use crate::db;
use crate::time::{Millis, MINUTE};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine as _;
use lockdown_protocol::CALLBACK_PATH;
use sha2::{Digest, Sha256};

/// A code is good for this long, once.
pub const LINK_TTL: Millis = 5 * MINUTE;

/// A confirmed pairing, waiting for the agent to swap its code.
#[derive(Debug, Clone)]
pub struct LinkCode {
    pub person: i64,
    pub name: String,
    pub os: Option<String>,
    pub challenge: String,
    pub at: Millis,
}

/// Where the browser goes back to: always the agent's loopback port, so a
/// code can't be sent anywhere else.
pub fn callback_url(port: u16, code: &str, state: &str) -> String {
    let mut u =
        url::Url::parse(&format!("http://127.0.0.1:{port}{CALLBACK_PATH}")).expect("loopback url");
    u.query_pairs_mut()
        .append_pair("code", code)
        .append_pair("state", state);
    u.to_string()
}

pub fn challenge_of(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

impl AgentHub {
    /// Keeps a confirmed pairing and returns its one-time code. In memory:
    /// a restart only means pressing Sign in again.
    pub fn new_code(&self, link: LinkCode) -> String {
        let code = db::random_token();
        let mut g = self.lock();
        let now = link.at;
        g.codes.retain(|_, c| now - c.at < LINK_TTL);
        g.codes.insert(code.clone(), link);
        code
    }

    /// Takes a code if it's known, fresh and matches the verifier.
    pub fn take_code(&self, code: &str, verifier: &str, now: Millis) -> Option<LinkCode> {
        let c = self.lock().codes.remove(code)?;
        (now - c.at < LINK_TTL && challenge_of(verifier) == c.challenge).then_some(c)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_code_only_goes_back_to_loopback() {
        assert_eq!(
            callback_url(53682, "abc", "x y"),
            "http://127.0.0.1:53682/lockdown-callback?code=abc&state=x+y"
        );
    }

    #[test]
    fn challenge_is_base64url_sha256() {
        // RFC 7636 appendix B.
        assert_eq!(
            challenge_of("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }
}
