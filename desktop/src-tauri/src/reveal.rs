//! Getting to a file the app wrote: show it in Explorer, or play an exported video. The webview names the path, so each
//! is checked here first: it must exist and really be inside the workspace. The path goes to Windows as it is, never
//! through a command line, so no character in a name can mean anything else. The one web page it opens is a release's.

use std::path::{Component, Path, PathBuf};

/// Where `path` really is, when that is inside `root` (not `root` itself). Links and ".." are followed first, on both.
fn inside(root: &Path, path: &str) -> Result<PathBuf, String> {
    let named = Path::new(path);
    if !named.is_absolute() {
        return Err("not an absolute path".into());
    }
    // "a.exe:b.mp4" names a stream inside a.exe. No file of ours has a colon in its name.
    if cfg!(windows) && named.components().any(|c| matches!(c, Component::Normal(n) if n.to_string_lossy().contains(':'))) {
        return Err("not a plain file path".into());
    }
    let root = root.canonicalize().map_err(|e| e.to_string())?;
    let real = named.canonicalize().map_err(|e| e.to_string())?;
    // By whole folder names: "Tomada Test" isn't inside "Tomada".
    if real == root || !real.starts_with(&root) {
        return Err("outside the workspace".into());
    }
    Ok(real)
}

/// `inside`, for an existing .mp4 file: by the name given and by where it really is.
fn video(root: &Path, path: &str) -> Result<PathBuf, String> {
    let is_mp4 = |p: &Path| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("mp4"));
    let real = inside(root, path)?;
    if !is_mp4(Path::new(path)) || !is_mp4(&real) || !real.is_file() {
        return Err("not an MP4 file".into());
    }
    Ok(real)
}

/// `check` against the workspace, else against the file's own folder when that is part of a project the user chose.
fn given(app: &tauri::AppHandle, path: &str, check: impl Fn(&Path) -> Result<PathBuf, String>) -> Result<PathBuf, String> {
    use tauri::Manager;
    check(&crate::workspace(app)?).or_else(|refused| {
        let real = Path::new(path).canonicalize().map_err(|e| e.to_string())?;
        if !app.state::<crate::projects::Projects>().holds(&real) {
            return Err(refused);
        }
        check(real.parent().ok_or(refused)?)
    })
}

/// Selects a file or folder of the workspace in the file manager. It is never opened or run.
#[tauri::command(async)]
pub fn reveal_path(app: tauri::AppHandle, path: String) -> Result<(), String> {
    os::select(&given(&app, &path, |root| inside(root, &path))?)
}

/// Plays an MP4 of the workspace in the user's default player.
#[tauri::command(async)]
pub fn play_video(app: tauri::AppHandle, path: String) -> Result<(), String> {
    os::open(&given(&app, &path, |root| video(root, &path))?)
}

/// The page of a release of Tomada. Only the three numbers of its version come from the webview.
pub fn release_page(version: &str) -> Result<String, String> {
    let parts: Vec<&str> = version.split('.').collect();
    let number = |p: &&str| (1..=5).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit());
    if parts.len() != 3 || !parts.iter().all(number) {
        return Err("not a version".into());
    }
    Ok(format!("https://github.com/Timmyy3000/tomada/releases/tag/v{version}"))
}

/// A page in the person's own browser. Never one the webview names.
pub fn browse(url: &str) -> Result<(), String> {
    os::browse(url)
}

/// Opens the page of a release in the person's own browser.
#[tauri::command(async)]
pub fn open_release_page(version: String) -> Result<(), String> {
    os::browse(&release_page(&version)?)
}

/// The installer of a release for this computer, as the release names it.
fn installer(version: &str) -> Result<String, String> {
    let page = release_page(version)?;
    let file = if cfg!(target_os = "macos") { "aarch64.dmg" } else { "x64-setup.exe" };
    Ok(format!("{}/Tomada_{version}_{file}", page.replacen("/releases/tag/", "/releases/download/", 1)))
}

/// Has the person's own browser download the installer of a release, for a Tomada that can't update itself.
#[tauri::command(async)]
pub fn open_download(version: String) -> Result<(), String> {
    os::browse(&installer(&version)?)
}

#[cfg(windows)]
mod os {
    use std::ffi::c_void;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::null;

    #[link(name = "shell32")]
    extern "system" {
        fn ILCreateFromPathW(path: *const u16) -> *mut c_void;
        fn ILFree(item: *const c_void);
        fn SHOpenFolderAndSelectItems(folder: *const c_void, count: u32, items: *const *const c_void, flags: u32) -> i32;
        fn ShellExecuteW(hwnd: *mut c_void, verb: *const u16, file: *const u16, args: *const u16, dir: *const u16, show: i32) -> isize;
    }
    #[link(name = "ole32")]
    extern "system" {
        fn CoInitializeEx(reserved: *const c_void, model: u32) -> i32;
        fn CoUninitialize();
    }

    /// For the shell, which doesn't take the \\?\ form canonicalize gives.
    fn wide(path: &Path) -> Vec<u16> {
        crate::sidecar::plain(path.to_path_buf()).as_os_str().encode_wide().chain([0]).collect()
    }

    /// Runs `f` on a thread of its own with COM set up as the shell wants it (single-threaded apartment).
    fn with_com(f: impl FnOnce() -> Result<(), String> + Send + 'static) -> Result<(), String> {
        const APARTMENT_THREADED: u32 = 0x2;
        const DISABLE_OLE1DDE: u32 = 0x4;
        std::thread::spawn(move || {
            // SAFETY: a new thread, so its apartment is ours to set up and, when that worked, to take down.
            let ready = unsafe { CoInitializeEx(null(), APARTMENT_THREADED | DISABLE_OLE1DDE) };
            if ready < 0 {
                return Err(format!("COM didn't start ({ready:#x})"));
            }
            let done = f();
            unsafe { CoUninitialize() };
            done
        })
        .join()
        .map_err(|_| "the shell call failed".to_string())?
    }

    pub fn select(path: &Path) -> Result<(), String> {
        let path = wide(path);
        with_com(move || {
            // SAFETY: `path` is nul-terminated and outlives the calls; the item is freed once, after its last use.
            // With no items given, the item itself is what gets selected, in its own folder.
            unsafe {
                let item = ILCreateFromPathW(path.as_ptr());
                if item.is_null() {
                    return Err("Explorer doesn't know that path".into());
                }
                let result = SHOpenFolderAndSelectItems(item, 0, null(), 0);
                ILFree(item);
                if result < 0 {
                    return Err(format!("Explorer couldn't show it ({result:#x})"));
                }
            }
            Ok(())
        })
    }

    pub fn open(path: &Path) -> Result<(), String> {
        run(wide(path))
    }

    /// A web page, by its address as it is.
    pub fn browse(url: &str) -> Result<(), String> {
        run(url.encode_utf16().chain([0]).collect())
    }

    fn run(what: Vec<u16>) -> Result<(), String> {
        const SHOW_NORMAL: i32 = 1;
        with_com(move || {
            let verb: Vec<u16> = "open\0".encode_utf16().collect();
            // SAFETY: both strings are nul-terminated and outlive the call; no arguments are passed. Over 32 is success.
            let result = unsafe { ShellExecuteW(std::ptr::null_mut(), verb.as_ptr(), what.as_ptr(), null(), null(), SHOW_NORMAL) };
            if result > 32 {
                Ok(())
            } else {
                Err(format!("Windows couldn't open it ({result})"))
            }
        })
    }

    /// Whether the shell finds the path, without showing anything (tests).
    #[cfg(test)]
    pub fn known(path: &Path) -> bool {
        let path = wide(path);
        unsafe {
            let item = ILCreateFromPathW(path.as_ptr());
            if !item.is_null() {
                ILFree(item);
            }
            !item.is_null()
        }
    }
}

#[cfg(not(windows))]
mod os {
    use std::path::Path;
    use std::process::Command;

    fn run(command: &mut Command) -> Result<(), String> {
        command.spawn().map(|_| ()).map_err(|e| e.to_string())
    }

    pub fn select(path: &Path) -> Result<(), String> {
        if cfg!(target_os = "macos") {
            return run(Command::new("/usr/bin/open").arg("-R").arg(path));
        }
        run(Command::new("xdg-open").arg(path.parent().unwrap_or(path)))
    }

    pub fn open(path: &Path) -> Result<(), String> {
        run(Command::new(if cfg!(target_os = "macos") { "/usr/bin/open" } else { "xdg-open" }).arg(path))
    }

    pub fn browse(url: &str) -> Result<(), String> {
        open(Path::new(url))
    }
}

#[cfg(test)]
mod tests {
    use super::{inside, installer, release_page, video};
    use std::fs;
    use std::path::{Path, PathBuf};

    /// A folder with a workspace in it, its neighbours, and files in each. Removed when it goes.
    struct Place(PathBuf);
    impl Place {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("tomada-reveal-{name}-{}", std::process::id()));
            for d in ["Tomada/exports/Copy", "Tomada Test", "Private"] {
                fs::create_dir_all(dir.join(d)).unwrap();
            }
            for f in ["Tomada/cut.toma", "Tomada/exports/cut.mp4", "Tomada Test/cut.mp4", "Private/film.mp4"] {
                fs::write(dir.join(f), b"x").unwrap();
            }
            Place(dir)
        }
        fn root(&self) -> PathBuf {
            self.0.join("Tomada")
        }
        fn at(&self, rel: &str) -> String {
            self.0.join(rel).to_str().unwrap().to_owned()
        }
    }
    impl Drop for Place {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A folder link anyone can make: a junction on Windows, which needs no rights, unlike a symlink.
    fn link_folder(target: &Path, link: &Path) {
        #[cfg(unix)]
        std::os::unix::fs::symlink(target, link).unwrap();
        #[cfg(windows)]
        assert!(std::process::Command::new("cmd").args(["/C", "mklink", "/J"]).arg(link).arg(target).output().unwrap().status.success());
    }

    #[test]
    fn files_and_folders_in_the_workspace_are_found() {
        let p = Place::new("found");
        for f in ["Tomada/cut.toma", "Tomada/exports/cut.mp4", "Tomada/exports/Copy", "Tomada/exports/../cut.toma"] {
            assert!(inside(&p.root(), &p.at(f)).is_ok(), "{f}");
        }
        assert!(video(&p.root(), &p.at("Tomada/exports/cut.mp4")).is_ok());
    }

    #[test]
    fn nothing_outside_the_workspace_is() {
        let p = Place::new("outside");
        for f in [
            "Private/film.mp4",
            "Tomada/../Private/film.mp4",
            "Tomada Test/cut.mp4", // only starts like the workspace
            "Tomada",           // the workspace itself: show_workspace does that
            "Tomada/gone.mp4",
        ] {
            assert!(inside(&p.root(), &p.at(f)).is_err(), "{f}");
            assert!(video(&p.root(), &p.at(f)).is_err(), "{f}");
        }
        for f in ["exports/cut.mp4", "", ".."] {
            assert!(inside(&p.root(), f).is_err(), "{f:?}");
        }
    }

    #[test]
    fn a_link_leading_out_is_judged_by_where_it_leads() {
        let p = Place::new("link");
        // Not "exports/out": mklink reads "/out" as an option.
        link_folder(&p.0.join("Private"), &p.root().join("exports").join("out"));
        link_folder(&p.root().join("exports"), &p.root().join("in"));
        assert!(Path::new(&p.at("Tomada/exports/out/film.mp4")).is_file(), "the link works");
        assert!(inside(&p.root(), &p.at("Tomada/exports/out/film.mp4")).is_err());
        assert!(video(&p.root(), &p.at("Tomada/exports/out/film.mp4")).is_err());
        assert!(inside(&p.root(), &p.at("Tomada/exports/out")).is_err());
        assert!(video(&p.root(), &p.at("Tomada/in/cut.mp4")).is_ok());
    }

    #[test]
    fn only_an_mp4_file_plays() {
        let p = Place::new("mp4");
        for f in ["run.exe", "run.mp4.exe", "page.html", "mp4", "UPPER.MP4"] {
            fs::write(p.root().join(f), b"x").unwrap();
        }
        fs::create_dir_all(p.root().join("folder.mp4")).unwrap();
        for f in ["run.exe", "run.mp4.exe", "page.html", "mp4", "folder.mp4", "cut.toma", "exports/Copy"] {
            assert!(video(&p.root(), &p.at(&format!("Tomada/{f}"))).is_err(), "{f}");
            assert!(inside(&p.root(), &p.at(&format!("Tomada/{f}"))).is_ok(), "{f} can still be shown");
        }
        assert!(video(&p.root(), &p.at("Tomada/UPPER.MP4")).is_ok());
        // A stream of another file, named to look like a video.
        #[cfg(windows)]
        {
            fs::write(p.at("Tomada/run.exe:clip.mp4"), b"x").unwrap();
            assert!(inside(&p.root(), &p.at("Tomada/run.exe:clip.mp4")).is_err());
            assert!(video(&p.root(), &p.at("Tomada/run.exe:clip.mp4")).is_err());
        }
    }

    #[test]
    fn only_the_page_of_a_release_opens() {
        assert_eq!(release_page("0.4.2").unwrap(), "https://github.com/Timmyy3000/tomada/releases/tag/v0.4.2");
        let file = if cfg!(target_os = "macos") { "Tomada_0.4.2_aarch64.dmg" } else { "Tomada_0.4.2_x64-setup.exe" };
        assert_eq!(installer("0.4.2").unwrap(), format!("https://github.com/Timmyy3000/tomada/releases/download/v0.4.2/{file}"));
        for v in ["", "0.4", "0.4.2.1", "v0.4.2", "0.4.2/../../x", "0.4.x", "0..2", "0.4.123456", "0.4.2 ", "file:///c:/x.exe", "\u{0660}.4.2"] {
            assert!(release_page(v).is_err(), "{v:?}");
            assert!(installer(v).is_err(), "{v:?}");
        }
    }

    #[test]
    fn a_name_can_hold_any_character() {
        let p = Place::new("names");
        for name in ["A & B, take 2.mp4", "100% (final)^ 'cut'.mp4", "; start calc.mp4", "Café 日本.mp4"] {
            let file = p.root().join("exports").join(name);
            fs::write(&file, b"x").unwrap();
            let real = video(&p.root(), file.to_str().unwrap()).unwrap();
            assert_eq!(real.file_name().unwrap(), name);
            #[cfg(windows)]
            assert!(super::os::known(&real), "the shell finds {name}");
        }
    }
}
