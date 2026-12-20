//! Tomada native host. A thin shell around the web UI in `desktop/src`.
//!
//! No engine dependency lives here. The UI talks to the engine through the
//! typed client boundary (a local app server). When that lands, this is where
//! the host will start or discover the server and hand its address to the UI,
//! e.g. in a `.setup(|app| { ... })` hook. Keep the bridge out of Tauri
//! commands so the browser demo mode and the desktop app share one path.

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        // Engine/SDK bridge attaches here (local app server per the typed client boundary).
        .run(tauri::generate_context!())
        .expect("error while running Tomada");
}
