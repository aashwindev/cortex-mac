use serde::{Deserialize, Serialize};

pub fn bytes_to_hex(bytes: impl AsRef<[u8]>) -> String {
    bytes
        .as_ref()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    ForegroundApp,
    ScreenOcr,
    AudioTranscript,
}

impl EventKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::ForegroundApp => "foreground_app",
            Self::ScreenOcr => "screen_ocr",
            Self::AudioTranscript => "audio_transcript",
        }
    }

    pub fn from_database(value: &str) -> Option<Self> {
        match value {
            "foreground_app" => Some(Self::ForegroundApp),
            "screen_ocr" => Some(Self::ScreenOcr),
            "audio_transcript" => Some(Self::AudioTranscript),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureEvent {
    pub id: String,
    pub kind: EventKind,
    pub captured_at: String,
    pub text: String,
    pub app: Option<String>,
    pub window_title: Option<String>,
    pub duration_seconds: Option<f64>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ScreenObservation {
    pub captured_at: String,
    pub app: Option<String>,
    pub bundle_id: Option<String>,
    pub window_title: Option<String>,
    pub text: Option<String>,
    pub screen_permission: bool,
    pub error: Option<String>,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CaptureBatch<'a> {
    pub device_id: &'a str,
    pub batch_id: String,
    pub events: &'a [CaptureEvent],
}
