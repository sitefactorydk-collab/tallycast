//! Tallycast — a cross-platform screen recorder built on Tauri.

mod audio;
mod cursorfx;
mod dxgi;
mod edit;
mod editor;
mod engine;
mod ffmpeg;
mod flow;
mod hwenc;
mod library;
mod media;
mod mediaserver;
mod recorder;
mod settings;
mod shot;
mod trash;
mod util;
mod wins;

use tauri::AppHandle;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_global_shortcut::{Code, GlobalShortcutExt, Modifiers, Shortcut, ShortcutState};

fn record_shortcut() -> Shortcut {
    Shortcut::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::KeyR)
}

fn pause_shortcut() -> Shortcut {
    Shortcut::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::KeyP)
}

fn shot_shortcut() -> Shortcut {
    Shortcut::new(Some(Modifiers::ALT | Modifiers::SHIFT), Code::KeyS)
}

/// Runs blocking work off the UI thread.
async fn blocking<T, F>(app: AppHandle, f: F) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(AppHandle) -> Result<T, String> + Send + 'static,
{
    tauri::async_runtime::spawn_blocking(move || f(app)).await.map_err(|e| e.to_string())?
}

/// Capture-flow commands always resolve; failures arrive as a `capture-error` event,
/// because the window that called (overlay, countdown, bar) may already be closed.
async fn flow_step<F>(app: AppHandle, f: F) -> Result<(), String>
where
    F: FnOnce(&AppHandle) -> Result<(), String> + Send + 'static,
{
    blocking(app, move |app| {
        let result = f(&app);
        flow::report(&app, result);
        Ok(())
    })
    .await
}

// ───────────────────────────── settings & environment ─────────────────────────────

#[tauri::command]
async fn get_environment(app: AppHandle) -> Result<flow::Environment, String> {
    blocking(app, |app| flow::environment(&app)).await
}

#[tauri::command]
async fn get_settings(app: AppHandle) -> Result<settings::Settings, String> {
    blocking(app, |app| Ok(settings::load(&app))).await
}

#[tauri::command]
async fn save_settings(app: AppHandle, settings: settings::Settings) -> Result<(), String> {
    blocking(app, move |app| settings::save(&app, &settings)).await
}

/// Which video engines work on this PC; `force` probes again.
#[tauri::command]
async fn get_engines(app: AppHandle, force: bool) -> Result<engine::EngineView, String> {
    blocking(app, move |app| engine::view(&app, force)).await
}

/// Opens a page of Tallycast's GitHub repository (release notes, installer download)
/// in the browser. Nothing else may be opened this way.
#[tauri::command]
async fn open_url(app: AppHandle, url: String) -> Result<(), String> {
    blocking(app, move |_| {
        let allowed = format!("https://github.com/{}/", flow::REPO);
        if !url.starts_with(&allowed) || url.chars().any(|c| c.is_whitespace() || c == '"') {
            return Err("Only links to Tallycast's GitHub page can be opened.".into());
        }
        util::open_url(&url)
    })
    .await
}

/// Downloads the newest release from inside the app, checks its signature against the
/// public key in tauri.conf.json, and runs the installer. On Windows the installer closes
/// Tallycast, updates it without questions and starts it again. Progress arrives as
/// `update-progress` events, then `update-installing`.
///
/// Returns `false` when the update feed has nothing newer (e.g. a release built before
/// in-app updates existed); the window then offers the installer download instead.
#[tauri::command]
async fn install_update(app: AppHandle) -> Result<bool, String> {
    use tauri::{Emitter, Manager};
    use tauri_plugin_updater::UpdaterExt;

    // Annotate saves when its window closes, and the editor may be exporting: quitting
    // under them would lose work.
    if app.get_webview_window(wins::EDITOR).is_some() || app.get_webview_window(wins::SHOT).is_some() {
        return Err("Close the Editor and Annotate windows first so your work is saved, \
                    then choose Update now again."
            .into());
    }
    let updater = app.updater().map_err(|e| e.to_string())?;
    let Some(update) = updater.check().await.map_err(|e| e.to_string())? else {
        return Ok(false);
    };
    let progress = app.clone();
    let finished = app.clone();
    let mut downloaded: u64 = 0;
    update
        .download_and_install(
            move |chunk, total| {
                downloaded += chunk as u64;
                let _ = progress
                    .emit("update-progress", serde_json::json!({ "downloaded": downloaded, "total": total }));
            },
            move || {
                let _ = finished.emit("update-installing", ());
            },
        )
        .await
        .map_err(|e| e.to_string())?;
    // Windows exits during the install step and never gets here; elsewhere, restart.
    app.restart()
}

#[tauri::command]
async fn pick_folder(app: AppHandle) -> Result<Option<String>, String> {
    blocking(app, |app| {
        let picked =
            app.dialog().file().set_title("Choose where recordings are saved").blocking_pick_folder();
        Ok(picked.and_then(|p| p.into_path().ok()).map(|p| util::path_str(&p)))
    })
    .await
}

#[tauri::command]
async fn pick_ffmpeg(app: AppHandle) -> Result<Option<String>, String> {
    blocking(app, |app| {
        let mut dialog = app.dialog().file().set_title("Locate the FFmpeg program");
        if cfg!(windows) {
            dialog = dialog.add_filter("FFmpeg", &["exe"]);
        }
        let picked = dialog.blocking_pick_file();
        Ok(picked.and_then(|p| p.into_path().ok()).map(|p| util::path_str(&p)))
    })
    .await
}

// ───────────────────────────── library ─────────────────────────────

#[tauri::command]
async fn list_recordings(app: AppHandle) -> Result<Vec<library::RecordingView>, String> {
    blocking(app, |app| Ok(library::list(&app))).await
}

#[tauri::command]
async fn delete_recording(app: AppHandle, id: String) -> Result<(), String> {
    blocking(app, move |app| library::delete(&app, &id)).await
}

#[tauri::command]
async fn open_recording(app: AppHandle, id: String) -> Result<(), String> {
    blocking(app, move |app| flow::open_recording(&app, &id, false)).await
}

#[tauri::command]
async fn reveal_recording(app: AppHandle, id: String) -> Result<(), String> {
    blocking(app, move |app| flow::open_recording(&app, &id, true)).await
}

#[tauri::command]
async fn open_output_dir(app: AppHandle) -> Result<(), String> {
    blocking(app, |app| flow::open_output_dir(&app)).await
}

#[tauri::command]
async fn clear_output_dir(app: AppHandle) -> Result<Option<usize>, String> {
    blocking(app, |app| flow::clear_output_dir(&app)).await
}

// ───────────────────────────── editor ─────────────────────────────

#[tauri::command]
async fn open_editor(app: AppHandle, id: String) -> Result<(), String> {
    blocking(app, move |app| editor::open(&app, &id)).await
}

#[tauri::command]
async fn editor_load(app: AppHandle, id: String) -> Result<editor::EditorData, String> {
    blocking(app, move |app| editor::load(&app, &id)).await
}

#[tauri::command]
async fn editor_filmstrip(app: AppHandle, id: String, count: usize, height: u32) -> Result<(), String> {
    blocking(app, move |app| editor::filmstrip(&app, &id, count, height)).await
}

#[tauri::command]
async fn editor_waveform(app: AppHandle, id: String) -> Result<Option<editor::Waveform>, String> {
    blocking(app, move |app| editor::waveform(&app, &id)).await
}

#[tauri::command]
async fn editor_save_edits(app: AppHandle, id: String, edits: edit::Edits) -> Result<(), String> {
    blocking(app, move |app| editor::save_edits(&app, &id, &edits)).await
}

#[tauri::command]
async fn editor_export(
    app: AppHandle,
    id: String,
    edits: edit::Edits,
    reencode: bool,
) -> Result<editor::ExportResult, String> {
    blocking(app, move |app| editor::export(&app, &id, &edits, reencode)).await
}

#[tauri::command]
async fn editor_cancel_export(app: AppHandle) -> Result<(), String> {
    blocking(app, |app| {
        editor::cancel_export(&app);
        Ok(())
    })
    .await
}

// ───────────────────────────── capture flow ─────────────────────────────

#[tauri::command]
async fn begin_capture(app: AppHandle, mode: String, monitor: usize) -> Result<(), String> {
    flow_step(app, move |app| flow::begin_capture(app, &mode, monitor)).await
}

#[tauri::command]
async fn begin_screenshot(app: AppHandle, mode: String, monitor: usize) -> Result<(), String> {
    flow_step(app, move |app| flow::begin_screenshot(app, &mode, monitor)).await
}

/// A localhost URL for a library item's file, so a page can read it (e.g. to copy it).
#[tauri::command]
async fn recording_url(app: AppHandle, id: String) -> Result<String, String> {
    blocking(app, move |app| {
        let rec = library::find(&app, &id).ok_or("That item is no longer in the library.")?;
        editor::media_url(&app, std::path::Path::new(&rec.path))
    })
    .await
}

#[tauri::command]
async fn open_shot(app: AppHandle, id: String) -> Result<(), String> {
    blocking(app, move |app| wins::open_shot(&app, &id)).await
}

#[tauri::command]
async fn shot_load(app: AppHandle, id: String) -> Result<shot::ShotData, String> {
    blocking(app, move |app| shot::load(&app, &id)).await
}

#[tauri::command]
async fn shot_save(
    app: AppHandle,
    id: String,
    png: String,
    annotations: serde_json::Value,
) -> Result<library::RecordingView, String> {
    blocking(app, move |app| shot::save(&app, &id, &png, &annotations)).await
}

#[tauri::command]
async fn region_selected(app: AppHandle, x: i32, y: i32, width: u32, height: u32) -> Result<(), String> {
    flow_step(app, move |app| flow::region_selected(app, x, y, width, height)).await
}

#[tauri::command]
async fn countdown_done(app: AppHandle) -> Result<(), String> {
    flow_step(app, flow::countdown_done).await
}

#[tauri::command]
async fn toggle_pause(app: AppHandle) -> Result<bool, String> {
    blocking(app, |app| flow::toggle_pause(&app)).await
}

#[tauri::command]
async fn stop_recording(app: AppHandle) -> Result<(), String> {
    flow_step(app, flow::stop_recording).await
}

#[tauri::command]
async fn cancel_capture(app: AppHandle) -> Result<(), String> {
    blocking(app, |app| {
        flow::cancel(&app);
        Ok(())
    })
    .await
}

#[tauri::command]
async fn get_status(app: AppHandle) -> Result<flow::Status, String> {
    blocking(app, |app| Ok(flow::status(&app))).await
}

#[tauri::command]
async fn set_webcam_size(app: AppHandle, size: String) -> Result<(), String> {
    blocking(app, move |app| flow::resize_webcam(&app, &size)).await
}

pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if !matches!(event.state(), ShortcutState::Pressed) {
                        return;
                    }
                    let app = app.clone();
                    if shortcut == &record_shortcut() {
                        let _ = tauri::async_runtime::spawn_blocking(move || flow::hotkey_record(&app));
                    } else if shortcut == &shot_shortcut() {
                        let _ = tauri::async_runtime::spawn_blocking(move || flow::hotkey_screenshot(&app));
                    } else if shortcut == &pause_shortcut() {
                        let _ = tauri::async_runtime::spawn_blocking(move || {
                            let _ = flow::toggle_pause(&app);
                        });
                    }
                })
                .build(),
        )
        .manage(flow::AppState::default())
        .manage(editor::EditorState::default())
        .manage(engine::EngineState::default())
        .setup(|app| {
            for shortcut in [record_shortcut(), pause_shortcut(), shot_shortcut()] {
                if let Err(e) = app.global_shortcut().register(shortcut) {
                    // Another app may own the combination; recording still works from the UI.
                    eprintln!("[tallycast] could not register a global hotkey: {e}");
                }
            }
            engine::warm_up(app.handle());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            get_environment,
            get_settings,
            save_settings,
            get_engines,
            open_url,
            install_update,
            pick_folder,
            pick_ffmpeg,
            list_recordings,
            delete_recording,
            open_recording,
            reveal_recording,
            open_output_dir,
            clear_output_dir,
            open_editor,
            editor_load,
            editor_filmstrip,
            editor_waveform,
            editor_save_edits,
            editor_export,
            editor_cancel_export,
            begin_capture,
            begin_screenshot,
            open_shot,
            recording_url,
            shot_load,
            shot_save,
            region_selected,
            countdown_done,
            toggle_pause,
            stop_recording,
            cancel_capture,
            get_status,
            set_webcam_size,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Tallycast");
}
