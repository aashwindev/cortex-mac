use crate::config;
use anyhow::{Context, Result, bail};
use std::{env, fs, path::PathBuf, process::Command};

const LABEL: &str = "com.makecortex.capture";

fn plist_path() -> Result<PathBuf> {
    let home = dirs::home_dir().context("Could not locate your home directory")?;
    Ok(home
        .join("Library")
        .join("LaunchAgents")
        .join(format!("{LABEL}.plist")))
}

fn xml_escape(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn install() -> Result<()> {
    let executable = env::current_exe().context("Could not resolve the cortex executable")?;
    let app_dir = config::ensure_app_dir()?;
    let path = plist_path()?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)?;
    }
    let stdout = app_dir.join("capture.log");
    let stderr = app_dir.join("capture-error.log");
    let plist = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{}</string>
    <string>run</string>
  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>KeepAlive</key>
  <true/>
  <key>ThrottleInterval</key>
  <integer>10</integer>
  <key>StandardOutPath</key>
  <string>{}</string>
  <key>StandardErrorPath</key>
  <string>{}</string>
</dict>
</plist>
"#,
        xml_escape(&executable.display().to_string()),
        xml_escape(&stdout.display().to_string()),
        xml_escape(&stderr.display().to_string()),
    );
    fs::write(&path, plist).with_context(|| format!("Could not write {}", path.display()))?;
    let _ = Command::new("/bin/launchctl")
        .args(["unload"])
        .arg(&path)
        .status();
    let status = Command::new("/bin/launchctl")
        .args(["load", "-w"])
        .arg(&path)
        .status()
        .context("Could not register the Cortex LaunchAgent")?;
    if !status.success() {
        bail!("launchctl could not start Cortex capture");
    }
    Ok(())
}

pub fn uninstall() -> Result<()> {
    let path = plist_path()?;
    if path.exists() {
        let _ = Command::new("/bin/launchctl")
            .args(["unload", "-w"])
            .arg(&path)
            .status();
        fs::remove_file(path)?;
    }
    Ok(())
}

pub fn installed() -> bool {
    plist_path().is_ok_and(|path| path.exists())
}
