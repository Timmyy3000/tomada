//! What only a Mac needs, in one place: its menu bar, the project Finder hands over, the environment of the user's
//! shell, what the system says of its disks, and the floating preview as a panel.

use std::ffi::{CStr, CString, OsStr, OsString};
use std::io::Read;
use std::os::unix::ffi::{OsStrExt, OsStringExt};
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;
use tauri::menu::{Menu, MenuEvent, MenuItem, SubmenuBuilder};
use tauri::{AppHandle, LogicalPosition, LogicalSize, Manager, PhysicalPosition, PhysicalSize, Wry};

/// The menu bar. What the page does itself has the page's own keys; the rest is the system's.
pub fn menu(app: &AppHandle) -> tauri::Result<Menu<Wry>> {
    let item = |id: &str, text: &str, keys: &str| MenuItem::with_id(app, id, text, true, Some(keys));
    let name = app.package_info().name.clone();
    let own = SubmenuBuilder::new(app, &name)
        .about(None)
        .separator()
        .item(&item("settings", "Settings…", "Cmd+,")?)
        .separator()
        .services()
        .separator()
        .hide()
        .hide_others()
        .show_all()
        .separator()
        // Not the system's own Quit: that ends the app without asking the page to save what is typed.
        .item(&item("quit", &format!("Quit {name}"), "Cmd+Q")?)
        .build()?;
    let file = SubmenuBuilder::new(app, "File")
        .item(&item("new", "New Project", "Cmd+N")?)
        .item(&item("open", "Open Project…", "Cmd+O")?)
        .separator()
        .close_window()
        .build()?;
    let edit = SubmenuBuilder::new(app, "Edit")
        .item(&item("undo", "Undo", "Cmd+Z")?)
        .item(&item("redo", "Redo", "Cmd+Shift+Z")?)
        .separator()
        .cut()
        .copy()
        .paste()
        .select_all()
        .build()?;
    let window = SubmenuBuilder::new(app, "Window").minimize().maximize().separator().fullscreen().build()?;
    let help = SubmenuBuilder::new(app, "Help")
        .item(&MenuItem::with_id(app, "report", "Report a Problem…", true, None::<&str>)?)
        .item(&MenuItem::with_id(app, "log", "Show Log", true, None::<&str>)?)
        .build()?;
    Menu::with_items(app, &[&own, &file, &edit, &window, &help])
}

/// The page hears a key first, and a menu item only when the page left the key alone. So each item does what its key does
/// in the page: Undo and Redo the writing in a text field, else the edit.
pub fn chosen(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        "report" => return open(&[report(&app.package_info().version.to_string()).as_str()]),
        "log" => {
            let Ok(dir) = app.path().app_log_dir() else { return };
            return open(&["-R".as_ref(), dir.join("tomada.log").as_os_str()]);
        }
        _ => {}
    }
    let Some(window) = app.get_webview_window("main") else { return };
    let (key, shift, typing) = match event.id().as_ref() {
        "quit" => {
            let _ = window.close();
            return;
        }
        "settings" => (",", false, ""),
        "new" => ("n", false, ""),
        "open" => ("o", false, ""),
        "undo" => ("z", false, "undo"),
        "redo" => ("z", true, "redo"),
        _ => return,
    };
    let _ = window.eval(format!(
        "(() => {{
            const at = document.activeElement;
            if ('{typing}' && at && (at.isContentEditable || /^(INPUT|TEXTAREA)$/.test(at.tagName))) return document.execCommand('{typing}');
            document.body.dispatchEvent(new KeyboardEvent('keydown', {{ key: '{key}', metaKey: true, shiftKey: {shift}, bubbles: true, cancelable: true }}));
        }})()"
    ));
}

fn open<S: AsRef<OsStr>>(args: &[S]) {
    if Command::new("/usr/bin/open").args(args).spawn().is_err() {
        crate::log::note("the system's open didn't start");
    }
}

/// The version of macOS and the model of this Mac, such as "macOS 27.0.1, Mac14,2, Apple M2".
pub fn about() -> String {
    let said = Command::new("/usr/sbin/sysctl").args(["-n", "kern.osproductversion", "hw.model", "machdep.cpu.brand_string"]).output();
    let said = said.map(|o| String::from_utf8_lossy(&o.stdout).trim().replace('\n', ", ")).unwrap_or_default();
    format!("macOS {said}")
}

/// Our form for a bug on GitHub, with what we always have to ask filled in. Nothing is sent before the person sends it.
fn report(version: &str) -> String {
    let environment = format!("Tomada {version} for Mac\n{}\n\nThe log helps a lot: in Tomada, choose Help > Show Log and drag tomada.log in here.", about());
    let fields = [("template", "bug_report.yml"), ("environment", environment.as_str())];
    tauri::Url::parse_with_params("https://github.com/Timmyy3000/tomada/issues/new", fields).map_or_else(|_| "https://github.com/Timmyy3000/tomada/issues".into(), String::from)
}

/// The floating preview's class: a panel takes keys only if its class says so.
fn panel_class() -> &'static objc2::runtime::AnyClass {
    use objc2::runtime::{AnyClass, AnyObject, Bool, ClassBuilder, Sel};
    use objc2::{class, sel};
    extern "C-unwind" fn yes(_: &AnyObject, _: Sel) -> Bool {
        Bool::YES
    }
    static CLASS: OnceLock<&'static AnyClass> = OnceLock::new();
    CLASS.get_or_init(|| {
        let mut class = ClassBuilder::new(c"TomadaPreviewPanel", class!(NSPanel)).expect("a name nobody has");
        // SAFETY: the method takes nothing and answers a BOOL, as AppKit has it.
        unsafe { class.add_method(sel!(canBecomeKeyWindow), yes as extern "C-unwind" fn(_, _) -> _) };
        class.register()
    })
}

/// The class its window was made with, while it is a panel.
static WAS: Mutex<Option<&'static objc2::runtime::AnyClass>> = Mutex::new(None);
const NON_ACTIVATING: usize = 1 << 7;

/// Makes the floating preview a panel. An ordinary window stays away from the space of a program that is full screen,
/// whatever it asks for; a panel that leaves the program in front as it is comes along. Its corners are round.
pub fn as_panel(window: &tauri::WebviewWindow) -> tauri::Result<()> {
    use objc2::{class, ffi::object_setClass, msg_send, runtime::AnyObject};
    const ON_EVERY_SPACE: usize = 1;
    const BESIDE_FULL_SCREEN: usize = 1 << 8;
    let own = window.clone();
    window.run_on_main_thread(move || {
        let Ok(it) = own.ns_window() else { return };
        let it = it as *mut AnyObject;
        // SAFETY: on the main thread, with a window that is open. NSPanel is an NSWindow without fields of its own to set
        // up, and what is asked of it are properties of either.
        unsafe {
            let was = object_setClass(it, panel_class());
            *WAS.lock().unwrap_or_else(|e| e.into_inner()) = was.as_ref();
            let style: usize = msg_send![it, styleMask];
            let _: () = msg_send![it, setStyleMask: style | NON_ACTIVATING];
            let _: () = msg_send![it, setHidesOnDeactivate: false];
            let _: () = msg_send![it, setCollectionBehavior: ON_EVERY_SPACE | BESIDE_FULL_SCREEN];
            let clear: *mut AnyObject = msg_send![class!(NSColor), clearColor];
            let _: () = msg_send![it, setOpaque: false];
            let _: () = msg_send![it, setBackgroundColor: clear];
        }
        shape(&own, false);
    })
}

/// Its own window again, before it closes: the library that made it takes down what it made, and nothing else.
pub fn as_window(window: &tauri::WebviewWindow) {
    use objc2::{ffi::object_setClass, msg_send, runtime::AnyObject};
    let own = window.clone();
    let _ = window.run_on_main_thread(move || {
        let Some(was) = WAS.lock().unwrap_or_else(|e| e.into_inner()).take() else { return };
        let Ok(it) = own.ns_window() else { return };
        let it = it as *mut AnyObject;
        // SAFETY: on the main thread, with a window that is still open, and the class it had.
        unsafe {
            let style: usize = msg_send![it, styleMask];
            let _: () = msg_send![it, setStyleMask: style & !NON_ACTIVATING];
            object_setClass(it, was);
        }
    });
}

/// Tells the page when the pointer comes to the floating preview and when it goes. The system tells a page only while its
/// window has the keys, and this one is looked at from another program. Ends with the window.
pub fn watch_pointer(app: &AppHandle, label: &'static str) {
    use tauri::Emitter;
    let app = app.clone();
    std::thread::spawn(move || {
        let mut was = false;
        while let Some(window) = app.get_webview_window(label) {
            let there = (|| {
                let (p, at, size) = (app.cursor_position().ok()?, window.outer_position().ok()?, window.outer_size().ok()?);
                let within = |v: f64, from: i32, long: u32| v >= f64::from(from) && v < f64::from(from) + f64::from(long);
                Some(within(p.x, at.x, size.width) && within(p.y, at.y, size.height))
            })()
            .unwrap_or(false);
            if there != was {
                let _ = app.emit_to("main", "tomada://preview-pointed", there);
                was = there;
            }
            std::thread::sleep(Duration::from_millis(120));
        }
    });
}

/// Over the whole screen, the menu bar too, or as the small window it is.
pub fn shape(window: &tauri::WebviewWindow, full: bool) {
    use objc2::{msg_send, runtime::AnyObject};
    // The system's own levels: over the menu bar, and over other programs' windows.
    let level: isize = if full { 25 } else { 5 };
    let round: f64 = if full { 0.0 } else { 14.0 };
    let own = window.clone();
    let _ = window.run_on_main_thread(move || {
        let Ok(it) = own.ns_window() else { return };
        let it = it as *mut AnyObject;
        // SAFETY: as above.
        unsafe {
            let _: () = msg_send![it, setLevel: level];
            let view: *mut AnyObject = msg_send![it, contentView];
            let _: () = msg_send![view, setWantsLayer: true];
            let layer: *mut AnyObject = msg_send![view, layer];
            let _: () = msg_send![layer, setCornerRadius: round];
            let _: () = msg_send![layer, setMasksToBounds: true];
        }
    });
}

/// A project Finder asked for before the app was set up.
static EARLY: Mutex<Option<String>> = Mutex::new(None);

/// Finder opened files with the app: by a double click, on its icon, or with `open`.
pub fn opened(app: &AppHandle, urls: &[tauri::Url]) {
    let Some(path) = urls.iter().filter_map(|u| u.to_file_path().ok()).find_map(|p| p.to_str().map(str::to_owned)) else { return };
    if app.try_state::<crate::projects::Projects>().is_none() {
        *EARLY.lock().unwrap_or_else(|e| e.into_inner()) = Some(path);
        return;
    }
    crate::preview::show_editor(app.clone());
    // As a program started with it: the first word is the program's own name.
    crate::projects::opened_from_system(app, &[String::new(), path], None);
}

/// Call once the projects are there.
pub fn opened_early(app: &AppHandle) {
    let early = EARLY.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(path) = early {
        crate::projects::opened_from_system(app, &[String::new(), path], None);
    }
}

type Env = Vec<(OsString, OsString)>;

/// How long the user's shell may take to start.
const SHELL_TIME: Duration = Duration::from_secs(5);
const BEGINS: &[u8] = b"TOMADA-ENVIRONMENT-BEGINS\n";

/// The app's environment as a terminal would have it. An app that Finder starts gets a bare one: no Homebrew, no npm, no
/// `~/.local/bin`, so neither Claude nor Codex would be found, nor a gateway or certificate set for them in a profile.
/// So the user's own shell is asked, once. Whatever comes of it, the usual folders are on PATH afterwards.
pub fn with_shell(own: &[(OsString, OsString)]) -> Env {
    static WHOLE: OnceLock<Env> = OnceLock::new();
    WHOLE
        .get_or_init(|| {
            let has = |k: &str| own.iter().any(|(name, _)| name == k);
            // Started from a terminal: it is whole already.
            let said = if has("TERM") { None } else { ask_shell() };
            if said.is_none() && !has("TERM") {
                crate::log::note("the shell didn't say its environment");
            }
            let env = with_usual_folders(over(own, said.unwrap_or_default()));
            for agent in ["claude", "codex"] {
                crate::log::note(&format!("{agent}: {}", if on_path(&env, agent) { "found" } else { "not found" }));
            }
            env
        })
        .clone()
}

fn ask_shell() -> Option<Env> {
    let shell = std::env::var_os("SHELL").filter(|s| !s.is_empty()).unwrap_or_else(|| "/bin/zsh".into());
    // Interactive and a login shell: people set PATH in either's file.
    let mut child = Command::new(shell)
        .args(["-i", "-l", "-c", "echo TOMADA-ENVIRONMENT-BEGINS; exec /usr/bin/env -0"])
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut out = child.stdout.take()?;
    let (done, wait) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut said = Vec::new();
        let _ = out.read_to_end(&mut said);
        let _ = done.send(said);
    });
    let said = wait.recv_timeout(SHELL_TIME).ok();
    let _ = child.kill();
    let _ = child.wait();
    read(&said?)
}

/// What `env -0` wrote after the mark; a profile can print words of its own before it.
fn read(said: &[u8]) -> Option<Env> {
    let from = said.windows(BEGINS.len()).position(|w| w == BEGINS)? + BEGINS.len();
    let env: Env = said[from..]
        .split(|b| *b == 0)
        .filter_map(|pair| {
            let at = pair.iter().position(|b| *b == b'=').filter(|at| *at > 0)?;
            Some((OsString::from_vec(pair[..at].to_vec()), OsString::from_vec(pair[at + 1..].to_vec())))
        })
        // The shell's own state.
        .filter(|(name, _)| !["_", "SHLVL", "PWD", "OLDPWD"].iter().any(|own| name == own))
        .collect();
    (!env.is_empty()).then_some(env)
}

/// `more` over `own`.
fn over(own: &[(OsString, OsString)], more: Env) -> Env {
    own.iter().filter(|(name, _)| !more.iter().any(|(m, _)| m == name)).cloned().chain(more.iter().cloned()).collect()
}

fn on_path(env: &[(OsString, OsString)], program: &str) -> bool {
    env.iter().filter(|(name, _)| name == "PATH").any(|(_, path)| std::env::split_paths(path).any(|dir| dir.join(program).is_file()))
}

/// Where Homebrew and the installers of Claude Code and Codex put programs, after everything PATH has.
fn with_usual_folders(mut env: Env) -> Env {
    let home = env.iter().find(|(name, _)| name == "HOME").map(|(_, home)| Path::new(home).join(".local/bin"));
    let usual = home.into_iter().chain(["/opt/homebrew/bin".into(), "/usr/local/bin".into()]);
    let path = env.iter().find(|(name, _)| name == "PATH").map(|(_, p)| p.clone()).unwrap_or_default();
    let mut folders: Vec<_> = std::env::split_paths(&path).filter(|p| !p.as_os_str().is_empty()).collect();
    for folder in usual {
        if !folders.contains(&folder) {
            folders.push(folder);
        }
    }
    if let Ok(path) = std::env::join_paths(folders) {
        env.retain(|(name, _)| name != "PATH");
        env.push(("PATH".into(), path));
    }
    env
}

/// Whether a path lies on another computer: by the system's own list of its disks, without looking at any of them.
pub fn on_network(path: &Path) -> bool {
    let size = std::mem::size_of::<libc::statfs>();
    // SAFETY: with no room given, the call only counts.
    let count = unsafe { libc::getfsstat(std::ptr::null_mut(), 0, libc::MNT_NOWAIT) }.max(0) as usize + 8;
    let mut mounts: Vec<libc::statfs> = Vec::with_capacity(count);
    // SAFETY: there is room for `count` of them, and the call says how many it wrote.
    unsafe {
        let wrote = libc::getfsstat(mounts.as_mut_ptr(), (count * size) as libc::c_int, libc::MNT_NOWAIT);
        mounts.set_len((wrote.max(0) as usize).min(count));
    }
    // Names here are the same in capitals or not.
    let lower = |p: &OsStr| p.as_bytes().to_ascii_lowercase();
    let path = lower(path.as_os_str());
    mounts
        .iter()
        .map(|m| {
            // SAFETY: the system ends the name with a zero, within the array.
            let name = unsafe { CStr::from_ptr(m.f_mntonname.as_ptr()) };
            (lower(OsStr::from_bytes(name.to_bytes())), m.f_flags & libc::MNT_LOCAL as u32 != 0)
        })
        .filter(|(at, _)| Path::new(OsStr::from_bytes(&path)).starts_with(OsStr::from_bytes(at)))
        .max_by_key(|(at, _)| at.len())
        .is_some_and(|(_, local)| !local)
}

/// Free bytes for this user on the disk that holds `dir`.
pub fn free_space(dir: &Path) -> Result<u64, String> {
    let name = CString::new(dir.as_os_str().as_bytes()).map_err(|e| e.to_string())?;
    // SAFETY: plain numbers, for which zero is a value; `name` ends with a zero and outlives the call.
    let mut said: libc::statvfs = unsafe { std::mem::zeroed() };
    if unsafe { libc::statvfs(name.as_ptr(), &mut said) } != 0 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    Ok(said.f_bavail as u64 * said.f_frsize as u64)
}

/// A window, or the part of a screen that windows may use: in points, from the main screen's top left.
#[derive(Clone, Copy, PartialEq, Debug)]
struct Frame {
    x: f64,
    y: f64,
    width: f64,
    height: f64,
}

impl Frame {
    /// How much of it lies in another.
    fn within(&self, other: &Frame) -> f64 {
        let along = |a: f64, b: f64, c: f64, d: f64| ((a + b).min(c + d) - a.max(c)).max(0.0);
        along(self.x, self.width, other.x, other.width) * along(self.y, self.height, other.y, other.height)
    }
}

/// The window's top left corner with its red, yellow and green buttons (tauri.macos.conf.json).
const BUTTONS: (f64, f64) = (80.0, 48.0);

/// Where a window belongs that is larger than its screen or whose buttons are out of sight. None: it is fine where the
/// person put it. `areas`: what each screen has free, the main screen's first.
fn fitted(window: Frame, areas: &[Frame]) -> Option<Frame> {
    let screen = areas.iter().fold(areas.first()?, |best, a| if window.within(a) > window.within(best) { a } else { best });
    let buttons = Frame { width: BUTTONS.0, height: BUTTONS.1, ..window };
    let seen = areas.iter().any(|a| buttons.within(a) >= BUTTONS.0 * BUTTONS.1 - 1.0);
    // Half a point is only how a screen's scale was rounded.
    if seen && window.width <= screen.width + 0.5 && window.height <= screen.height + 0.5 {
        return None;
    }
    let (width, height) = (window.width.min(screen.width), window.height.min(screen.height));
    let x = window.x.clamp(screen.x, screen.x + (screen.width - width));
    let y = window.y.clamp(screen.y, screen.y + (screen.height - height));
    Some(Frame { x, y, width, height })
}

/// Fits the window to its screen, where it has to be. Call it on the main thread.
fn fit(app: &AppHandle) {
    let Some(window) = app.get_webview_window("main") else { return };
    if window.is_fullscreen().unwrap_or(false) || window.is_minimized().unwrap_or(false) {
        return;
    }
    // Each screen has a scale of its own, so in points: only those lie side by side.
    let frame = |at: PhysicalPosition<i32>, size: PhysicalSize<u32>, scale: f64| {
        let (at, size) = (at.to_logical::<f64>(scale), size.to_logical::<f64>(scale));
        Frame { x: at.x, y: at.y, width: size.width, height: size.height }
    };
    let (Ok(at), Ok(size), Ok(scale), Ok(screens)) = (window.outer_position(), window.outer_size(), window.scale_factor(), window.available_monitors()) else { return };
    let areas: Vec<Frame> = screens.iter().map(|s| frame(s.work_area().position, s.work_area().size, s.scale_factor())).collect();
    let Some(to) = fitted(frame(at, size, scale), &areas) else { return };
    // The usual least size would hold it larger than such a screen.
    let least = app.config().app.windows.first().map_or((0.0, 0.0), |w| (w.min_width.unwrap_or(0.0), w.min_height.unwrap_or(0.0)));
    let _ = window.set_min_size(Some(LogicalSize::new(least.0.min(to.width), least.1.min(to.height))));
    let _ = window.set_size(LogicalSize::new(to.width, to.height));
    let _ = window.set_position(LogicalPosition::new(to.x, to.y));
    crate::log::note("the window was fitted to the screen");
}

static SCREENS: OnceLock<AppHandle> = OnceLock::new();

/// Fits the window now and whenever a screen comes, goes or changes its size.
pub fn keep_on_screen(app: &AppHandle) {
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGDisplayRegisterReconfigurationCallback(call: extern "C" fn(u32, u32, *mut std::ffi::c_void), with: *mut std::ffi::c_void) -> i32;
    }
    extern "C" fn changed(_: u32, flags: u32, _: *mut std::ffi::c_void) {
        const BEGINS: u32 = 1;
        let Some(app) = SCREENS.get().filter(|_| flags & BEGINS == 0) else { return };
        // The system moves windows itself first.
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(1));
            let _ = app.run_on_main_thread(move || fit(app));
        });
    }
    fit(app);
    if SCREENS.set(app.clone()).is_ok() {
        // SAFETY: the function lives as long as the program, and is given nothing.
        unsafe { CGDisplayRegisterReconfigurationCallback(changed, std::ptr::null_mut()) };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn env(pairs: &[(&str, &str)]) -> Env {
        pairs.iter().map(|(k, v)| (k.into(), v.into())).collect()
    }

    #[test]
    fn reads_the_shells_environment_after_what_a_profile_prints() {
        let said = b"Welcome!\nTOMADA-ENVIRONMENT-BEGINS\nPATH=/opt/homebrew/bin:/usr/bin\0KEY=a=b\nc\0SHLVL=2\0_=/usr/bin/env\0";
        assert_eq!(read(said).unwrap(), env(&[("PATH", "/opt/homebrew/bin:/usr/bin"), ("KEY", "a=b\nc")]));
        assert!(read(b"no such command").is_none());
    }

    #[test]
    fn the_shell_wins_and_the_usual_folders_come_last() {
        let whole = with_usual_folders(over(&env(&[("PATH", "/usr/bin"), ("HOME", "/Users/me"), ("KEPT", "1")]), env(&[("PATH", "/usr/local/bin:/usr/bin")])));
        let get = |k: &str| whole.iter().filter(|(name, _)| name == k).map(|(_, v)| v.to_str().unwrap()).collect::<Vec<_>>();
        assert_eq!(get("PATH"), ["/usr/local/bin:/usr/bin:/Users/me/.local/bin:/opt/homebrew/bin"]);
        assert_eq!(get("KEPT"), ["1"]);
    }

    #[test]
    fn a_report_says_what_we_ask_for_and_names_no_one() {
        let url = report("0.4.0");
        let said = tauri::Url::parse(&url).unwrap().query_pairs().find(|(k, _)| k == "environment").unwrap().1.into_owned();
        assert!(said.starts_with("Tomada 0.4.0 for Mac\nmacOS 1") || said.starts_with("Tomada 0.4.0 for Mac\nmacOS 2"), "{said}");
        assert!(!said.contains(&std::env::var("USER").unwrap_or_else(|_| "nobody".into())));
    }

    #[test]
    fn a_window_fits_its_screen_with_its_buttons_in_sight() {
        let f = |x: f64, y: f64, width: f64, height: f64| Frame { x, y, width, height };
        let small = f(0.0, 30.0, 1024.0, 650.0);
        let large = f(0.0, 30.0, 1920.0, 970.0);
        // As it opened on a small screen: over the left edge.
        assert_eq!(fitted(f(-208.0, 30.0, 1440.0, 900.0), &[small]), Some(small));
        // Moved by the person, half off the right or under the Dock, it stays there.
        assert_eq!(fitted(f(240.0, 90.0, 1440.0, 900.0), &[large]), None);
        assert_eq!(fitted(f(1500.0, 600.0, 1200.0, 800.0), &[large]), None);
        // The second screen, left of the main one, is taken away: back on the one that is left, as large as it was.
        let second = f(-1600.0, 0.0, 1600.0, 870.0);
        let there = f(-1500.0, 40.0, 1200.0, 800.0);
        assert_eq!(fitted(there, &[large, second]), None);
        assert_eq!(fitted(there, &[large]), Some(f(0.0, 40.0, 1200.0, 800.0)));
        // Across two screens it goes by the one that shows most of it.
        assert_eq!(fitted(f(-1550.0, -200.0, 1700.0, 800.0), &[large, second]), Some(f(-1600.0, 0.0, 1600.0, 800.0)));
        // What was fitted is left alone, and without a screen nothing happens.
        assert_eq!(fitted(small, &[small]), None);
        assert_eq!(fitted(there, &[]), None);
    }

    #[test]
    fn asks_the_real_shell() {
        let said = ask_shell().expect("a shell that says its environment");
        assert!(said.iter().any(|(name, _)| name == "PATH"));
    }

    #[test]
    fn this_computers_own_disk_is_local_and_has_room() {
        assert!(!on_network(Path::new("/")));
        assert!(!on_network(&std::env::temp_dir()));
        assert!(!on_network(Path::new("/Volumes/no such disk/a.mp4")));
        assert!(free_space(&std::env::temp_dir()).unwrap() > 0);
        assert!(free_space(Path::new("/no such folder here")).is_err());
    }
}
