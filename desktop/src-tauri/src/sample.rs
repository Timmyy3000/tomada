//! The sample film, for people who want to try Tomada before they have a film of their own. It comes with the app
//! (desktop/sample) and is put in the person's Tomada folder the first time they ask for it, as a project like any other.

use std::fs;
use std::path::{Path, PathBuf};

const NAME: &str = "Paper boat";

macro_rules! film {
    ($($file:literal),+ $(,)?) => { &[$(($file, include_bytes!(concat!("../../sample/Paper boat/", $file)))),+] };
}
const FILES: &[(&str, &[u8])] = film!["Paper boat.toma", "media/harbour.mp4", "media/boat.mp4", "media/lighthouse.mp4", "media/evening.mp4", "media/guitar and waves.m4a", "About this film.txt"];

/// Its project in `folder`: the one there is, with whatever the person did to it, or a new one.
fn put(folder: &Path) -> std::io::Result<PathBuf> {
    let project = format!("{NAME}.toma");
    for n in 1.. {
        let at = folder.join(if n == 1 { NAME.into() } else { format!("{NAME} {n}") });
        if at.join(&project).is_file() {
            return Ok(at.join(project));
        }
        // Something else of that name is there: left alone.
        if at.symlink_metadata().is_ok() {
            continue;
        }
        // Whole or not at all: under its name only once everything is written.
        let part = folder.join(format!(".{NAME}.{}.tmp", std::process::id()));
        let _ = fs::remove_dir_all(&part);
        fs::create_dir_all(part.join("media"))?;
        for (file, bytes) in FILES {
            fs::write(part.join(file), bytes)?;
        }
        if let Err(e) = fs::rename(&part, &at) {
            let _ = fs::remove_dir_all(&part);
            return Err(e);
        }
        return Ok(at.join(project));
    }
    unreachable!()
}

/// Puts the sample film where the person's films are, unless it is there, and says where its project is.
#[tauri::command(async)]
pub fn sample_film(app: tauri::AppHandle) -> Result<String, String> {
    let project = put(&crate::workspace(&app)?).map_err(|e| format!("The sample film couldn’t be written. {e}"))?;
    project.into_os_string().into_string().map_err(|_| "Its folder has a name Tomada can’t read.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_put_there_once_and_whole_and_takes_nothing_s_place() {
        let dir = std::env::temp_dir().join(format!("tomada-sample-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(dir.join(NAME)).unwrap();
        fs::write(dir.join(NAME).join("mine.txt"), "mine").unwrap();
        let project = put(&dir).unwrap();
        assert_eq!(project, dir.join("Paper boat 2").join("Paper boat.toma"));
        for (file, bytes) in FILES {
            assert_eq!(fs::read(project.parent().unwrap().join(file)).unwrap(), *bytes, "{file}");
        }
        // Changed since: it is the person's now.
        fs::write(&project, "changed").unwrap();
        assert_eq!(put(&dir).unwrap(), project);
        assert_eq!(fs::read(&project).unwrap(), b"changed");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
        fs::remove_dir_all(dir).unwrap();
    }
}
