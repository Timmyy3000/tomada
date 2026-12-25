//! The folder the engine is started in. It is that of whoever started it, and
//! can hold files from anyone: nothing in it is loaded, started or read as
//! settings because of its name. Only what is asked for by its path is.
//!
//! Systems look in the current folder by themselves: Windows for libraries,
//! and everywhere a `PATH` can name it, by a relative or an empty entry. The
//! programs the engine starts look there for theirs. So [`leave`] comes before
//! anything else: the engine then works in the folder of its own program, and
//! so does all it starts.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

use crate::media::PROGRAMS;

/// Variables that name a file or folder the engine uses. A relative one is meant from where the engine was started.
const NAMED: &[&str] = &["TOMADA_HOME", "TOMADA_MODELS", "APPDATA", "LOCALAPPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "TMPDIR", "TMP", "TEMP"];

/// Leave the folder the engine was started in, and return it. To be called first in `main`: before there is another
/// thread, and before any library is loaded. What was given relative to it has to be made whole with [`from`].
pub fn leave() -> Option<PathBuf> {
    #[cfg(windows)]
    if let Err(e) = system_libraries_only() {
        eprintln!("[tomada] Windows did not limit where libraries are loaded from: {e}");
        std::process::exit(1);
    }
    let began = std::env::current_dir().ok();
    for name in NAMED.iter().chain(PROGRAMS) {
        let Some(value) = std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from) else { continue };
        let by_name = PROGRAMS.contains(name) && value.components().count() == 1;
        if !by_name && !value.is_absolute() {
            std::env::set_var(name, from(began.as_deref(), &value));
        }
    }
    if let Some(path) = std::env::var_os("PATH") {
        match whole_entries(&path, began.as_deref()) {
            Some(kept) => std::env::set_var("PATH", kept),
            // An empty one would be the current folder again; without any, the system has its own.
            None => std::env::remove_var("PATH"),
        }
    }
    if let Some(own) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
        if let Err(e) = std::env::set_current_dir(own) {
            eprintln!("[tomada] cannot work in {}: {e}", own.display());
            std::process::exit(1);
        }
    }
    began
}

/// `path` as it was meant in the folder `began`.
pub fn from(began: Option<&Path>, path: &Path) -> PathBuf {
    let whole = began.map_or_else(|| path.to_path_buf(), |b| b.join(path));
    std::path::absolute(&whole).unwrap_or(whole)
}

/// The entries of a `PATH` in which programs may be looked for: whole ones, but neither the folder `began` nor a
/// `node_modules/.bin`. npm and its like put that of the project they are used in before all others, as a whole path.
/// `None`: there are none.
fn whole_entries(path: &OsString, began: Option<&Path>) -> Option<OsString> {
    let same = |a: &Path, b: &Path| match cfg!(windows) {
        true => a.to_string_lossy().trim_end_matches(['\\', '/']).eq_ignore_ascii_case(b.to_string_lossy().trim_end_matches(['\\', '/'])),
        false => a == b,
    };
    let of_a_project = |p: &Path| {
        let mut ends = p.components().rev().filter(|c| *c != Component::CurDir);
        let mut next = |name: &str| ends.next().is_some_and(|c| c.as_os_str().eq_ignore_ascii_case(name));
        next(".bin") && next("node_modules")
    };
    let kept = std::env::split_paths(path).filter(|p| p.is_absolute()).filter(|p| {
        let p = std::path::absolute(p).unwrap_or_else(|_| p.clone());
        !began.is_some_and(|b| same(&p, b)) && !of_a_project(&p)
    });
    std::env::join_paths(kept).ok().filter(|kept| !kept.is_empty())
}

/// Have Windows look for libraries in the engine's own folder and in its own, and nowhere else: not in the current
/// folder and not on `PATH`. One that is loaded by its whole path still is. The second call is for the programs the
/// engine starts, which take that over from it.
#[cfg(windows)]
fn system_libraries_only() -> std::io::Result<()> {
    use windows_sys::Win32::System::LibraryLoader::{SetDefaultDllDirectories, SetDllDirectoryW, LOAD_LIBRARY_SEARCH_APPLICATION_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32};
    let none = [0u16];
    // SAFETY: flags, and a string that ends in zero and outlives the call.
    let done = unsafe { SetDefaultDllDirectories(LOAD_LIBRARY_SEARCH_APPLICATION_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32) != 0 && SetDllDirectoryW(none.as_ptr()) != 0 };
    if done { Ok(()) } else { Err(std::io::Error::last_os_error()) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn programs_are_looked_for_in_whole_folders_that_are_not_the_project_s() {
        let base = if cfg!(windows) { "C:\\" } else { "/" };
        let at = |p: &str| PathBuf::from(format!("{base}{p}"));
        let project = at("work");
        let all = [PathBuf::from("."), at("tools"), PathBuf::new(), project.clone(), PathBuf::from("bin"), at("work/node_modules/.bin"), at("other/node_modules/.bin/"), at("work/tools"), at("node_modules")];
        let path = std::env::join_paths(&all).unwrap();
        let kept: Vec<PathBuf> = std::env::split_paths(&whole_entries(&path, Some(&project)).unwrap()).collect();
        assert_eq!(kept, [at("tools"), at("work/tools"), at("node_modules")]);
        assert_eq!(whole_entries(&".".into(), None), None);
        assert_eq!(whole_entries(&"".into(), None), None);
        if cfg!(windows) {
            // A drive's own folder, the drive's top, and the same folder in other letters.
            assert_eq!(whole_entries(&"C:tools;\\tools;c:\\WORK\\".into(), Some(&project)), None);
        }
    }

    #[test]
    fn what_is_relative_is_meant_from_where_the_engine_was_started() {
        let here = std::env::current_dir().unwrap();
        assert_eq!(from(Some(&here), Path::new("films")), here.join("films"));
        assert_eq!(from(Some(&here), Path::new(".")), here);
        assert_eq!(from(Some(Path::new("elsewhere")), &here), here);
    }
}
