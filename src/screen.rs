use crate::{
    config::Config,
    model::{CaptureEvent, EventKind, ScreenObservation, bytes_to_hex},
};
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Timelike, Utc};
use sha2::{Digest, Sha256};
use std::{env, path::PathBuf, process::Command};

fn helper_candidates() -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(path) = env::var("CORTEX_OBSERVE_PATH") {
        candidates.push(PathBuf::from(path));
    }
    if let Ok(executable) = env::current_exe()
        && let Some(bin_dir) = executable.parent()
    {
        candidates.push(bin_dir.join("cortex-observe"));
        if let Some(prefix) = bin_dir.parent() {
            candidates.push(prefix.join("libexec").join("cortex-observe"));
        }
    }
    candidates.push(PathBuf::from("/usr/local/libexec/cortex-observe"));
    candidates.push(PathBuf::from("/opt/homebrew/libexec/cortex-observe"));
    candidates
}

pub fn helper_path() -> Option<PathBuf> {
    helper_candidates().into_iter().find(|path| path.is_file())
}

fn observe_with_helper(ocr_enabled: bool) -> Result<ScreenObservation> {
    let helper = helper_path()
        .context("cortex-observe is not installed. Re-run the Cortex Mac installer.")?;
    let output = Command::new(helper)
        .arg(if ocr_enabled {
            "--ocr"
        } else {
            "--metadata-only"
        })
        .output()
        .context("Could not run the native screen observer")?;
    if !output.status.success() {
        bail!(
            "Native observer failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    serde_json::from_slice(&output.stdout).context("Native observer returned invalid data")
}

fn observe_metadata_fallback() -> Result<ScreenObservation> {
    let script = r#"tell application "System Events"
set frontProcess to first process whose frontmost is true
set appName to name of frontProcess
try
set windowName to name of front window of frontProcess
on error
set windowName to ""
end try
return appName & tab & windowName
end tell"#;
    let output = Command::new("/usr/bin/osascript")
        .args(["-e", script])
        .output()
        .context("Could not query the foreground application")?;
    if !output.status.success() {
        bail!(
            "Foreground app query failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let raw = String::from_utf8(output.stdout)?;
    let mut parts = raw.trim().splitn(2, '\t');
    Ok(ScreenObservation {
        captured_at: Utc::now().to_rfc3339(),
        app: parts
            .next()
            .map(str::to_string)
            .filter(|value| !value.is_empty()),
        bundle_id: None,
        window_title: parts
            .next()
            .map(str::to_string)
            .filter(|value| !value.is_empty()),
        text: None,
        screen_permission: false,
        error: Some("OCR unavailable; using foreground metadata only".to_string()),
    })
}

fn is_excluded(config: &Config, observation: &ScreenObservation) -> bool {
    let app = observation
        .app
        .as_deref()
        .unwrap_or_default()
        .to_lowercase();
    let bundle = observation
        .bundle_id
        .as_deref()
        .unwrap_or_default()
        .to_lowercase();
    config.excluded_apps.iter().any(|excluded| {
        let needle = excluded.to_lowercase();
        app.contains(&needle) || bundle.contains(&needle)
    })
}

fn event_id(observation: &ScreenObservation, text: &str) -> String {
    let minute = DateTime::parse_from_rfc3339(&observation.captured_at)
        .map(|date| {
            date.with_second(0)
                .and_then(|date| date.with_nanosecond(0))
                .unwrap_or(date)
                .to_rfc3339()
        })
        .unwrap_or_else(|_| Utc::now().format("%Y-%m-%dT%H:%M").to_string());
    let mut hasher = Sha256::new();
    hasher.update(observation.app.as_deref().unwrap_or_default());
    hasher.update(observation.window_title.as_deref().unwrap_or_default());
    hasher.update(text);
    hasher.update(minute);
    format!("screen:{}", bytes_to_hex(hasher.finalize()))
}

pub fn observe(config: &Config) -> Result<Option<CaptureEvent>> {
    let mut observation = match observe_with_helper(config.screen_ocr_enabled) {
        Ok(value) => value,
        Err(_) => observe_metadata_fallback()?,
    };
    if config.screen_ocr_enabled && !observation.screen_permission {
        observation.text = None;
        if let Some(error) = observation.error.as_deref() {
            eprintln!("Screen OCR unavailable: {error}");
        }
    }
    if is_excluded(config, &observation) {
        return Ok(None);
    }

    let had_visible_text = observation
        .text
        .as_ref()
        .is_some_and(|text| !text.trim().is_empty());
    let visible_text = observation.text.take().unwrap_or_default();
    let fallback_text = observation.window_title.clone().unwrap_or_else(|| {
        format!(
            "{} was the foreground application",
            observation.app.as_deref().unwrap_or("An application")
        )
    });
    let text = if visible_text.trim().is_empty() {
        fallback_text
    } else {
        visible_text.trim().chars().take(12_000).collect()
    };
    if text.trim().is_empty() {
        return Ok(None);
    }

    Ok(Some(CaptureEvent {
        id: event_id(&observation, &text),
        kind: if had_visible_text {
            EventKind::ScreenOcr
        } else {
            EventKind::ForegroundApp
        },
        captured_at: observation.captured_at,
        text,
        app: observation.app,
        window_title: observation.window_title,
        duration_seconds: None,
    }))
}
