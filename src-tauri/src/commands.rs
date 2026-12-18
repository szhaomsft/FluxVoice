use crate::audio::{format::AudioFormat, recorder::{samples_to_wav, FOUNDRY_RATE}, AudioRecorder};
use crate::azure::{foundry, openai, speech};
use crate::config::{store, AppConfig, SttModel};
use crate::input::TextInjector;
use crate::hotkey::{parse_hotkey, HotkeyManager};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use tokio::sync::Mutex;
use tauri::{Manager, State};
use serde::{Deserialize, Serialize};
use std::time::Instant;

#[derive(Deserialize)]
pub struct LatencyStage {
    pub stage: String,
    pub duration_ms: f64,
}

#[tauri::command]
pub fn report_latency(stages: Vec<LatencyStage>, success: bool) {
    println!("[latency] frontend_summary success={}", success);
    for stage in stages {
        println!("[latency] {}={:.1}", stage.stage, stage.duration_ms);
    }
}

// Global lock to prevent concurrent transcription operations
static IS_TRANSCRIBING: AtomicBool = AtomicBool::new(false);

#[tauri::command]
pub fn get_build_commit() -> &'static str {
    env!("FLUXVOICE_BUILD_COMMIT")
}

pub struct AppState {
    pub recorder: Arc<Mutex<AudioRecorder>>,
    pub injector: Arc<Mutex<TextInjector>>,
    pub screen_context: Mutex<Option<Result<crate::screen_context::Capture, String>>>,
    pub recording: Mutex<Option<(AppConfig, Option<foundry::Turn>)>>,
    pub hotkey_release: std::sync::Mutex<Option<Instant>>,
}

#[derive(Debug, Serialize)]
pub struct TranscriptionResult {
    pub original: String,
    pub polished: Option<String>,
    pub final_text: String,
    pub post_processing_mode: String,
    pub warning: Option<String>,
}

#[derive(Serialize)]
pub struct CompletedRecording {
    #[serde(flatten)]
    result: TranscriptionResult,
    audio_data: Vec<u8>,
    command_ms: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptionHistoryItem {
    pub original: String,
    pub polished: Option<String>,
    pub final_text: String,
    pub timestamp: u64,
    pub audio_data: Option<Vec<u8>>,
}

const HISTORY_STORE_FILE: &str = "history.json";
const STATS_STORE_FILE: &str = "stats.json";
const WINDOW_STORE_FILE: &str = "window.json";

fn compact_mode_from_value(value: Option<serde_json::Value>) -> Result<bool, String> {
    match value {
        None => Ok(false),
        Some(value) => value.as_bool()
            .ok_or_else(|| "Invalid compact window mode in window settings".to_string()),
    }
}

fn floating_window_dimensions(compact: bool) -> (u32, u32) {
    if compact { (32, 32) } else { (300, 100) }
}

pub(crate) fn resize_floating_window(window: &tauri::WebviewWindow, compact: bool) -> Result<(), String> {
    let (width, height) = floating_window_dimensions(compact);
    let size = tauri::LogicalSize::new(width as f64, height as f64);
    window.set_size(size).map_err(|error| format!("Could not resize floating window: {error}"))?;
    if let Some(monitor) = window.current_monitor().map_err(|error| error.to_string())? {
        let position = window.outer_position().map_err(|error| error.to_string())?;
        let physical_size = window.outer_size().map_err(|error| error.to_string())?;
        let origin = monitor.position();
        let bounds = monitor.size();
        let right = origin.x + bounds.width.saturating_sub(physical_size.width) as i32;
        let bottom = origin.y + bounds.height.saturating_sub(physical_size.height) as i32;
        let visible_position = tauri::PhysicalPosition::new(
            position.x.clamp(origin.x, right),
            position.y.clamp(origin.y, bottom),
        );
        if position != visible_position {
            window.set_position(visible_position).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}

#[tauri::command]
pub fn get_compact_mode(app: tauri::AppHandle) -> Result<bool, String> {
    use tauri_plugin_store::StoreExt;
    let store = app.store(WINDOW_STORE_FILE).map_err(|error| error.to_string())?;
    compact_mode_from_value(store.get("compact_mode"))
}

#[tauri::command]
pub async fn set_compact_mode(app: tauri::AppHandle, compact: bool) -> Result<bool, String> {
    use tauri_plugin_store::StoreExt;
    let window = app.get_webview_window("main")
        .ok_or_else(|| "Floating window is unavailable".to_string())?;
    let store = app.store(WINDOW_STORE_FILE).map_err(|error| error.to_string())?;
    let previous = compact_mode_from_value(store.get("compact_mode"))?;
    let previous_size = window.inner_size().map_err(|error| error.to_string())?;
    let previous_position = window.outer_position().map_err(|error| error.to_string())?;
    let result = resize_floating_window(&window, compact).and_then(|()| {
        store.set("compact_mode", serde_json::json!(compact));
        store.save().map_err(|error| format!("Could not save window mode: {error}"))
    });
    if let Err(error) = result {
        store.set("compact_mode", serde_json::json!(previous));
        let mut rollback_errors = Vec::new();
        for rollback in [
            window.set_size(previous_size).map_err(|error| error.to_string()),
            window.set_position(previous_position).map_err(|error| error.to_string()),
            store.save().map_err(|error| error.to_string()),
        ] {
            if let Err(rollback_error) = rollback {
                log::error!("Could not restore previous window mode: {}", rollback_error);
                rollback_errors.push(rollback_error);
            }
        }
        return Err(if rollback_errors.is_empty() {
            error
        } else {
            format!("{}; rollback failed: {}", error, rollback_errors.join("; "))
        });
    }
    Ok(compact)
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct DailyStats {
    pub date: String,           // YYYY-MM-DD format
    pub transcription_count: u32,
    pub total_characters: u32,
    pub total_duration_secs: f32,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UsageStats {
    pub total_transcriptions: u32,
    pub total_characters: u32,
    pub total_duration_secs: f32,
    pub daily_stats: Vec<DailyStats>,  // Last 30 days
}

#[tauri::command]
pub async fn get_config(app: tauri::AppHandle) -> Result<AppConfig, String> {
    store::load_config(&app)
}

fn validate_backend(config: &AppConfig) -> Result<(), String> {
    if config.foundry.enabled {
        foundry::validate(config)
    } else {
        speech::validate_model_settings(&config.language)
    }
}

#[tauri::command]
pub async fn save_config_cmd(app: tauri::AppHandle, config: AppConfig) -> Result<(), String> {
    validate_backend(&config)?;
    let (modifiers, key) = parse_hotkey(&config.hotkey)?;
    let manager = app.try_state::<Arc<Mutex<HotkeyManager>>>()
        .ok_or_else(|| "Recording shortcut manager is unavailable".to_string())?;
    let mut manager = manager.lock().await;
    let previous = store::load_config(&app)?;
    let changed = previous.hotkey != config.hotkey;
    if changed {
        manager.register(modifiers, key).await?;
    }
    if let Err(error) = store::save_config(&app, &config) {
        let mut rollback_errors = Vec::new();
        if changed {
            let rollback = match parse_hotkey(&previous.hotkey) {
                Ok((modifiers, key)) => manager.register(modifiers, key).await,
                Err(error) => Err(error),
            };
            if let Err(rollback_error) = rollback {
                log::error!("Failed to restore recording shortcut: {}", rollback_error);
                rollback_errors.push(rollback_error);
            }
        }
        if let Err(rollback_error) = store::save_config(&app, &previous) {
            log::error!("Failed to restore previous configuration: {}", rollback_error);
            rollback_errors.push(rollback_error);
        }
        return Err(if rollback_errors.is_empty() {
            error
        } else {
            format!("{}; rollback failed: {}", error, rollback_errors.join("; "))
        });
    }
    Ok(())
}

#[tauri::command]
pub async fn start_recording(app: tauri::AppHandle, state: State<'_, AppState>) -> Result<(), String> {
    let config = store::load_config(&app)?;
    validate_backend(&config)?;
    let mut recording = state.recording.lock().await;
    if recording.is_some() || IS_TRANSCRIBING.load(Ordering::SeqCst) {
        return Err("A recording is already in progress.".into());
    }
    let mut screen_context = state.screen_context.lock().await;
    *screen_context = None;
    let capture = if !config.foundry.enabled && config.features.screen_phrase_hints_enabled {
        Some(crate::screen_context::start_capture())
    } else {
        None
    };
    let mut recorder = state.recorder.lock().await;
    recorder.start_recording(config.foundry.enabled)?;
    let turn = config.foundry.enabled.then(|| {
        foundry::Turn::start(config.clone(), recorder.streaming_audio())
    });
    *recording = Some((config.clone(), turn));
    *screen_context = capture;
    drop(screen_context);
    drop(recorder);
    if config.foundry.enabled {
        return Ok(());
    }
    tauri::async_runtime::spawn(async move {
        let openai_endpoint = if config.features.post_processing_mode != "none"
            && !config.azure.openai_key.is_empty()
            && !config.azure.openai_endpoint.is_empty()
        {
            Some(config.azure.openai_endpoint.as_str())
        } else {
            None
        };
        if !config.azure.speech_key.is_empty() {
            crate::azure::warm_connections(&config.azure.speech_region, openai_endpoint).await;
        }
    });
    Ok(())
}

#[tauri::command]
pub async fn get_audio_level(state: State<'_, AppState>) -> Result<f32, String> {
    let recorder = state.recorder.lock().await;
    Ok(recorder.get_audio_level())
}

#[tauri::command]
pub async fn stop_recording(state: State<'_, AppState>) -> Result<CompletedRecording, String> {
    let release = Instant::now();
    // Prevent concurrent transcription operations
    if IS_TRANSCRIBING.compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst).is_err() {
        log::warn!("Duplicate recording release while transcription is in progress");
        return Err("Transcription already in progress".to_string());
    }

    // Use a guard to ensure IS_TRANSCRIBING is reset even if we return early
    struct TranscriptionGuard;
    impl Drop for TranscriptionGuard {
        fn drop(&mut self) {
            IS_TRANSCRIBING.store(false, Ordering::SeqCst);
        }
    }
    let _guard = TranscriptionGuard;
    let hotkey = state.hotkey_release.lock().ok().and_then(|mut t| t.take());
    if let Some(observed) = hotkey {
        println!("[latency] hotkey_to_stop_command_ms={:.1}", release.saturating_duration_since(observed).as_secs_f64() * 1000.0);
    }
    let (config, turn) = state.recording.lock().await.take().ok_or("No active recording.")?;
    let capture = state.screen_context.lock().await.take();
    enum HistoryAudio {
        Foundry(Vec<f32>),
        Encoded(Vec<u8>),
    }
    let (result, audio) = if let Some(turn) = turn {
        state.recorder.lock().await.finish_stream()?;
        println!("[latency] foundry_capture_stop_ms={}", release.elapsed().as_millis());
        let (original, final_text, samples) = turn.finish().await?;
        println!("[latency] foundry_release_to_text_ms={}", release.elapsed().as_millis());
        let result = TranscriptionResult {
            polished: (original != final_text).then(|| final_text.clone()),
            original,
            final_text,
            post_processing_mode: config.features.post_processing_mode.clone(),
            warning: None,
        };
        (result, HistoryAudio::Foundry(samples))
    } else {
        let format = if config.language.stt_model == SttModel::MaiTranscribe2 {
            AudioFormat::Mp3
        } else {
            AudioFormat::Ogg
        };
        let data = state.recorder.lock().await.stop_recording(format)?;
        let result = transcribe_azure(&config, data.clone(), capture).await?;
        (result, HistoryAudio::Encoded(data))
    };
    if config.features.auto_insert_enabled {
        let insertion_started = Instant::now();
        let mut injector = state.injector.lock().await;
        let insertion_result = injector.inject_text(&result.final_text, config.foundry.enabled).await;
        println!("[latency] text_insertion_ms={:.1} success={}", insertion_started.elapsed().as_secs_f64() * 1000.0, insertion_result.is_ok());
        let paste = insertion_result?;
        println!("[latency] release_to_paste_dispatch_ms={}", paste.duration_since(release).as_millis());
        if let Some(observed) = hotkey {
            println!("[latency] hotkey_to_paste_dispatch_ms={}", paste.duration_since(observed).as_millis());
        }
        println!("[latency] release_to_insertion_complete_ms={}", release.elapsed().as_millis());
    }
    let audio_data = match audio {
        HistoryAudio::Foundry(samples) => samples_to_wav(&samples, FOUNDRY_RATE)?,
        HistoryAudio::Encoded(data) => data,
    };
    Ok(CompletedRecording { result, audio_data, command_ms: release.elapsed().as_secs_f64() * 1000.0 })
}

async fn transcribe_azure(
    config: &AppConfig,
    audio_data: Vec<u8>,
    capture: Option<Result<crate::screen_context::Capture, String>>,
) -> Result<TranscriptionResult, String> {
    if config.azure.speech_key.is_empty() {
        return Err("Azure Speech key not configured".to_string());
    }

    let mut warnings = Vec::new();
    let hints_started = Instant::now();
    let phrases = if config.features.screen_phrase_hints_enabled {
        let result = match capture {
            Some(Ok(capture)) => capture.finish().await,
            Some(Err(error)) => Err(error),
            None => Ok(Vec::new()),
        };
        match result {
            Ok(phrases) => phrases,
            Err(error) => {
                log::warn!("Screen phrase hints unavailable: {}", error);
                warnings.push(format!("Screen phrase hints unavailable: {}", error));
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };
    println!(
        "[screen-context] enabled={} request_phrase_count={} finish_wait_ms={:.1}",
        config.features.screen_phrase_hints_enabled,
        phrases.len(),
        hints_started.elapsed().as_secs_f64() * 1000.0,
    );

    // Transcribe audio with retry
    let speech_started = Instant::now();
    let transcript_result = speech::transcribe_audio_with_retry(
        audio_data,
        &config.azure.speech_key,
        &config.azure.speech_region,
        &config.language,
        &phrases,
        2, // max retries (1 initial + 1 retry)
    )
    .await;
    println!("[latency] speech_total_including_retries_ms={:.1} success={}", speech_started.elapsed().as_secs_f64() * 1000.0, transcript_result.is_ok());
    let transcript = transcript_result?;

    log::info!("Transcription: {}", transcript);

    // Post-process based on mode: none, polish, or translate
    let mode = config.features.post_processing_mode.clone();
    log::info!(">>> Post-processing mode from config: '{}'", mode);
    println!(">>> Post-processing mode from config: '{}'", mode);

    let processing_started = Instant::now();
    let (final_text, polished) = if !config.azure.openai_key.is_empty()
        && !config.azure.openai_endpoint.is_empty()
    {
        match mode.as_str() {
            "polish" => {
                log::info!(">>> Text polishing ENABLED - calling Azure OpenAI...");
                println!(">>> Text polishing ENABLED - calling Azure OpenAI...");
                match openai::polish_text(
                    &transcript,
                    &config.azure.openai_endpoint,
                    &config.azure.openai_key,
                    &config.azure.openai_deployment,
                )
                .await
                {
                    Ok(polished_text) => {
                        log::info!(">>> Polished text: {}", polished_text);
                        println!(">>> Polished text: {}", polished_text);
                        (polished_text.clone(), Some(polished_text))
                    }
                    Err(e) => {
                        log::warn!(">>> Failed to polish text: {}. Using original transcript.", e);
                        println!(">>> Failed to polish text: {}. Using original.", e);
                        warnings.push(format!("Polish failed: {}", e));
                        (transcript.clone(), None)
                    }
                }
            }
            "translate" => {
                let target_lang = &config.features.translate_target_language;
                log::info!(">>> Translation ENABLED - translating to {} via Azure OpenAI...", target_lang);
                println!(">>> Translation ENABLED - translating to {} via Azure OpenAI...", target_lang);
                match openai::translate_text(
                    &transcript,
                    target_lang,
                    &config.azure.openai_endpoint,
                    &config.azure.openai_key,
                    &config.azure.openai_deployment,
                )
                .await
                {
                    Ok(translated_text) => {
                        log::info!(">>> Translated text: {}", translated_text);
                        println!(">>> Translated text: {}", translated_text);
                        (translated_text.clone(), Some(translated_text))
                    }
                    Err(e) => {
                        log::warn!(">>> Failed to translate text: {}. Using original transcript.", e);
                        println!(">>> Failed to translate text: {}. Using original.", e);
                        warnings.push(format!("Translation failed: {}", e));
                        (transcript.clone(), None)
                    }
                }
            }
            _ => {
                log::info!(">>> Post-processing mode: none");
                println!(">>> Post-processing mode: none");
                (transcript.clone(), None)
            }
        }
    } else {
        log::info!(">>> OpenAI not configured - skipping post-processing");
        println!(">>> OpenAI not configured - skipping post-processing");
        (transcript.clone(), None)
    };

    let warning = if warnings.is_empty() {
        None
    } else {
        Some(warnings.join("; "))
    };
    println!("[latency] post_processing_ms={:.1} mode={} warning={}", processing_started.elapsed().as_secs_f64() * 1000.0, mode, warning.is_some());

    Ok(TranscriptionResult {
        original: transcript,
        polished,
        final_text,
        post_processing_mode: mode,
        warning,
    })
}

#[tauri::command]
pub async fn open_config_window(app: tauri::AppHandle) -> Result<(), String> {
    use tauri::Manager;

    if let Some(window) = app.get_webview_window("config") {
        window.show().map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
    } else {
        tauri::webview::WebviewWindowBuilder::new(
            &app,
            "config",
            tauri::WebviewUrl::App("/config".into()),
        )
        .title("FluxVoice Configuration")
        .inner_size(800.0, 600.0)
        .resizable(true)
        .center()
        .build()
        .map_err(|e| e.to_string())?;
    }

    Ok(())
}

#[tauri::command]
pub async fn save_history_item(
    app: tauri::AppHandle,
    item: TranscriptionHistoryItem,
) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || persist_history_item(app, item))
        .await.map_err(|e| format!("History worker failed: {e}"))?
}

fn prepend_history(
    history: Option<serde_json::Value>,
    item: TranscriptionHistoryItem,
) -> Result<serde_json::Value, String> {
    let mut history = history.unwrap_or_else(|| serde_json::json!([]));
    let entries = history.as_array_mut().ok_or("Saved history is not an array")?;
    entries.insert(0, serde_json::to_value(item)
        .map_err(|e| format!("Failed to serialize history item: {e}"))?);
    Ok(history)
}

fn persist_history_item(app: tauri::AppHandle, item: TranscriptionHistoryItem) -> Result<(), String> {
    let started = Instant::now();
    use tauri_plugin_store::StoreExt;

    let store = app
        .store(HISTORY_STORE_FILE)
        .map_err(|e| format!("Failed to open history store: {}", e))?;

    // Keep previous WAVs in their stored form instead of decoding, cloning
    // and re-encoding every byte of every previous recording.
    store.set("history", prepend_history(store.get("history"), item)?);

    // Immediately flush to disk
    store
        .save()
        .map_err(|e| format!("Failed to save history store: {}", e))?;

    println!("[latency] background_history_save_ms={:.1}", started.elapsed().as_secs_f64() * 1000.0);

    Ok(())
}

#[tauri::command]
pub async fn load_history(app: tauri::AppHandle) -> Result<Vec<TranscriptionHistoryItem>, String> {
    use tauri_plugin_store::StoreExt;

    let store = app
        .store(HISTORY_STORE_FILE)
        .map_err(|e| format!("Failed to open history store: {}", e))?;

    let history: Vec<TranscriptionHistoryItem> = store
        .get("history")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();

    log::info!("Loaded {} history items from disk", history.len());

    Ok(history)
}

#[tauri::command]
pub async fn export_history(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
) -> Result<Option<crate::history_export::HistoryExportResult>, String> {
    use tauri_plugin_dialog::DialogExt;
    use tauri_plugin_store::StoreExt;

    let result = tauri::async_runtime::spawn_blocking(move || {
        let directory = app.dialog().file()
            .set_title("Choose directory for recordings and transcripts")
            .set_parent(&window)
            .blocking_pick_folder();
        let Some(directory) = directory else { return Ok(None) };
        let directory = directory.into_path()
            .map_err(|error| format!("Export requires a local directory: {error}"))?;
        let store = app.store(HISTORY_STORE_FILE)
            .map_err(|error| format!("Failed to open history store: {error}"))?;
        let items: Vec<TranscriptionHistoryItem> = match store.get("history") {
            Some(value) => serde_json::from_value(value)
                .map_err(|error| format!("Saved history is invalid: {error}"))?,
            None => Vec::new(),
        };
        crate::history_export::export_all(&directory, &items).map(Some)
    }).await.map_err(|error| format!("History export worker failed: {error}"))?;
    if let Err(error) = &result {
        log::error!("History export failed: {}", error);
    }
    result
}

#[tauri::command]
pub async fn clear_history(app: tauri::AppHandle) -> Result<(), String> {
    use tauri_plugin_store::StoreExt;

    let store = app
        .store(HISTORY_STORE_FILE)
        .map_err(|e| format!("Failed to open history store: {}", e))?;

    let empty_history: Vec<TranscriptionHistoryItem> = vec![];
    let history_value = serde_json::to_value(&empty_history)
        .map_err(|e| format!("Failed to serialize empty history: {}", e))?;

    store.set("history", history_value);

    store
        .save()
        .map_err(|e| format!("Failed to save history store: {}", e))?;

    log::info!("History cleared");

    Ok(())
}

fn get_today_date() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

#[tauri::command]
pub async fn update_stats(
    app: tauri::AppHandle,
    characters: u32,
    duration_secs: f32,
) -> Result<(), String> {
    let started = Instant::now();
    use tauri_plugin_store::StoreExt;

    let store = app
        .store(STATS_STORE_FILE)
        .map_err(|e| format!("Failed to open stats store: {}", e))?;

    // Load existing stats
    let mut stats: UsageStats = store
        .get("stats")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();

    // Update totals
    stats.total_transcriptions += 1;
    stats.total_characters += characters;
    stats.total_duration_secs += duration_secs;

    // Update daily stats
    let today = get_today_date();
    if let Some(daily) = stats.daily_stats.iter_mut().find(|d| d.date == today) {
        daily.transcription_count += 1;
        daily.total_characters += characters;
        daily.total_duration_secs += duration_secs;
    } else {
        stats.daily_stats.push(DailyStats {
            date: today,
            transcription_count: 1,
            total_characters: characters,
            total_duration_secs: duration_secs,
        });
    }

    // Keep only last 30 days
    if stats.daily_stats.len() > 30 {
        stats.daily_stats = stats.daily_stats.into_iter().rev().take(30).rev().collect();
    }

    // Save back
    let stats_value = serde_json::to_value(&stats)
        .map_err(|e| format!("Failed to serialize stats: {}", e))?;

    store.set("stats", stats_value);

    store
        .save()
        .map_err(|e| format!("Failed to save stats store: {}", e))?;

    log::info!(
        "Stats updated: {} transcriptions, {} chars total",
        stats.total_transcriptions,
        stats.total_characters
    );
    println!("[latency] background_stats_save_ms={:.1}", started.elapsed().as_secs_f64() * 1000.0);

    Ok(())
}

#[tauri::command]
pub async fn get_stats(app: tauri::AppHandle) -> Result<UsageStats, String> {
    use tauri_plugin_store::StoreExt;

    let store = app
        .store(STATS_STORE_FILE)
        .map_err(|e| format!("Failed to open stats store: {}", e))?;

    let stats: UsageStats = store
        .get("stats")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default();

    Ok(stats)
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindowPosition {
    pub x: i32,
    pub y: i32,
}

#[tauri::command]
pub async fn save_window_position(
    app: tauri::AppHandle,
    x: i32,
    y: i32,
) -> Result<(), String> {
    use tauri_plugin_store::StoreExt;

    let store = app
        .store(WINDOW_STORE_FILE)
        .map_err(|e| format!("Failed to open window store: {}", e))?;

    let position = WindowPosition { x, y };
    let position_value = serde_json::to_value(&position)
        .map_err(|e| format!("Failed to serialize position: {}", e))?;

    store.set("position", position_value);

    store
        .save()
        .map_err(|e| format!("Failed to save window store: {}", e))?;

    log::info!("Window position saved: ({}, {})", x, y);

    Ok(())
}

#[tauri::command]
pub async fn load_window_position(app: tauri::AppHandle) -> Result<Option<WindowPosition>, String> {
    use tauri_plugin_store::StoreExt;

    let store = app
        .store(WINDOW_STORE_FILE)
        .map_err(|e| format!("Failed to open window store: {}", e))?;

    let position: Option<WindowPosition> = store
        .get("position")
        .and_then(|v| serde_json::from_value(v.clone()).ok());

    Ok(position)
}

#[cfg(test)]
mod history_tests {
    use super::*;

    #[test]
    fn prepending_preserves_older_recordings_and_rejects_a_broken_store() {
        let item = TranscriptionHistoryItem {
            original: "one".into(), polished: None, final_text: "one".into(),
            timestamp: 1, audio_data: Some(vec![10, 20, 30]),
        };
        let older = serde_json::json!({"audio_data": [0, 255], "other": true});
        let result = prepend_history(Some(serde_json::json!([older])), item.clone()).unwrap();
        assert_eq!(result[1], older);
        assert_eq!(result[0]["audio_data"], serde_json::json!([10, 20, 30]));
        assert!(prepend_history(Some(serde_json::json!({})), item).is_err());
    }
}

#[cfg(test)]
mod window_mode_tests {
    use super::*;

    #[test]
    fn tiny_mode_is_exactly_32_logical_pixels() {
        assert_eq!(floating_window_dimensions(true), (32, 32));
        assert_eq!(floating_window_dimensions(false), (300, 100));
    }

    #[test]
    fn existing_window_settings_default_to_normal_mode() {
        assert!(!compact_mode_from_value(None).unwrap());
        assert!(compact_mode_from_value(Some(serde_json::json!(true))).unwrap());
        assert!(!compact_mode_from_value(Some(serde_json::json!(false))).unwrap());
        assert!(compact_mode_from_value(Some(serde_json::json!("invalid"))).is_err());
    }
}
