//! Deleting the app's own leftovers: preview pictures, and what an export stopped mid-render left. The webview has no
//! other way to delete, so opening a project's folder to it never puts the user's files at risk.

use std::path::Path;
use tauri::{AppHandle, Runtime};
use tauri_plugin_fs::FsExt;

const PREVIEWS: &str = ".tomada-preview";

/// `.<name>.<pid>-<n>.tmp` or `.<name>.<pid>-<n>.side.tmp`: what the engine renders to before it renames.
fn is_render_scrap(name: &str) -> bool {
    let Some(rest) = name.strip_prefix('.').and_then(|n| n.strip_suffix(".tmp")) else { return false };
    let rest = rest.strip_suffix(".side").unwrap_or(rest);
    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    rest.rsplit_once('.').is_some_and(|(file, run)| !file.is_empty() && run.split_once('-').is_some_and(|(pid, n)| digits(pid) && digits(n)))
}

/// Delete `path` if it is one of the app's own: a file in, or one engine's folder of, the preview folder, or a render's
/// leftover. By where it really is, so a link can't lead to anything else.
fn remove(path: &Path) -> Result<(), String> {
    let refused = || format!("{} isn't one of Tomada's own files", path.display());
    let name = path.file_name().and_then(|n| n.to_str()).ok_or_else(refused)?;
    let folder = path.parent().ok_or_else(refused)?.canonicalize().map_err(|e| e.to_string())?;
    let real = folder.join(name);
    let kind = std::fs::symlink_metadata(&real).map_err(|e| e.to_string())?.file_type();
    let previews = |d: Option<&Path>| d.and_then(Path::file_name).is_some_and(|n| n == PREVIEWS);
    if kind.is_dir() && previews(Some(&folder)) {
        std::fs::remove_dir_all(real)
    } else if kind.is_file() && (is_render_scrap(name) || previews(folder.parent())) {
        std::fs::remove_file(real)
    } else {
        return Err(refused());
    }
    .map_err(|e| e.to_string())
}

#[tauri::command(async)]
pub fn remove_scrap<R: Runtime>(app: AppHandle<R>, path: std::path::PathBuf) -> Result<(), String> {
    if !app.fs_scope().is_allowed(&path) {
        return Err("outside the folders Tomada was given".into());
    }
    remove(&path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deletes_the_apps_own_files_and_nothing_else() {
        let dir = std::env::temp_dir().join(format!("tomada-scraps-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for f in ["cut.toma", "media/a.mp4", "exports/cut.mp4", "exports/.cut.mp4.12-3.tmp", "exports/.cut.mp4.12-3.side.tmp", "exports/.cut.mp4.tmp", ".tomada-preview/old/p.mp4", ".tomada-preview/new/p.mp4", ".tomada-preview/new/q.mp4"] {
            let p = dir.join(f);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, b"x").unwrap();
        }
        for mine in ["exports/.cut.mp4.12-3.tmp", "exports/.cut.mp4.12-3.side.tmp", ".tomada-preview/old", ".tomada-preview/new/p.mp4"] {
            remove(&dir.join(mine)).unwrap();
            assert!(!dir.join(mine).exists(), "{mine}");
        }
        for users in ["cut.toma", "media", "media/a.mp4", "exports/cut.mp4", "exports/.cut.mp4.tmp", ".tomada-preview", ".tomada-preview/new/../../cut.toma"] {
            assert!(remove(&dir.join(users)).is_err(), "{users}");
            assert!(dir.join(users).exists(), "{users}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
