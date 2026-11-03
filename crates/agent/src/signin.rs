//! Linking this computer to the hub (D47, P34): the native-app loopback
//! flow with PKCE. The person signs in to the hub page in their own
//! browser; the agent never talks to the OIDC provider.

use anyhow::{anyhow, bail, Context, Result};
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use base64::Engine;
use lockdown_protocol::{TokenRequest, TokenResponse, CALLBACK_PATH, LINK_PATH, TOKEN_PATH};
use rand::RngCore;
use sha2::{Digest, Sha256};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

/// How long the agent waits for the browser to come back.
const WAIT: Duration = Duration::from_secs(10 * 60);

fn random(n: usize) -> String {
    let mut b = vec![0u8; n];
    rand::thread_rng().fill_bytes(&mut b);
    URL_SAFE_NO_PAD.encode(b)
}

/// `(verifier, challenge)`: the challenge is the base64url SHA-256 of the
/// verifier.
pub fn pkce() -> (String, String) {
    let verifier = random(32);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    (verifier, challenge)
}

/// `<hub>/devices/link?…`. An empty name lets the hub suggest
/// "Dylan's Mac".
pub fn link_url(hub: &str, port: u16, state: &str, challenge: &str) -> Result<String> {
    let mut u = url::Url::parse(hub)
        .with_context(|| format!("{hub:?} isn't a hub address"))?
        .join(LINK_PATH)?;
    u.query_pairs_mut()
        .append_pair("name", "")
        .append_pair("os", crate::platform::OS)
        .append_pair("port", &port.to_string())
        .append_pair("state", state)
        .append_pair("challenge", challenge);
    Ok(u.into())
}

/// From the request line `GET /lockdown-callback?code=…&state=… HTTP/1.1`,
/// the code and state.
pub fn parse_callback(line: &str) -> Option<(String, String)> {
    let target = line.strip_prefix("GET ")?.split(' ').next()?;
    let u = url::Url::parse(&format!("http://127.0.0.1{target}")).ok()?;
    if u.path() != CALLBACK_PATH {
        return None;
    }
    let get = |k: &str| {
        u.query_pairs()
            .find(|(n, _)| n == k)
            .map(|(_, v)| v.into_owned())
    };
    Some((get("code")?, get("state")?))
}

/// Runs the whole flow (blocking; call it from its own thread) and
/// returns the token the hub issued. Setting `cancel` gives up waiting.
pub fn sign_in(hub: &str, cancel: &AtomicBool) -> Result<TokenResponse> {
    let listener = TcpListener::bind(("127.0.0.1", 0)).context("listen on loopback")?;
    let port = listener.local_addr()?.port();
    let (verifier, challenge) = pkce();
    let state = random(16);
    crate::platform::open_url(&link_url(hub, port, &state, &challenge)?);

    let (code, got_state) = wait_for_browser(&listener, cancel)?;
    if got_state != state {
        bail!("the browser came back from a different sign-in; press Sign in again");
    }
    let url = url::Url::parse(hub)?.join(TOKEN_PATH)?;
    let mut res = ureq::post(url.as_str())
        .send_json(TokenRequest { code, verifier })
        .map_err(|e| anyhow!("the hub didn't accept the sign-in: {e}"))?;
    let t: TokenResponse = res.body_mut().read_json()?;
    Ok(t)
}

fn wait_for_browser(listener: &TcpListener, cancel: &AtomicBool) -> Result<(String, String)> {
    listener.set_nonblocking(true)?;
    let until = Instant::now() + WAIT;
    while Instant::now() < until {
        if cancel.load(Ordering::Relaxed) {
            bail!("cancelled");
        }
        match listener.accept() {
            Ok((stream, _)) => {
                if let Some(got) = answer(stream) {
                    return Ok(got);
                }
            }
            Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                // Only while someone is signing in.
                std::thread::sleep(Duration::from_millis(250));
            }
            Err(e) => return Err(e.into()),
        }
    }
    bail!("nothing came back from the browser in 10 minutes; press Sign in again")
}

/// Reads one request; answers with a page the person can close.
fn answer(mut stream: TcpStream) -> Option<(String, String)> {
    stream.set_nonblocking(false).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(5))).ok()?;
    let mut line = String::new();
    BufReader::new(&stream).read_line(&mut line).ok()?;
    let got = parse_callback(line.trim_end());
    let (status, body) = match got {
        Some(_) => (
            "200 OK",
            "<!doctype html><meta charset=utf-8><title>Lockdown</title>\
             <body style=\"font:16px system-ui;margin:3em\"><h1>This computer is signed in.</h1>\
             <p>You can close this tab and go back to Lockdown.</p>",
        ),
        None => ("404 Not Found", "Not found"),
    };
    let _ = write!(
        stream,
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    got
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn challenge_is_sha256_of_verifier() {
        let (v, c) = pkce();
        assert_eq!(v.len(), 43);
        assert_eq!(c, URL_SAFE_NO_PAD.encode(Sha256::digest(v.as_bytes())));
    }

    #[test]
    fn link_url_carries_everything_the_hub_checks() {
        let u = link_url("http://hub.lan:8080", 51234, "st", "ch").unwrap();
        assert!(
            u.starts_with("http://hub.lan:8080/devices/link?name=&os="),
            "{u}"
        );
        assert!(u.ends_with("&port=51234&state=st&challenge=ch"), "{u}");
    }

    #[test]
    fn only_the_callback_path_counts() {
        assert_eq!(
            parse_callback("GET /lockdown-callback?code=abc&state=xyz HTTP/1.1"),
            Some(("abc".into(), "xyz".into()))
        );
        assert_eq!(parse_callback("GET /favicon.ico HTTP/1.1"), None);
        assert_eq!(
            parse_callback("GET /lockdown-callback?code=abc HTTP/1.1"),
            None
        );
    }
}
