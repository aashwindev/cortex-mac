use crate::{
    config::{self, Config},
    database::CaptureDatabase,
    model::{CaptureBatch, CaptureEvent, bytes_to_hex},
};
use anyhow::{Context, Result, bail};
use reqwest::blocking::Client;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::time::Duration;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CaptureResponse {
    source_id: String,
    duplicate: bool,
}

fn batch_id(events: &[CaptureEvent]) -> String {
    let mut hasher = Sha256::new();
    for event in events {
        hasher.update(&event.id);
    }
    bytes_to_hex(hasher.finalize())
}

pub fn sync_once(database: &mut CaptureDatabase, config: &Config) -> Result<usize> {
    let events = database.pending(50)?;
    if events.is_empty() {
        return Ok(0);
    }
    let api_key = config::load_api_key(&config.device_id)?;
    let payload = CaptureBatch {
        device_id: &config.device_id,
        batch_id: batch_id(&events),
        events: &events,
    };
    let client = Client::builder()
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()?;
    let response = client
        .post(format!("{}/api/capture/events", config.server_url))
        .bearer_auth(api_key)
        .json(&payload)
        .send()
        .context("Could not reach Cortex")?;
    let status = response.status();
    if !status.is_success() {
        let body = response.text().unwrap_or_default();
        bail!("Cortex sync failed ({status}): {body}");
    }
    let receipt: CaptureResponse = response
        .json()
        .context("Cortex returned an invalid sync receipt")?;
    if receipt.source_id.is_empty() {
        bail!("Cortex returned an empty source receipt");
    }
    if receipt.duplicate {
        eprintln!("Cortex confirmed this batch was already synced.");
    }
    let ids = events
        .iter()
        .map(|event| event.id.clone())
        .collect::<Vec<_>>();
    database.mark_synced(&ids)?;
    Ok(events.len())
}

#[cfg(test)]
mod tests {
    use super::batch_id;
    use crate::model::{CaptureEvent, EventKind};

    #[test]
    fn batch_id_is_stable() {
        let event = CaptureEvent {
            id: "event-one".to_string(),
            kind: EventKind::ForegroundApp,
            captured_at: "2026-07-16T00:00:00Z".to_string(),
            text: "Cursor".to_string(),
            app: Some("Cursor".to_string()),
            window_title: None,
            duration_seconds: None,
        };
        assert_eq!(batch_id(&[event.clone()]), batch_id(&[event]));
    }
}
