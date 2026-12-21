//! Tomada native host. A thin shell around the web UI in `desktop/src`.
//!
//! The UI starts the local `tomada-mcp` engine as a sidecar through the shell
//! plugin and speaks MCP to it over stdio (see `src/adapter/host`). Files,
//! dialogs and media playback also go through official plugins. The only
//! custom commands report what the app shows to the session record
//! (`session.rs`), which agents' engines read. Permissions live in `capabilities/`.

mod session;

use session::{Project, Session};
use std::sync::Arc;
use tauri::{Manager, RunEvent, WindowEvent};

/// The webview reports the project it shows (empty on Home), at the revision it shows.
#[tauri::command]
fn session_projects(state: tauri::State<'_, Option<Arc<Session>>>, projects: Vec<Project>) -> Result<(), String> {
    state.as_ref().map_or(Ok(()), |s| s.set_projects(projects).map_err(|e| e.to_string()))
}

/// The webview reports the workspace folder(s), default first.
#[tauri::command]
fn session_roots(state: tauri::State<'_, Option<Arc<Session>>>, roots: Vec<String>) -> Result<(), String> {
    state.as_ref().map_or(Ok(()), |s| s.set_roots(&roots).map_err(|e| e.to_string()))
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        // After fs: restores the fs and asset-protocol scopes the dialog granted
        // (the chosen workspace) when the app restarts.
        .plugin(tauri_plugin_persisted_scope::init())
        .setup(|app| {
            // No per-user folder (no APPDATA/HOME): the app runs, agents just can't see it.
            let session = session::home().map(|h| Arc::new(Session::new(h, &app.package_info().version.to_string())));
            if let Some(s) = &session {
                s.prune(std::time::SystemTime::now());
                let _ = s.write();
                let beat = Arc::clone(s);
                std::thread::spawn(move || loop {
                    std::thread::sleep(session::HEARTBEAT);
                    let _ = beat.write();
                });
            }
            app.manage(session);
            Ok(())
        })
        .on_window_event(|window, event| {
            // Back from sleep or another app: a fresh record at once, not at the next beat.
            if let WindowEvent::Focused(true) = event {
                if let Some(s) = window.state::<Option<Arc<Session>>>().as_ref() {
                    let _ = s.write();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![session_projects, session_roots])
        .build(tauri::generate_context!())
        .expect("error while running Tomada")
        .run(|app, event| {
            if let RunEvent::Exit = event {
                if let Some(s) = app.state::<Option<Arc<Session>>>().as_ref() {
                    s.remove();
                }
            }
        });
}
