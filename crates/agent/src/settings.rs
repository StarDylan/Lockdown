//! The agent's own settings, set in its Settings window and saved as JSON
//! in its config directory. The device token lives in the OS keychain
//! (`token.rs`), never in the file.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// e.g. `http://lockdown.example.ts.net:8080` (LAN or Tailscale name).
    pub hub_url: String,
    /// Set once this computer is linked (D47).
    pub device_id: Option<String>,
    /// A card in the corner for P-low alarms. (`toast_level2` before D55.)
    #[serde(alias = "toast_level2")]
    pub toast_p3: bool,
    /// A card in the corner for P-medium alarms. (`toast_level3` before D55.)
    #[serde(alias = "toast_level3")]
    pub toast_p2: bool,
    /// The amber frame and bar after acking a P-high (P10).
    #[serde(alias = "frame_level4")]
    pub frame_p1: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            hub_url: String::new(),
            device_id: None,
            toast_p3: true,
            toast_p2: true,
            frame_p1: true,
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
        assert!(s.toast_p3 && s.frame_p1);
        assert_eq!(s.hub_url, "http://hub");
        // Settings saved before the levels changed keep their choices.
        let s: Settings =
            serde_json::from_str(r#"{"toast_level2":false,"frame_level4":false}"#).unwrap();
        assert!(!s.toast_p3 && s.toast_p2 && !s.frame_p1);
    }
}
