//! The folder the engine is started in. It is that of whoever started it, and
//! can hold files from anyone: nothing in it is loaded, started or read as
//! settings because of its name. Only what is asked for by its path is.
//!
//! Systems look in the current folder by themselves: Windows for libraries,
//! and everywhere a `PATH` can name it, by a relative or an empty entry. The
//! programs the engine starts look there for theirs. So [`leave`] comes before
//! anything else: the engine then works in the folder of its own program, and
//! so does all it starts.
//!
//! What a system loads before a program begins is out of reach here. On Windows
//! the linker sees to it (build.rs). On Linux an `LD_LIBRARY_PATH` with an empty
//! or relative entry names the current folder for those libraries.

use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::sync::mpsc::channel;
use std::time::{Duration, Instant};

use crate::media::PROGRAMS;

/// Variables that name a file or folder the engine uses. A relative one is meant from where the engine was started.
const NAMED: &[&str] = &["TOMADA_HOME", "TOMADA_MODELS", "APPDATA", "LOCALAPPDATA", "HOME", "XDG_CONFIG_HOME", "XDG_DATA_HOME", "TMPDIR", "TMP", "TEMP"];

/// The most time the start spends on finding out where the folders on `PATH` really are.
const PATIENCE: Duration = Duration::from_secs(1);

/// Where the engine was started, and as what.
pub struct Start {
    /// `None`: that folder is no longer there.
    began: Option<PathBuf>,
    /// The engine's own program, by its whole path.
    pub program: Option<PathBuf>,
}

/// Leave the folder the engine was started in. To be called first in `main`: before there is another thread, and
/// before any library is loaded. What was given relative to that folder has to be made whole with [`Start::whole`].
pub fn leave() -> Start {
    #[cfg(windows)]
    if let Err(e) = system_libraries_only() {
        stop(&format!("Windows did not limit where libraries are loaded from: {e}"));
    }
    let start = Start {
        began: std::env::current_dir().ok(),
        // Not every system gives a whole one.
        program: std::env::current_exe().and_then(std::path::absolute).ok(),
    };
    for name in NAMED.iter().chain(PROGRAMS) {
        let Some(value) = std::env::var_os(name).filter(|v| !v.is_empty()).map(PathBuf::from) else { continue };
        let by_name = PROGRAMS.contains(name) && value.components().count() == 1;
        if !by_name && !value.is_absolute() {
            match std::path::absolute(&value) {
                Ok(whole) => std::env::set_var(name, whole),
                Err(e) => stop(&format!("{name} is {}, and the folder that counts from cannot be told: {e}", value.display())),
            }
        }
    }
    // The helper that reads effect files and the guard start no program, and have the engine's own PATH.
    let helper = std::env::args_os().nth(1).is_some_and(|a| a == crate::effects::apart::FLAG || a == crate::together::FLAG);
    if let Some(path) = std::env::var_os("PATH").filter(|_| !helper) {
        match whole_entries(&path, start.began.as_deref()) {
            Some(kept) => std::env::set_var("PATH", kept),
            // An empty one would be the current folder again; without any, the system has its own.
            None => std::env::remove_var("PATH"),
        }
    }
    // One above it will do where the program's own folder cannot be entered, as with a very long path on Windows.
    let own = start.program.as_deref().and_then(Path::parent);
    let mut above = own.iter().flat_map(|dir| dir.ancestors()).filter(|dir| Some(*dir) == own || Some(*dir) != start.began.as_deref());
    if !above.any(|dir| std::env::set_current_dir(dir).is_ok()) {
        stop("the folder of the engine's own program cannot be entered");
    }
    start
}

fn stop(why: &str) -> ! {
    eprintln!("[tomada] {why}");
    std::process::exit(1);
}

impl Start {
    /// `path` as it was meant where the engine was started.
    pub fn whole(&self, path: &Path) -> std::io::Result<PathBuf> {
        let refused = |why: &str| Err(std::io::Error::new(std::io::ErrorKind::NotFound, format!("{}: {why}", path.display())));
        if path.is_absolute() {
            return std::path::absolute(path);
        }
        // `C:films` on Windows: that drive's own current folder, which nobody can tell any more.
        if matches!(path.components().next(), Some(Component::Prefix(_))) {
            return refused("give the whole path");
        }
        match &self.began {
            Some(began) => std::path::absolute(began.join(path)),
            None => refused("the folder the engine was started in is no longer there"),
        }
    }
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
    let kept: Vec<PathBuf> = std::env::split_paths(path).filter(|p| p.is_absolute()).map(|p| std::path::absolute(&p).unwrap_or(p)).filter(|p| !began.is_some_and(|b| same(p, b)) && !of_a_project(p)).collect();
    // Also behind a link: either can be spelled through one.
    let mut real = real_paths(began.into_iter().map(Path::to_path_buf).chain(kept.iter().cloned()));
    let real_began = began.and_then(|_| real.remove(0));
    let kept = kept.into_iter().zip(real).filter(|(_, real)| !real.as_deref().is_some_and(|r| real_began.as_deref().is_some_and(|b| same(r, b)) || of_a_project(r))).map(|(p, _)| p);
    std::env::join_paths(kept).ok().filter(|kept| !kept.is_empty())
}

/// These folders without the links on the way to them, in their order. `None`: not there, or not told within
/// [`PATIENCE`], as with a network drive that is away. The start does not wait for one of those.
fn real_paths(all: impl Iterator<Item = PathBuf>) -> Vec<Option<PathBuf>> {
    let until = Instant::now() + PATIENCE;
    let asked: Vec<_> = all
        .map(|p| {
            let (tell, told) = channel();
            // Each on its own, so that a slow one holds up none of the others.
            let _ = std::thread::Builder::new().stack_size(256 << 10).spawn(move || tell.send(std::fs::canonicalize(p).ok()));
            told
        })
        .collect();
    asked.into_iter().map(|told| told.recv_timeout(until.saturating_duration_since(Instant::now())).ok().flatten()).collect()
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
        let start = Start { began: Some(here.clone()), program: None };
        assert_eq!(start.whole(Path::new("films")).unwrap(), here.join("films"));
        assert_eq!(start.whole(Path::new(".")).unwrap(), here);
        let gone = Start { began: None, program: None };
        assert_eq!(gone.whole(&here).unwrap(), here);
        assert!(gone.whole(Path::new(".")).is_err());
        if cfg!(windows) {
            assert!(start.whole(Path::new("C:films")).is_err());
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_link_to_the_project_is_the_project() {
        let base = std::env::temp_dir().join(format!("tomada-links-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let (project, bin) = (base.join("project"), base.join("project/node_modules/.bin"));
        std::fs::create_dir_all(&bin).unwrap();
        let (a, b) = (base.join("a"), base.join("b"));
        std::os::unix::fs::symlink(&project, &a).unwrap();
        std::os::unix::fs::symlink(&bin, &b).unwrap();
        let path = std::env::join_paths([&a, &b, &base]).unwrap();
        for began in [&project, &a] {
            assert_eq!(whole_entries(&path, Some(began)), Some(base.clone().into()));
        }
        assert_eq!(whole_entries(&project.clone().into(), Some(&a)), None);
        std::fs::remove_dir_all(&base).unwrap();
    }
}
