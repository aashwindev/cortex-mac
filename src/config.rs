use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};
use std::{
    fs,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
};
use uuid::Uuid;

const KEYCHAIN_SERVICE: &str = "com.makecortex.capture";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub server_url: String,
    pub device_id: String,
    pub screen_interval_seconds: u64,
    pub sync_interval_seconds: u64,
    pub audio_segment_seconds: u64,
    pub screen_ocr_enabled: bool,
    pub audio_transcription_enabled: bool,
    pub whisper_model_path: Option<PathBuf>,
    pub excluded_apps: Vec<String>,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            server_url: "https://makecortex.com".to_string(),
            device_id: format!("mac-{}", Uuid::new_v4()),
            screen_interval_seconds: 15,
            sync_interval_seconds: 60,
            audio_segment_seconds: 45,
            screen_ocr_enabled: true,
            audio_transcription_enabled: false,
            whisper_model_path: None,
            excluded_apps: vec![
                "1Password".to_string(),
                "Keychain Access".to_string(),
                "Passwords".to_string(),
            ],
        }
    }
}

pub fn app_dir() -> Result<PathBuf> {
    let root = dirs::data_local_dir().context("Could not locate macOS Application Support")?;
    Ok(root.join("Cortex Capture"))
}

pub fn config_path() -> Result<PathBuf> {
    Ok(app_dir()?.join("config.json"))
}

pub fn database_path() -> Result<PathBuf> {
    Ok(app_dir()?.join("capture.sqlite3"))
}

pub fn pause_path() -> Result<PathBuf> {
    Ok(app_dir()?.join("paused"))
}

pub fn ensure_app_dir() -> Result<PathBuf> {
    let dir = app_dir()?;
    fs::create_dir_all(&dir).with_context(|| format!("Could not create {}", dir.display()))?;
    fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    Ok(dir)
}

pub fn load_or_create() -> Result<Config> {
    ensure_app_dir()?;
    let path = config_path()?;
    if !path.exists() {
        let config = Config::default();
        save(&config)?;
        return Ok(config);
    }
    let raw =
        fs::read_to_string(&path).with_context(|| format!("Could not read {}", path.display()))?;
    serde_json::from_str(&raw).context("Cortex capture config is invalid JSON")
}

pub fn save(config: &Config) -> Result<()> {
    ensure_app_dir()?;
    let path = config_path()?;
    fs::write(&path, serde_json::to_vec_pretty(config)?)?;
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok(())
}

pub fn store_api_key(device_id: &str, api_key: &str) -> Result<()> {
    if !api_key.starts_with("cx_") || api_key.len() < 20 {
        bail!("That does not look like a Cortex API key");
    }
    let status = Command::new("/usr/bin/security")
        .args([
            "add-generic-password",
            "-U",
            "-a",
            device_id,
            "-s",
            KEYCHAIN_SERVICE,
            "-w",
            api_key,
        ])
        .status()
        .context("Could not open macOS Keychain")?;
    if !status.success() {
        bail!("macOS Keychain rejected the Cortex API key");
    }
    Ok(())
}

pub fn load_api_key(device_id: &str) -> Result<String> {
    let output = Command::new("/usr/bin/security")
        .args([
            "find-generic-password",
            "-a",
            device_id,
            "-s",
            KEYCHAIN_SERVICE,
            "-w",
        ])
        .output()
        .context("Could not read macOS Keychain")?;
    if !output.status.success() {
        bail!("No Cortex API key found. Run `cortex login` first.");
    }
    let key = String::from_utf8(output.stdout)?.trim().to_string();
    if key.is_empty() {
        bail!("The Cortex API key stored in Keychain is empty");
    }
    Ok(key)
}

pub fn remove_api_key(device_id: &str) -> Result<()> {
    let _ = Command::new("/usr/bin/security")
        .args([
            "delete-generic-password",
            "-a",
            device_id,
            "-s",
            KEYCHAIN_SERVICE,
        ])
        .status();
    Ok(())
}

pub fn set_paused(paused: bool) -> Result<()> {
    ensure_app_dir()?;
    let path = pause_path()?;
    if paused {
        fs::write(path, b"paused\n")?;
    } else if path.exists() {
        fs::remove_file(path)?;
    }
    Ok(())
}

pub fn is_paused() -> bool {
    pause_path().is_ok_and(|path| path.exists())
}

pub fn normalize_server_url(value: &str) -> Result<String> {
    let normalized = value.trim().trim_end_matches('/').to_string();
    if !normalized.starts_with("https://") && !normalized.starts_with("http://localhost") {
        bail!("Server URL must use HTTPS (localhost is allowed for development)");
    }
    Ok(normalized)
}

pub fn path_is_file(path: &Path) -> bool {
    path.metadata().is_ok_and(|metadata| metadata.is_file())
}
