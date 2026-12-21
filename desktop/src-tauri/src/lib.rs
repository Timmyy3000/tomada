//! Tomada native host. A thin shell around the web UI in `desktop/src`.
//!
//! The UI starts the local `tomada-mcp` engine as a sidecar through the shell
//! plugin and speaks MCP to it over stdio (see `src/adapter/host`). Files,
//! dialogs and media playback also go through official plugins. The only
//! custom commands report what the app shows to the session record
//! (`session.rs`), which agents' engines read, and `allow_media`, which lets the
//! viewer play one media file outside the workspace. Permissions live in `capabilities/`.

mod session;

use session::{Project, Session};
use std::sync::Arc;
use std::path::Path;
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

/// Extensions a project's media can have (video, sound, stills). Nothing else is ever opened to the webview.
const MEDIA_EXTENSIONS: &[&str] = &[
    "mp4", "mov", "m4v", "mkv", "webm", "avi", "wav", "m4a", "mp3", "aac", "flac", "ogg", "opus", "png", "jpg", "jpeg", "gif", "webp",
];

fn has_media_extension(p: &Path) -> bool {
    let ext = p.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    MEDIA_EXTENSIONS.contains(&ext.as_str())
}

/// Whether `path` is an existing regular media file, by extension, both as named and where it really is (a link
/// named clip.mp4 that points at a key file is refused). Returns its canonical form.
/// ponytail: a hard link keeps its own name, so one named clip.mp4 still passes; sniff the content if that matters.
fn media_file(path: &str) -> Result<std::path::PathBuf, String> {
    let p = Path::new(path);
    if !p.is_absolute() {
        return Err("not an absolute path".into());
    }
    if !has_media_extension(p) {
        return Err("not a media file".into());
    }
    let canonical = p.canonicalize().map_err(|e| e.to_string())?;
    if !has_media_extension(&canonical) {
        return Err("not a media file".into());
    }
    if !canonical.is_file() {
        return Err("not a file".into());
    }
    Ok(canonical)
}

/// Let the viewer read one media file a project uses outside the workspace: that file only, never its folder.
/// ponytail: the webview names the file, so any media file on disk can be opened; check it against the open
/// project's media list here if the webview ever loads content that isn't the app's own.
#[tauri::command]
fn allow_media(app: tauri::AppHandle, path: String) -> Result<(), String> {
    let file = media_file(&path)?;
    let scope = app.asset_protocol_scope();
    scope.allow_file(&file).map_err(|e| e.to_string())?;
    // The webview asks with the path as the project names it; allow that spelling too when it differs.
    if Path::new(&path) != file {
        scope.allow_file(&path).map_err(|e| e.to_string())?;
    }
    Ok(())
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
        .invoke_handler(tauri::generate_handler![session_projects, session_roots, allow_media])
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

#[cfg(test)]
mod tests {
    use super::media_file;

    #[test]
    fn allows_only_existing_media_files() {
        let dir = std::env::temp_dir().join(format!("tomada-allow-media-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder.mp4")).unwrap();
        std::fs::write(dir.join("clip.MP4"), b"x").unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        assert!(media_file(dir.join("clip.MP4").to_str().unwrap()).is_ok());
        assert!(media_file(dir.join("notes.txt").to_str().unwrap()).is_err());
        assert!(media_file(dir.join("missing.mp4").to_str().unwrap()).is_err());
        assert!(media_file(dir.join("folder.mp4").to_str().unwrap()).is_err());
        assert!(media_file("clip.mp4").is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A link named like media is judged by its target: link.mp4 -> notes.txt is refused, link.mp4 -> clip.mp4 allowed.
    #[test]
    fn judges_a_link_by_its_target() {
        #[cfg(unix)]
        use std::os::unix::fs::symlink as link;
        #[cfg(windows)]
        use std::os::windows::fs::symlink_file as link;
        let dir = std::env::temp_dir().join(format!("tomada-allow-link-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        std::fs::write(dir.join("clip.mp4"), b"x").unwrap();
        // Windows needs Developer Mode or admin rights for a symlink; without them there is nothing to check.
        if link(dir.join("notes.txt"), dir.join("bad.mp4")).is_ok() {
            assert!(media_file(dir.join("bad.mp4").to_str().unwrap()).is_err());
            link(dir.join("clip.mp4"), dir.join("good.mp4")).unwrap();
            assert!(media_file(dir.join("good.mp4").to_str().unwrap()).is_ok());
        } else {
            assert!(cfg!(windows), "symlinks always work on unix");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
