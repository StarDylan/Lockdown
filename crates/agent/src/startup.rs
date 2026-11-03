//! "Start Lockdown when I sign in", set from the Settings window. The OS
//! holds the answer, not `settings.json`, so turning it off in Task
//! Manager's Startup apps or deleting the LaunchAgent shows up here too.
//!
//! - Windows: a `Lockdown` value under
//!   `HKCU\Software\Microsoft\Windows\CurrentVersion\Run`.
//! - macOS: `~/Library/LaunchAgents/com.lockdown.agent.plist` with
//!   `RunAtLoad`, which works for a plain binary (no app bundle needed).
//!
//! Both start the binary that was running when the box was ticked, so tick
//! it again after moving the binary.

use anyhow::Result;

pub fn enabled() -> bool {
    imp::enabled()
}

pub fn set(on: bool) -> Result<()> {
    let exe = std::env::current_exe()?;
    imp::set(on, &exe.to_string_lossy())
}

#[cfg(windows)]
mod imp {
    use anyhow::{bail, Result};
    use windows_sys::Win32::System::Registry::{
        RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
    };

    const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
    const NAME: &str = "Lockdown";

    fn wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    pub fn enabled() -> bool {
        let (key, name) = (wide(KEY), wide(NAME));
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
            )
        };
        r == 0
    }

    pub fn set(on: bool, exe: &str) -> Result<()> {
        let (key, name) = (wide(KEY), wide(NAME));
        let r = if on {
            let value = wide(&format!("\"{exe}\""));
            unsafe {
                RegSetKeyValueW(
                    HKEY_CURRENT_USER,
                    key.as_ptr(),
                    name.as_ptr(),
                    REG_SZ,
                    value.as_ptr().cast(),
                    (value.len() * 2) as u32,
                )
            }
        } else if enabled() {
            unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) }
        } else {
            0
        };
        if r != 0 {
            bail!("Windows said no (error {r})");
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod imp {
    use anyhow::{Context, Result};
    use std::path::PathBuf;

    fn plist() -> PathBuf {
        PathBuf::from(std::env::var_os("HOME").unwrap_or_default())
            .join("Library/LaunchAgents/com.lockdown.agent.plist")
    }

    pub fn enabled() -> bool {
        plist().exists()
    }

    pub fn set(on: bool, exe: &str) -> Result<()> {
        let p = plist();
        if !on {
            if p.exists() {
                std::fs::remove_file(&p).context("remove the LaunchAgent")?;
            }
            return Ok(());
        }
        std::fs::create_dir_all(p.parent().unwrap_or(&p))?;
        std::fs::write(&p, super::launch_agent(exe)).context("write the LaunchAgent")
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
mod imp {
    pub fn enabled() -> bool {
        false
    }

    pub fn set(_on: bool, _exe: &str) -> anyhow::Result<()> {
        anyhow::bail!("starting at sign-in is only set up on macOS and Windows")
    }
}

/// The LaunchAgent that starts `exe` at sign-in. Only at sign-in: it doesn't
/// restart the agent after Quit Lockdown.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn launch_agent(exe: &str) -> String {
    let exe = exe
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>Label</key>
    <string>com.lockdown.agent</string>
    <key>ProgramArguments</key>
    <array>
        <string>{exe}</string>
    </array>
    <key>RunAtLoad</key>
    <true/>
    <key>ProcessType</key>
    <string>Interactive</string>
</dict>
</plist>
"#
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn launch_agent_runs_the_binary_at_load() {
        let p = super::launch_agent("/Users/dylan/bin/lockdown-agent & co");
        assert!(p.contains("<string>/Users/dylan/bin/lockdown-agent &amp; co</string>"));
        assert!(p.contains("<key>RunAtLoad</key>\n    <true/>"));
    }
}
