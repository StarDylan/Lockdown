//! The device token (D47), kept in the OS keychain: the login Keychain on
//! macOS (service "Lockdown", account "device-token") and a generic
//! credential named "Lockdown" in Windows Credential Manager, stored for
//! this computer only (`Local`), so it never roams to another one.
//! Development builds elsewhere keep it in a private file.

use anyhow::Result;

#[cfg(any(windows, target_os = "macos"))]
mod native {
    use anyhow::{Context, Result};
    use keyring_core::api::CredentialStoreApi;
    use keyring_core::{Entry, Error};
    use std::collections::HashMap;

    const SERVICE: &str = "Lockdown";
    const USER: &str = "device-token";

    fn entry() -> Result<Entry> {
        #[cfg(target_os = "macos")]
        let (store, mods) = (
            apple_native_keyring_store::keychain::Store::new()?,
            HashMap::new(),
        );
        #[cfg(windows)]
        let (store, mods) = (
            windows_native_keyring_store::Store::new()?,
            HashMap::from([("target", SERVICE), ("persistence", "Local")]),
        );
        store
            .build(SERVICE, USER, Some(&mods))
            .context("open the keychain entry")
    }

    pub fn load() -> Option<String> {
        match entry().and_then(|e| Ok(e.get_password()?)) {
            Ok(t) => Some(t),
            Err(e) if matches!(e.downcast_ref(), Some(Error::NoEntry)) => legacy(),
            Err(e) => {
                // Locked, or the person said no to macOS's "allow" prompt.
                tracing::warn!("couldn't read the token from the keychain: {e:#}");
                None
            }
        }
    }

    /// The first Windows builds saved it as "device-token.Lockdown"; move
    /// it to "Lockdown" so nobody has to sign in again.
    #[cfg(windows)]
    fn legacy() -> Option<String> {
        let old = windows_native_keyring_store::Store::new()
            .ok()?
            .build(SERVICE, USER, None)
            .ok()?;
        let t = old.get_password().ok()?;
        match save(&t) {
            Ok(()) => {
                let _ = old.delete_credential();
                tracing::info!("moved the token to the \"Lockdown\" credential");
            }
            Err(e) => tracing::warn!("couldn't move the old token: {e:#}"),
        }
        Some(t)
    }

    #[cfg(not(windows))]
    fn legacy() -> Option<String> {
        None
    }

    pub fn save(token: &str) -> Result<()> {
        entry()?
            .set_password(token)
            .context("save the token in the keychain")
    }

    pub fn forget() {
        match entry().and_then(|e| Ok(e.delete_credential()?)) {
            Ok(()) => {}
            Err(e) if matches!(e.downcast_ref(), Some(Error::NoEntry)) => {}
            Err(e) => tracing::warn!("couldn't remove the token from the keychain: {e:#}"),
        }
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod native {
    use crate::settings::{config_dir, write_private};
    use anyhow::Result;

    pub fn load() -> Option<String> {
        let t = std::fs::read_to_string(config_dir().join("token")).ok()?;
        Some(t.trim().to_string()).filter(|t| !t.is_empty())
    }

    pub fn save(token: &str) -> Result<()> {
        write_private(&config_dir().join("token"), token.as_bytes())
    }

    pub fn forget() {
        let _ = std::fs::remove_file(config_dir().join("token"));
    }
}

/// The saved token, if any. Reading the keychain can block on a macOS
/// prompt, so the app reads it once at start and remembers whether
/// there is one.
pub fn load() -> Option<String> {
    let t = native::load();
    tracing::info!(
        "device token: {}",
        if t.is_some() { "found" } else { "none saved" }
    );
    t
}

pub fn save(token: &str) -> Result<()> {
    native::save(token)
}

pub fn forget() {
    native::forget()
}
