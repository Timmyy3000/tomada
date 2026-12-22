//! Tomada Dev (the `dev-app` feature): a second app beside the released one, started by `scripts/tomada-dev.ps1` with
//! `tauri.devapp.conf.json`. It keeps its own identity, session records and workspace, and shares none of the released
//! app's.

use std::path::{Path, PathBuf};

#[cfg(not(debug_assertions))]
compile_error!("the dev-app feature is for `tauri dev` only: a release must not contain Tomada Dev");

/// The name in tauri.devapp.conf.json. The web profile (settings, caches) is kept under it.
const IDENTIFIER: &str = "dev.tomada.desktop.dev";

/// Stops unless this build has its own identifier (or one under it, `<IDENTIFIER>.<name>`, for a further copy that tests
/// run beside the one in use), and gives this process and the engines and agents it starts a
/// per-user folder of its own (`TOMADA_HOME`, else they'd use the released app's).
pub fn separate(identifier: &str) {
    let copy = identifier.strip_prefix(IDENTIFIER).filter(|rest| rest.is_empty() || rest.starts_with('.'));
    let copy = copy.expect("Tomada Dev needs its own identity: start it with scripts/tomada-dev.ps1");
    let base = std::env::var_os(if cfg!(windows) { "APPDATA" } else { "HOME" }).filter(|v| !v.is_empty()).expect("no per-user folder");
    std::env::set_var("TOMADA_HOME", PathBuf::from(base).join(format!("Tomada Dev{copy}")));
}

/// The folder scripts/tomada-dev.ps1 was given. The web side reads the same variable (src/devApp.ts).
pub fn workspace() -> Result<PathBuf, String> {
    let dir = std::env::var_os("VITE_TOMADA_DEV_WORKSPACE").map(PathBuf::from).filter(|d| d.is_absolute());
    dir.ok_or_else(|| "Tomada Dev has no workspace: start it with scripts/tomada-dev.ps1".into())
}

/// A project Windows asked for while Dev was closed, in the shape of a program's arguments: `tauri dev` passes none on.
pub fn project_to_open() -> Vec<String> {
    std::iter::once(String::new()).chain(std::env::var("TOMADA_DEV_OPEN").ok()).collect()
}

/// Every project in the workspace, at any depth, as sorted paths from it with forward slashes.
#[tauri::command(async)]
pub fn dev_projects() -> Result<Vec<String>, String> {
    let root = workspace()?;
    let mut found = Vec::new();
    walk(&root, &root, &mut found);
    found.sort_by_key(|p| p.to_lowercase());
    Ok(found)
}

/// Skips hidden folders (render caches, .git), Python and Node package folders, and links, which could leave the
/// workspace or loop. A folder that can't be read is passed over.
fn walk(root: &Path, dir: &Path, found: &mut Vec<String>) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let (path, name) = (entry.path(), entry.file_name().to_string_lossy().to_lowercase());
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() && !name.starts_with('.') && !["node_modules", "venv", "__pycache__", "target"].contains(&name.as_str()) {
            walk(root, &path, found);
        } else if kind.is_file() && name.ends_with(".toma") {
            found.extend(path.strip_prefix(root).ok().and_then(Path::to_str).map(|p| p.replace('\\', "/")));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_projects_at_any_depth_but_not_in_caches() {
        let root = std::env::temp_dir().join(format!("tomada-dev-projects-{}", std::process::id()));
        for file in ["a.toma", "film/cut/b.TOMA", "film/notes.txt", "film/.tomada-cache/c.toma", "film/venv/d.toma"] {
            let path = root.join(file);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        }
        let mut found = Vec::new();
        walk(&root, &root, &mut found);
        found.sort();
        std::fs::remove_dir_all(&root).unwrap();
        assert_eq!(found, ["a.toma", "film/cut/b.TOMA"]);
    }
}
