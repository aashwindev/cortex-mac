use crate::{
    config::{self, Config},
    model::{CaptureEvent, EventKind, bytes_to_hex},
};
use anyhow::{Context, Result, bail};
use chrono::Utc;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::BufWriter,
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex},
    thread,
    time::Duration,
};

type SharedWriter = Arc<Mutex<Option<hound::WavWriter<BufWriter<fs::File>>>>>;

fn write_f32(input: &[f32], writer: &SharedWriter) {
    if let Ok(mut guard) = writer.lock()
        && let Some(writer) = guard.as_mut()
    {
        for sample in input {
            let value = (sample.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
            let _ = writer.write_sample(value);
        }
    }
}

fn write_i16(input: &[i16], writer: &SharedWriter) {
    if let Ok(mut guard) = writer.lock()
        && let Some(writer) = guard.as_mut()
    {
        for sample in input {
            let _ = writer.write_sample(*sample);
        }
    }
}

fn write_u16(input: &[u16], writer: &SharedWriter) {
    if let Ok(mut guard) = writer.lock()
        && let Some(writer) = guard.as_mut()
    {
        for sample in input {
            let value = (*sample as i32 - 32_768) as i16;
            let _ = writer.write_sample(value);
        }
    }
}

fn record_microphone(path: &Path, duration_seconds: u64) -> Result<()> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .context("No microphone input device found")?;
    let supported = device
        .default_input_config()
        .context("Could not read the default microphone format")?;
    let sample_format = supported.sample_format();
    let stream_config: cpal::StreamConfig = supported.into();
    let spec = hound::WavSpec {
        channels: stream_config.channels,
        sample_rate: stream_config.sample_rate,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let writer = Arc::new(Mutex::new(Some(hound::WavWriter::create(path, spec)?)));
    let on_error = |error| eprintln!("Cortex microphone stream error: {error}");
    let stream = match sample_format {
        cpal::SampleFormat::F32 => {
            let writer = writer.clone();
            device.build_input_stream(
                stream_config.clone(),
                move |data: &[f32], _| write_f32(data, &writer),
                on_error,
                None,
            )?
        }
        cpal::SampleFormat::I16 => {
            let writer = writer.clone();
            device.build_input_stream(
                stream_config.clone(),
                move |data: &[i16], _| write_i16(data, &writer),
                on_error,
                None,
            )?
        }
        cpal::SampleFormat::U16 => {
            let writer = writer.clone();
            device.build_input_stream(
                stream_config,
                move |data: &[u16], _| write_u16(data, &writer),
                on_error,
                None,
            )?
        }
        format => bail!("Unsupported microphone sample format: {format}"),
    };

    stream
        .play()
        .context("macOS did not allow microphone capture")?;
    thread::sleep(Duration::from_secs(duration_seconds.clamp(5, 300)));
    drop(stream);
    if let Some(writer) = writer.lock().ok().and_then(|mut guard| guard.take()) {
        writer.finalize()?;
    }
    Ok(())
}

fn whisper_cli() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Ok(path) = std::env::var("WHISPER_CLI") {
        candidates.push(PathBuf::from(path));
    }
    candidates.extend([
        PathBuf::from("/opt/homebrew/bin/whisper-cli"),
        PathBuf::from("/usr/local/bin/whisper-cli"),
    ]);
    candidates.into_iter().find(|path| path.is_file())
}

pub fn whisper_available(config: &Config) -> bool {
    whisper_cli().is_some()
        && config
            .whisper_model_path
            .as_ref()
            .is_some_and(|path| path.is_file())
}

fn transcribe(config: &Config, wav_path: &Path) -> Result<String> {
    let executable = whisper_cli().context(
        "whisper-cli is required for private on-device transcription (`brew install whisper-cpp`)",
    )?;
    let model = config
        .whisper_model_path
        .as_ref()
        .filter(|path| path.is_file())
        .context("Set whisper_model_path in the Cortex capture config")?;
    let output_prefix = wav_path.with_extension("");
    let output = Command::new(executable)
        .args(["-m"])
        .arg(model)
        .args(["-f"])
        .arg(wav_path)
        .args(["-otxt", "-of"])
        .arg(&output_prefix)
        .args(["-nt", "-np"])
        .output()
        .context("Could not start local Whisper transcription")?;
    if !output.status.success() {
        bail!(
            "Local transcription failed: {}",
            String::from_utf8_lossy(&output.stderr).trim()
        );
    }
    let transcript_path = output_prefix.with_extension("txt");
    let transcript = fs::read_to_string(&transcript_path)
        .with_context(|| format!("Could not read {}", transcript_path.display()))?;
    let _ = fs::remove_file(transcript_path);
    Ok(transcript.trim().chars().take(12_000).collect())
}

pub fn listen_once(config: &Config) -> Result<Option<CaptureEvent>> {
    if !config.audio_transcription_enabled {
        return Ok(None);
    }
    if !whisper_available(config) {
        bail!("Audio capture is enabled but local Whisper is not configured");
    }
    let audio_dir = config::ensure_app_dir()?.join("audio");
    fs::create_dir_all(&audio_dir)?;
    let captured_at = Utc::now();
    let wav_path = audio_dir.join(format!("{}.wav", captured_at.timestamp_millis()));
    record_microphone(&wav_path, config.audio_segment_seconds)?;
    let transcript_result = transcribe(config, &wav_path);
    let _ = fs::remove_file(&wav_path);
    let transcript = transcript_result?;
    if transcript.split_whitespace().count() < 3 {
        return Ok(None);
    }
    let mut hasher = Sha256::new();
    hasher.update(captured_at.to_rfc3339());
    hasher.update(&transcript);
    Ok(Some(CaptureEvent {
        id: format!("audio:{}", bytes_to_hex(hasher.finalize())),
        kind: EventKind::AudioTranscript,
        captured_at: captured_at.to_rfc3339(),
        text: transcript,
        app: None,
        window_title: None,
        duration_seconds: Some(config.audio_segment_seconds as f64),
    }))
}
