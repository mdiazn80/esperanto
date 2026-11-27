mod audio;
mod diarizer;
mod dock_icon;
mod models;
mod pipeline;
mod segmenter;
mod transcriber;
mod translator;

use std::path::PathBuf;
use std::sync::Arc;

use parking_lot::Mutex;
use tauri::{AppHandle, Manager, State};

use diarizer::SpeakerTracker;
use pipeline::{Pipeline, SessionConfig};

struct AppState {
    models_root: PathBuf,
    pipeline: Mutex<Option<Pipeline>>,
    tracker: Arc<Mutex<SpeakerTracker>>,
    downloads: Mutex<Vec<String>>,
}

type CmdResult<T> = Result<T, String>;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

// ---------------------------------------------------------------- models ---

#[tauri::command]
fn list_models(state: State<'_, AppState>) -> Vec<models::ModelInfo> {
    models::list(&state.models_root)
}

#[tauri::command]
async fn download_model(app: AppHandle, state: State<'_, AppState>, id: String) -> CmdResult<()> {
    {
        let mut d = state.downloads.lock();
        if d.contains(&id) {
            return Err("download already in progress".into());
        }
        d.push(id.clone());
    }
    let result = models::download(&app, &state.models_root, &id).await;
    state.downloads.lock().retain(|x| *x != id);
    result.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
fn delete_model(state: State<'_, AppState>, id: String) -> CmdResult<()> {
    models::delete(&state.models_root, &id).map_err(err)
}

#[tauri::command]
fn models_dir(state: State<'_, AppState>) -> String {
    state.models_root.display().to_string()
}

// ------------------------------------------------------------ permission ---

#[tauri::command]
fn audio_permission() -> audio::Permission {
    audio::permission()
}

#[tauri::command]
async fn request_audio_permission() -> audio::Permission {
    // Blocks until the user answers the system dialog.
    tauri::async_runtime::spawn_blocking(audio::request_permission)
        .await
        .unwrap_or(audio::Permission::Unknown)
}

// --------------------------------------------------------------- session ---

#[tauri::command]
async fn start_session(app: AppHandle, config: SessionConfig) -> CmdResult<()> {
    // Model loading blocks for a moment: keep it off the main thread.
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let mut slot = state.pipeline.lock();
        if let Some(mut old) = slot.take() {
            old.stop();
        }
        let p = Pipeline::start(
            app.clone(),
            state.models_root.clone(),
            config,
            state.tracker.clone(),
        )
        .map_err(|e| format!("{e:#}"))?;
        *slot = Some(p);
        Ok(())
    })
    .await
    .map_err(err)?
}

#[tauri::command]
async fn stop_session(app: AppHandle) -> CmdResult<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let state = app.state::<AppState>();
        let p = state.pipeline.lock().take();
        if let Some(mut p) = p {
            p.stop();
        }
    })
    .await
    .map_err(err)
}

#[tauri::command]
fn set_output_language(state: State<'_, AppState>, language: String) {
    if let Some(p) = state.pipeline.lock().as_ref() {
        p.live.write().output_language = language;
    }
}

#[tauri::command]
fn set_live_translation(state: State<'_, AppState>, enabled: bool) {
    if let Some(p) = state.pipeline.lock().as_ref() {
        p.live.write().live_translation = enabled;
    }
}

// -------------------------------------------------------------- speakers ---

/// Moves a segment to another speaker (`speaker == 0` creates a new one).
/// Returns the final speaker id.
#[tauri::command]
fn reassign_segment(state: State<'_, AppState>, segment: u64, speaker: u32) -> u32 {
    state.tracker.lock().reassign(segment, speaker)
}

#[tauri::command]
fn merge_speakers(state: State<'_, AppState>, from: u32, into: u32) {
    state.tracker.lock().merge(from, into);
}

#[tauri::command]
fn clear_speakers(state: State<'_, AppState>) {
    state.tracker.lock().clear();
}

// ----------------------------------------------------------------- files ---

// ------------------------------------------------------------ appearance ---

#[tauri::command]
fn set_app_icon(app: AppHandle, dark: bool) -> CmdResult<()> {
    dock_icon::set(&app, dark).map_err(err)
}

#[tauri::command]
fn save_text_file(path: String, contents: String) -> CmdResult<()> {
    std::fs::write(path, contents).map_err(err)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let mut builder = tauri::Builder::default();

    // single-instance must be the first plugin registered.
    #[cfg(desktop)]
    {
        builder = builder.plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }));
    }

    builder
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(log::LevelFilter::Info)
                .level_for("whisper_rs", log::LevelFilter::Warn)
                .level_for("ort", log::LevelFilter::Warn)
                .target(tauri_plugin_log::Target::new(
                    tauri_plugin_log::TargetKind::Stdout,
                ))
                .target(tauri_plugin_log::Target::new(
                    tauri_plugin_log::TargetKind::LogDir { file_name: None },
                ))
                .target(tauri_plugin_log::Target::new(
                    tauri_plugin_log::TargetKind::Webview,
                ))
                .build(),
        )
        .plugin(tauri_plugin_window_state::Builder::default().build())
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .setup(|app| {
            let models_root = app.path().app_data_dir()?.join("models");
            std::fs::create_dir_all(&models_root)?;
            log::info!("models directory: {}", models_root.display());
            app.manage(AppState {
                models_root,
                pipeline: Mutex::new(None),
                tracker: Arc::new(Mutex::new(SpeakerTracker::default())),
                downloads: Mutex::new(Vec::new()),
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            list_models,
            download_model,
            delete_model,
            models_dir,
            audio_permission,
            request_audio_permission,
            start_session,
            stop_session,
            set_output_language,
            set_live_translation,
            reassign_segment,
            merge_speakers,
            clear_speakers,
            save_text_file,
            set_app_icon,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests;
