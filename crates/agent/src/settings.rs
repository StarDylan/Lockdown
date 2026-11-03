//! The agent's own settings, set in its Settings window and saved as JSON
//! in its config directory. The device token lives in the OS keychain
//! (macOS Keychain, Windows Credential Manager), never in the file.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

const KEYCHAIN_SERVICE: &str = "Lockdown";
const KEYCHAIN_USER: &str = "device-token";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// e.g. `http://lockdown.example.ts.net:8080` (LAN or Tailscale name).
    pub hub_url: String,
    /// Set once this computer is linked (D47).
    pub device_id: Option<String>,
    pub toast_level2: bool,
    pub toast_level3: bool,
    /// The amber frame and bar after acking Level 4 (P10).
    pub frame_level4: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hub_url: String::new(),
            device_id: None,
            toast_level2: true,
            toast_level3: true,
            frame_level4: true,
        }
    }
}

/// `~/Library/Application Support/Lockdown`, `%APPDATA%\Lockdown`, or
/// `~/.config/lockdown` elsewhere (development only).
pub fn config_dir() -> PathBuf {
    let home = || PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    if cfg!(target_os = "macos") {
        home().join("Library/Application Support/Lockdown")
    } else if cfg!(windows) {
        PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Lockdown")
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| home().join(".config"))
            .join("lockdown")
    }
}

/// Writes a file only this user can read (the Stream Deck key is in one).
pub fn write_private(path: &std::path::Path, contents: &[u8]) -> Result<()> {
    use std::io::Write;
    std::fs::create_dir_all(config_dir())?;
    let mut o = std::fs::OpenOptions::new();
    o.write(true).create(true).truncate(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut o, 0o600);
    let mut f = o
        .open(path)
        .with_context(|| format!("open {}", path.display()))?;
    f.write_all(contents)?;
    Ok(())
}

impl Settings {
    fn path() -> PathBuf {
        config_dir().join("settings.json")
    }

    pub fn load() -> Settings {
        std::fs::read(Self::path())
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> Result<()> {
        write_private(&Self::path(), &serde_json::to_vec_pretty(self)?)
    }
}

/// Normalises what someone typed as the hub address: adds `http://` when
/// there's no scheme and drops a trailing slash.
pub fn normalize_hub(s: &str) -> String {
    let s = s.trim().trim_end_matches('/');
    if s.is_empty() || s.contains("://") {
        s.to_string()
    } else {
        format!("http://{s}")
    }
}

#[cfg(any(windows, target_os = "macos"))]
fn entry() -> Result<keyring::Entry> {
    keyring::Entry::new(KEYCHAIN_SERVICE, KEYCHAIN_USER).context("keychain")
}

#[cfg(any(windows, target_os = "macos"))]
pub fn load_token() -> Option<String> {
    entry().ok()?.get_password().ok()
}

#[cfg(any(windows, target_os = "macos"))]
pub fn save_token(token: &str) -> Result<()> {
    entry()?.set_password(token).context("save the token")
}

#[cfg(any(windows, target_os = "macos"))]
pub fn forget_token() {
    if let Ok(e) = entry() {
        let _ = e.delete_credential();
    }
}

// Development builds elsewhere keep the token in a private file.
#[cfg(not(any(windows, target_os = "macos")))]
pub fn load_token() -> Option<String> {
    let _ = (KEYCHAIN_SERVICE, KEYCHAIN_USER);
    let t = std::fs::read_to_string(config_dir().join("token")).ok()?;
    Some(t.trim().to_string()).filter(|t| !t.is_empty())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn save_token(token: &str) -> Result<()> {
    write_private(&config_dir().join("token"), token.as_bytes())
}

#[cfg(not(any(windows, target_os = "macos")))]
pub fn forget_token() {
    let _ = std::fs::remove_file(config_dir().join("token"));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hub_addresses_get_a_scheme() {
        assert_eq!(
            normalize_hub("lockdown.ts.net:8080/"),
            "http://lockdown.ts.net:8080"
        );
        assert_eq!(normalize_hub(" https://hub.lan "), "https://hub.lan");
        assert_eq!(normalize_hub(""), "");
    }

    #[test]
    fn old_settings_files_keep_new_defaults() {
        let s: Settings = serde_json::from_str(r#"{"hub_url":"http://hub"}"#).unwrap();
        assert!(s.toast_level2 && s.frame_level4);
        assert_eq!(s.hub_url, "http://hub");
    }
}
