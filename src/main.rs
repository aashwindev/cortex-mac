mod audio;
mod config;
mod database;
mod model;
mod screen;
mod service;
mod sync;

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use database::CaptureDatabase;
use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

#[derive(Parser)]
#[command(
    name = "cortex",
    version,
    about = "Private, local-first context capture for Cortex"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Store your Cortex API key in macOS Keychain.
    Login {
        #[arg(long)]
        api_key: Option<String>,
        #[arg(long)]
        server: Option<String>,
    },
    /// Remove the API key from macOS Keychain.
    Logout,
    /// Run continuous capture in the foreground.
    Run,
    /// Capture one foreground screen observation locally.
    Observe,
    /// Record and transcribe one local audio segment.
    Listen,
    /// Sync queued observations to Cortex now.
    Sync,
    /// Pause all capture and network sync.
    Pause,
    /// Resume capture and network sync.
    Resume,
    /// Show local capture and sync state.
    Status,
    /// Check permissions and local dependencies.
    Doctor,
    /// Configure capture behavior.
    Configure {
        #[arg(long)]
        server: Option<String>,
        #[arg(long)]
        screen_interval: Option<u64>,
        #[arg(long)]
        sync_interval: Option<u64>,
        #[arg(long)]
        audio: Option<bool>,
        #[arg(long)]
        audio_segment: Option<u64>,
        #[arg(long)]
        whisper_model: Option<PathBuf>,
        #[arg(long)]
        exclude_app: Vec<String>,
    },
    /// Start Cortex automatically when you sign in.
    Install,
    /// Remove the Cortex background service.
    Uninstall,
}

fn insert_event(database: &CaptureDatabase, event: model::CaptureEvent) -> Result<()> {
    let kind = event.kind.as_str();
    if database.insert(&event)? {
        println!("Captured {kind} context at {}", event.captured_at);
    }
    Ok(())
}

fn run_loop(config: config::Config) -> Result<()> {
    config::load_api_key(&config.device_id)?;
    let mut database = CaptureDatabase::open()?;
    let running = Arc::new(AtomicBool::new(true));
    let running_signal = running.clone();
    ctrlc::set_handler(move || running_signal.store(false, Ordering::SeqCst))?;

    let (audio_sender, audio_receiver) = mpsc::channel();
    let mut audio_running = false;
    let mut next_screen = Instant::now();
    let mut next_audio = Instant::now();
    let mut next_sync = Instant::now();
    println!(
        "Cortex capture is running locally. Device: {}. Press Ctrl-C to stop.",
        config.device_id
    );

    while running.load(Ordering::SeqCst) {
        if config::is_paused() {
            thread::sleep(Duration::from_secs(1));
            continue;
        }
        let now = Instant::now();
        if now >= next_screen {
            match screen::observe(&config) {
                Ok(Some(event)) => insert_event(&database, event)?,
                Ok(None) => {}
                Err(error) => eprintln!("Screen capture skipped: {error:#}"),
            }
            next_screen = now + Duration::from_secs(config.screen_interval_seconds.clamp(5, 3600));
        }
        if config.audio_transcription_enabled && !audio_running && now >= next_audio {
            let sender = audio_sender.clone();
            let audio_config = config.clone();
            audio_running = true;
            thread::spawn(move || {
                let _ = sender.send(audio::listen_once(&audio_config));
            });
        }
        if let Ok(result) = audio_receiver.try_recv() {
            audio_running = false;
            next_audio = Instant::now() + Duration::from_secs(2);
            match result {
                Ok(Some(event)) => insert_event(&database, event)?,
                Ok(None) => {}
                Err(error) => eprintln!("Audio capture skipped: {error:#}"),
            }
        }
        if now >= next_sync {
            match sync::sync_once(&mut database, &config) {
                Ok(count) if count > 0 => println!("Synced {count} private observations to Cortex"),
                Ok(_) => {}
                Err(error) => eprintln!("Sync deferred: {error:#}"),
            }
            next_sync = now + Duration::from_secs(config.sync_interval_seconds.clamp(15, 3600));
        }
        thread::sleep(Duration::from_millis(500));
    }
    println!("Cortex capture stopped.");
    Ok(())
}

fn configure(
    mut current: config::Config,
    server: Option<String>,
    screen_interval: Option<u64>,
    sync_interval: Option<u64>,
    audio_enabled: Option<bool>,
    audio_segment: Option<u64>,
    whisper_model: Option<PathBuf>,
    excluded_apps: Vec<String>,
) -> Result<()> {
    if let Some(server) = server {
        current.server_url = config::normalize_server_url(&server)?;
    }
    if let Some(interval) = screen_interval {
        current.screen_interval_seconds = interval.clamp(5, 3600);
    }
    if let Some(interval) = sync_interval {
        current.sync_interval_seconds = interval.clamp(15, 3600);
    }
    if let Some(enabled) = audio_enabled {
        current.audio_transcription_enabled = enabled;
    }
    if let Some(duration) = audio_segment {
        current.audio_segment_seconds = duration.clamp(5, 300);
    }
    if let Some(path) = whisper_model {
        if !config::path_is_file(&path) {
            bail!("Whisper model does not exist: {}", path.display());
        }
        current.whisper_model_path = Some(path);
    }
    for app in excluded_apps {
        let app = app.trim();
        if !app.is_empty() && !current.excluded_apps.iter().any(|value| value == app) {
            current.excluded_apps.push(app.to_string());
        }
    }
    config::save(&current)?;
    println!("Saved {}", config::config_path()?.display());
    Ok(())
}

fn status(config: &config::Config) -> Result<()> {
    let database = CaptureDatabase::open()?;
    let (total, pending) = database.counts()?;
    println!("Cortex Mac capture");
    println!("  device:       {}", config.device_id);
    println!("  server:       {}", config.server_url);
    println!(
        "  state:        {}",
        if config::is_paused() {
            "paused"
        } else {
            "active"
        }
    );
    println!(
        "  launch agent: {}",
        if service::installed() {
            "installed"
        } else {
            "not installed"
        }
    );
    println!("  observations: {total} local, {pending} awaiting sync");
    println!(
        "  screen OCR:   {}",
        if config.screen_ocr_enabled {
            "enabled"
        } else {
            "disabled"
        }
    );
    println!(
        "  local audio:  {}",
        if config.audio_transcription_enabled {
            "enabled"
        } else {
            "disabled"
        }
    );
    println!("  data:         {}", config::database_path()?.display());
    Ok(())
}

fn doctor(config: &config::Config) {
    println!("Cortex Mac diagnostics");
    println!(
        "  native observer: {}",
        screen::helper_path()
            .map(|path| path.display().to_string())
            .unwrap_or_else(|| "missing".to_string())
    );
    println!(
        "  API key:         {}",
        if config::load_api_key(&config.device_id).is_ok() {
            "stored in Keychain"
        } else {
            "missing"
        }
    );
    println!(
        "  local Whisper:   {}",
        if audio::whisper_available(config) {
            "ready"
        } else {
            "not configured (audio remains off)"
        }
    );
    match screen::observe(config) {
        Ok(Some(event)) => println!(
            "  screen access:   ready ({}; {} characters observed in memory only)",
            event.app.as_deref().unwrap_or("unknown app"),
            event.text.len()
        ),
        Ok(None) => println!("  screen access:   ready (current app is excluded)"),
        Err(error) => println!("  screen access:   unavailable ({error})"),
    }
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let mut current = config::load_or_create()?;
    match cli.command {
        Command::Login { api_key, server } => {
            if let Some(server) = server {
                current.server_url = config::normalize_server_url(&server)?;
                config::save(&current)?;
            }
            let key = match api_key {
                Some(value) => value,
                None => rpassword::prompt_password("Cortex API key: ")
                    .context("Could not read API key")?,
            };
            config::store_api_key(&current.device_id, key.trim())?;
            println!("API key saved in macOS Keychain. Run `cortex doctor` next.");
        }
        Command::Logout => {
            config::remove_api_key(&current.device_id)?;
            println!("Removed the Cortex API key from macOS Keychain.");
        }
        Command::Run => run_loop(current)?,
        Command::Observe => match screen::observe(&current)? {
            Some(event) => {
                insert_event(&CaptureDatabase::open()?, event)?;
                println!("Saved locally. Run `cortex sync` to upload.");
            }
            None => println!("Current app is excluded; nothing was saved."),
        },
        Command::Listen => match audio::listen_once(&current)? {
            Some(event) => {
                insert_event(&CaptureDatabase::open()?, event)?;
                println!("Transcript saved locally; raw audio was deleted.");
            }
            None => println!("No substantive speech captured."),
        },
        Command::Sync => {
            let mut database = CaptureDatabase::open()?;
            let count = sync::sync_once(&mut database, &current)?;
            println!("Synced {count} observations.");
        }
        Command::Pause => {
            config::set_paused(true)?;
            println!("Cortex capture and network sync are paused.");
        }
        Command::Resume => {
            config::set_paused(false)?;
            println!("Cortex capture and network sync resumed.");
        }
        Command::Status => status(&current)?,
        Command::Doctor => doctor(&current),
        Command::Configure {
            server,
            screen_interval,
            sync_interval,
            audio,
            audio_segment,
            whisper_model,
            exclude_app,
        } => configure(
            current,
            server,
            screen_interval,
            sync_interval,
            audio,
            audio_segment,
            whisper_model,
            exclude_app,
        )?,
        Command::Install => {
            config::load_api_key(&current.device_id)?;
            service::install()?;
            println!("Cortex will now capture privately after each macOS sign-in.");
        }
        Command::Uninstall => {
            service::uninstall()?;
            println!("Removed the Cortex background service. Local data was preserved.");
        }
    }
    Ok(())
}
