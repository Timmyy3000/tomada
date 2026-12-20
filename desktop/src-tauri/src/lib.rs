//! Tomada native host. A thin shell around the web UI in `desktop/src`.
//!
//! The UI starts the local `tomada-mcp` engine as a sidecar through the shell
//! plugin and speaks MCP to it over stdio (see `src/adapter/host`). Files,
//! dialogs and media playback also go through official plugins, so there are
//! no custom Tauri commands here. Permissions live in `capabilities/`.

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        // After fs: restores the fs and asset-protocol scopes the dialog granted
        // (the chosen workspace) when the app restarts.
        .plugin(tauri_plugin_persisted_scope::init())
        .run(tauri::generate_context!())
        .expect("error while running Tomada");
}
