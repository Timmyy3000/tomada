//! Tomada native host. A thin shell around the web UI in `desktop/src`.
//!
//! The UI asks this side to start the local `tomada-mcp` engine and speaks MCP to
//! it over stdio (see `src/adapter/host` and `sidecar.rs`). Files,
//! dialogs and media playback also go through official plugins. The custom
//! commands report what the app shows to the session record (`session.rs`),
//! which agents' engines read; `outside.rs` lets the viewer play media outside a
//! project's folder once the user allows it; `scraps.rs` deletes the app's own leftovers; `projects.rs` holds the projects chosen elsewhere; `show_workspace` opens the workspace folder; `reveal.rs` shows a file of the workspace in Explorer or plays an exported video; and the sidecar
//! commands start, feed and stop the
//! engine and agent host (`sidecar.rs`): the webview has no shell permissions.
//! Permissions live in `capabilities/`.

#[cfg(feature = "dev-app")]
mod dev_app;
mod bring;
mod chat;
mod help;
mod live;
mod log;
#[cfg(target_os = "macos")]
mod mac;
mod outside;
mod preview;
mod projects;
mod reveal;
mod review;
mod scraps;
mod session;
mod sidecar;
#[cfg(windows)]
mod start;
mod update;
mod usage;
mod video;
mod watch;

use session::{Project, Session};
use std::sync::Arc;
use std::path::Path;
use tauri::{Manager, RunEvent, WindowEvent};

/// How long the window waits for what is typed and the edits under way to be saved before it closes anyway.
const CLOSING: std::time::Duration = std::time::Duration::from_secs(4);

/// Closing the window ends the engine, so the interface is asked first to save what is typed and to wait for its edits.
#[derive(Default)]
struct Closing(std::sync::atomic::AtomicBool);

impl Closing {
    /// Whether this close has to wait: the first one does, for the interface or until time is up. The next one closes.
    fn wait_first(&self, window: &tauri::Window) -> bool {
        use tauri::Emitter;
        if self.0.swap(true, std::sync::atomic::Ordering::SeqCst) || window.emit("tomada://closing", ()).is_err() {
            return false;
        }
        let window = window.clone();
        std::thread::spawn(move || {
            std::thread::sleep(CLOSING);
            let _ = window.close();
        });
        true
    }
}

/// The interface has nothing left to save: the window can close now.
#[tauri::command]
fn ready_to_close(window: tauri::Window, closing: tauri::State<'_, Closing>) -> Result<(), String> {
    if !closing.0.load(std::sync::atomic::Ordering::SeqCst) {
        return Err("the window isn't closing".into());
    }
    window.close().map_err(|e| e.to_string())
}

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
fn media_file(p: &Path) -> Result<std::path::PathBuf, String> {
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

/// The one workspace folder, Documents/Tomada. capabilities/default.json, tauri.conf.json's asset scope and
/// `src/adapter/host/host.ts` name it too; workspaceFolder.test.ts checks that they agree.
#[cfg(not(feature = "dev-app"))]
fn workspace<R: tauri::Runtime>(app: &tauri::AppHandle<R>) -> Result<std::path::PathBuf, String> {
    Ok(app.path().document_dir().map_err(|e| e.to_string())?.join("Tomada"))
}

#[cfg(feature = "dev-app")]
fn workspace<R: tauri::Runtime>(_: &tauri::AppHandle<R>) -> Result<std::path::PathBuf, String> {
    dev_app::workspace()
}

/// A file as the webview hears of it: its size, or only whether it is there.
#[derive(serde::Serialize)]
#[serde(untagged)]
enum OnDisk {
    Bytes(u64),
    There(bool),
}

/// Each file on disk. One in a folder the app wasn't given counts as there: never a false "missing".
#[tauri::command(async)]
fn files_on_disk(app: tauri::AppHandle, paths: Vec<std::path::PathBuf>) -> Vec<OnDisk> {
    use tauri_plugin_fs::FsExt;
    let scope = app.fs_scope();
    // A film's files are in a folder or two, and asking the scope takes far longer than looking at the disk: a folder
    // the app was given is asked about once, for all in it.
    let mut given = std::collections::HashMap::new();
    paths
        .iter()
        .map(|p| {
            let folder = p.parent().is_some_and(|d| *given.entry(d).or_insert_with(|| scope.is_allowed(d)));
            if !(folder || scope.is_allowed(p)) {
                return OnDisk::There(true);
            }
            p.metadata().map_or(OnDisk::There(false), |m| OnDisk::Bytes(m.len()))
        })
        .collect()
}

/// Free bytes for this user on the disk that holds `path`, a folder the app was given.
/// ponytail: Windows and Macs only; elsewhere null, and the preview folder is held to its fixed size alone.
#[tauri::command(async)]
fn free_space_at(app: tauri::AppHandle, path: std::path::PathBuf) -> Result<Option<u64>, String> {
    use tauri_plugin_fs::FsExt;
    if !app.fs_scope().is_allowed(&path) {
        return Err("outside the folders Tomada was given".into());
    }
    let dir = path;
    #[cfg(windows)]
    return free_space(&dir).map(Some);
    #[cfg(target_os = "macos")]
    return mac::free_space(&dir).map(Some);
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = dir;
        Ok(None)
    }
}

#[cfg(windows)]
fn free_space(dir: &Path) -> Result<u64, String> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    extern "system" {
        fn GetDiskFreeSpaceExW(dir: *const u16, available: *mut u64, total: *mut u64, free: *mut u64) -> i32;
    }
    let name: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0;
    // SAFETY: `name` is nul-terminated and outlives the call; the two results not wanted may be null.
    let ok = unsafe { GetDiskFreeSpaceExW(name.as_ptr(), &mut available, std::ptr::null_mut(), std::ptr::null_mut()) };
    if ok == 0 { Err(std::io::Error::last_os_error().to_string()) } else { Ok(available) }
}

/// Shows the workspace folder in the file manager. It takes no path: the webview can't have another folder opened.
#[tauri::command]
fn show_workspace(app: tauri::AppHandle) -> Result<(), String> {
    open_folder(&workspace(&app)?)
}

/// A folder of the app's own in the file manager.
fn open_folder(dir: &Path) -> Result<(), String> {
    #[cfg(windows)]
    let program = std::path::PathBuf::from(std::env::var_os("SystemRoot").ok_or("SystemRoot isn't set")?).join("explorer.exe");
    #[cfg(target_os = "macos")]
    let program = "/usr/bin/open";
    #[cfg(all(unix, not(target_os = "macos")))]
    let program = "xdg-open";
    std::process::Command::new(program).arg(dir).spawn().map(|_| ()).map_err(|e| e.to_string())
}

/// The commands above are the editor's: capabilities limit those of plugins by window, and an app's own answer any window
/// unless told. A page in any other window is told no.
fn for_the_editor<R: tauri::Runtime>(answer: impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static) -> impl Fn(tauri::ipc::Invoke<R>) -> bool + Send + Sync + 'static {
    move |invoke| {
        if invoke.message.webview_ref().label() == "main" {
            return answer(invoke);
        }
        invoke.resolver.reject("only the editor's window may ask");
        true
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
/// Tauri sets only the small window icon (WM_SETICON ICON_SMALL). Alt+Tab and the taskbar ask for the big one and found
/// none, so they fell back to a generic or scaled icon. Set Icon B there too, from the exe's own icon resource (the
/// multi-size icons/icon.ico tauri-build embeds), at 256 px: Windows scales it down to what each place shows.
#[cfg(windows)]
fn set_big_icon(window: &tauri::WebviewWindow) {
    use std::ffi::c_void;
    #[link(name = "user32")]
    extern "system" {
        fn LoadImageW(instance: *mut c_void, name: *const u16, kind: u32, cx: i32, cy: i32, flags: u32) -> *mut c_void;
        fn SendMessageW(hwnd: *mut c_void, msg: u32, wparam: usize, lparam: isize) -> isize;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn GetModuleHandleW(name: *const u16) -> *mut c_void;
    }
    const IMAGE_ICON: u32 = 1;
    const WM_SETICON: u32 = 0x0080;
    const ICON_BIG: usize = 1;
    let Ok(hwnd) = window.hwnd() else { return };
    // SAFETY: plain Win32 calls on this process's module and its own window; the resource id goes in the pointer's
    // low word (MAKEINTRESOURCEW). A failed load returns null and nothing is set.
    unsafe {
        let exe = GetModuleHandleW(std::ptr::null());
        let id = tauri::utils::platform::WINDOWS_APP_ICON_RESOURCE_ID as usize as *const u16;
        let icon = LoadImageW(exe, id, IMAGE_ICON, 256, 256, 0);
        if !icon.is_null() {
            SendMessageW(hwnd.0, WM_SETICON, ICON_BIG, icon as isize);
        }
    }
}

pub fn run() {
    // Every engine started from here is told since when the app runs: what may only be sent from the next start on waits
    // for the app's, however often an engine starts meanwhile (docs/telemetry.md).
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    std::env::set_var("TOMADA_APP_SINCE", since.to_string());
    let mut context: tauri::Context<tauri::Wry> = tauri::generate_context!();
    // Before anything reads the environment or opens a window.
    #[cfg(feature = "dev-app")]
    dev_app::separate(&context.config().identifier);
    #[cfg(windows)]
    if !start::free(&context.config().identifier) {
        return;
    }
    let video = video::Video::load(&context.config().identifier);
    for window in &mut context.config_mut().app.windows {
        window.additional_browser_args = Some(video.browser_arguments());
        // Made in `setup`, which says what a window its page asks for is.
        window.create = false;
    }
    let builder = tauri::Builder::default();
    #[cfg(target_os = "macos")]
    let builder = builder.activate_ignoring_other_apps(watch::Watch::of(&std::env::args().collect::<Vec<_>>()).is_none());
    #[cfg(target_os = "macos")]
    let builder = builder.menu(mac::menu).on_menu_event(mac::chosen);
    builder
        // First, so a second start hands over its project and ends before anything else is set up.
        .plugin(tauri_plugin_single_instance::init(|app, args, cwd| {
            // On a Mac this comes on a thread of its own, from the first moment. A panic here would end it for good.
            #[cfg(target_os = "macos")]
            while app.try_state::<projects::Projects>().is_none() {
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            match watch::Watch::of(&args) {
                None => preview::show_editor(app.clone()),
                // Its page is saving, and opens nothing any more.
                Some(watch) if app.state::<Closing>().0.load(std::sync::atomic::Ordering::SeqCst) => {
                    if let Some(s) = app.state::<Option<Arc<Session>>>().as_ref() {
                        let _ = s.answer(session::Answer { ask: watch.ask, shown: false, says: "Tomada was just closing. Try again in a moment.".into() });
                    }
                    return;
                }
                Some(_) => {}
            }
            projects::opened_from_system(app, &args, Some(Path::new(&cwd)));
        }))
        .plugin(video.tell_page())
        .manage(video)
        .plugin(tauri_plugin_shell::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        // No grant outlives the app: picked files are copied in at once, and `outside_media` runs again when a project
        // opens. (Builds before 0.1.0-alpha.1 saved theirs in .persisted-scope, an older workspace among them.)
        // Captures the sidecars' environment now, at startup.
        .manage(sidecar::Sidecars::new())
        .manage(outside::Listed::default())
        .manage(outside::Looks::default())
        .manage(usage::Meter::default())
        .manage(update::Updates::default())
        .setup(|app| {
            log::start(app.handle());
            // The folder this was started in is the project's after a double-click on one. Nothing started from here works
            // in it: a program can take its settings or parts of itself from the folder it is in.
            let started_in = std::env::current_dir().ok();
            if let Some(own) = std::env::current_exe().ok().as_deref().and_then(Path::parent) {
                let _ = std::env::set_current_dir(own);
            }
            // After an update the one that was open, not the one this app was once started with, which comes along too.
            let args = match app.path().app_config_dir().ok().and_then(|d| update::to_reopen(&d)) {
                Some(project) => vec![String::new(), project],
                None => std::env::args().collect::<Vec<_>>(),
            };
            let to_watch = watch::Watch::of(&args).is_some();
            if to_watch {
                app.state::<preview::Alone>().begins();
            }
            // Before the windows: while one is made, a second start can come in already and hand something over.
            // No per-user folder (no APPDATA/HOME): the app runs, agents just can't see it.
            let session = session::home().map(|h| Arc::new(Session::new(h, &app.package_info().version.to_string())));
            if let Some(s) = &session {
                s.prune(std::time::SystemTime::now());
                let _ = s.write();
                if let Err(e) = std::env::current_exe().and_then(|exe| s.set_app(&exe)) {
                    log::note(&format!("where the app is wasn't written down: {e}"));
                }
                let beat = Arc::clone(s);
                std::thread::spawn(move || loop {
                    std::thread::sleep(session::HEARTBEAT);
                    let _ = beat.write();
                });
            }
            app.manage(session);
            app.manage(projects::Projects::load(app.path().app_config_dir().ok()));
            app.manage(bring::Bringing::start(app.path().app_config_dir().ok()));
            for window in &app.config().app.windows {
                let window = &tauri::utils::config::WindowConfig { visible: !to_watch && window.visible, focus: !to_watch && window.focus, ..window.clone() };
                let handle = app.handle().clone();
                tauri::WebviewWindowBuilder::from_config(app, window)?.on_new_window(move |url, features| preview::asked_for(&handle, url, features)).build()?;
            }
            #[cfg(target_os = "macos")]
            log::note(&mac::about());
            #[cfg(feature = "dev-app")]
            projects::opened_from_system(app.handle(), &dev_app::project_to_open(), None);
            projects::opened_from_system(app.handle(), &args, started_in.as_deref());
            // Last, so that one the person has just opened from Finder is the one that opens.
            #[cfg(target_os = "macos")]
            mac::opened_early(app.handle());
            #[cfg(target_os = "macos")]
            mac::keep_on_screen(app.handle());
            // The sidecar gate reads the runtime fs scope, which holds only dialog-granted folders; the
            // capability's static default (Documents/Tomada, keep in sync) goes in it too.
            {
                use tauri_plugin_fs::FsExt;
                if let Ok(dir) = workspace(app.handle()) {
                    // Tomada Dev's configuration grants no folder of its own, for playback either.
                    #[cfg(feature = "dev-app")]
                    let _ = app.asset_protocol_scope().allow_directory(&dir, true);
                    let _ = app.fs_scope().allow_directory(dir, true);
                }
            }
            if to_watch {
                preview::or_the_editor(app.handle());
            }
            #[cfg(windows)]
            if let Some(window) = app.get_webview_window("main") {
                set_big_icon(&window);
                log::watch_browser(&window);
            }
            Ok(())
        })
        .manage(Closing::default())
        .manage(preview::Alone::default())
        .manage(preview::Quiet::default())
        .manage(preview::Before::default())
        .on_window_event(|window, event| {
            // What follows is the editor's window: the floating preview has nothing to save, and takes no files.
            if window.label() != "main" {
                #[cfg(target_os = "macos")]
                if let WindowEvent::CloseRequested { .. } = event {
                    preview::closing(window.app_handle());
                }
                if let WindowEvent::Destroyed = event {
                    preview::gone(window.app_handle());
                }
                return;
            }
            if let WindowEvent::Destroyed = event {
                preview::close(window.app_handle());
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                if preview::stays(window.app_handle()) || window.state::<Closing>().wait_first(window) {
                    api.prevent_close();
                }
            }
            // Heard here, not from the webview: dropping a project is what lets the app open it.
            if let WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = event {
                projects::dropped(window.app_handle(), paths);
            }
            // Back from sleep or another app: a fresh record at once, not at the next beat.
            if let WindowEvent::Focused(true) = event {
                if let Some(s) = window.state::<Option<Arc<Session>>>().as_ref() {
                    let _ = s.write();
                }
            }
        })
        .invoke_handler(for_the_editor(tauri::generate_handler![
            session_projects,
            session_roots,
            files_on_disk,
            ready_to_close,
            preview::show_editor,
            preview::watch_answer,
            preview::preview_place,
            preview::place_preview,
            preview::preview_full,
            outside::outside_media,
            outside::answer_outside_media,
            scraps::remove_scrap,
            show_workspace,
            free_space_at,
            log::log_note,
            log::open_log_folder,
            video::video_setting,
            video::set_video_setting,
            projects::pick_project,
            bring::pick_projects,
            bring::look_at_project,
            bring::allow_footage,
            bring::projects_done,
            projects::open_chosen_project,
            projects::look_at_chosen_project,
            projects::project_files,
            projects::recent_projects,
            projects::forget_project,
            projects::restore_project,
            projects::take_opened_project,
            projects::project_rooted,
            projects::root_project,
            projects::new_projects_folder,
            projects::pick_new_projects_folder,
            projects::pick_project_folder,
            projects::use_for_new_projects,
            projects::folder_problem,
            projects::reset_new_projects_folder,
            #[cfg(feature = "dev-app")]
            dev_app::dev_projects,
            review::review_look,
            review::review_write,
            review::review_picture,
            reveal::reveal_path,
            reveal::play_video,
            reveal::open_release_page,
            reveal::open_download,
            sidecar::sidecar_start,
            sidecar::sidecar_write,
            sidecar::sidecar_kill,
            live::live_open,
            live::live_release,
            update::update_possible,
            update::update_download,
            update::update_stop,
            update::update_install,
            usage::usage,
            usage::usage_done,
            chat::chat_program,
            help::open_page
        ]))
        .build(context)
        .expect("error while running Tomada")
        .run(|app, event| {
            #[cfg(target_os = "macos")]
            if let RunEvent::Opened { urls } = &event {
                mac::opened(app, urls);
            }
            // Its icon in the Dock is clicked.
            #[cfg(target_os = "macos")]
            if let RunEvent::Reopen { .. } = event {
                preview::show_editor(app.clone());
            }
            if let RunEvent::Exit = event {
                if let Some(s) = app.state::<Option<Arc<Session>>>().as_ref() {
                    s.remove();
                }
                app.state::<sidecar::Sidecars>().kill_all();
                let _ = app.state::<bring::Bringing>().done(None);
                log::note("Tomada closed");
            }
        });
}

#[cfg(test)]
mod tests {
    use super::media_file;

    #[tauri::command]
    fn secret() -> &'static str {
        "told"
    }

    #[test]
    fn the_apps_commands_answer_only_the_editors_window() {
        let app = tauri::test::mock_builder().invoke_handler(super::for_the_editor(tauri::generate_handler![secret])).build(tauri::test::mock_context(tauri::test::noop_assets())).unwrap();
        let ask = |label: &str| {
            let window = tauri::WebviewWindowBuilder::new(&app, label, Default::default()).build().unwrap();
            let request = tauri::webview::InvokeRequest {
                cmd: "secret".into(),
                callback: tauri::ipc::CallbackFn(0),
                error: tauri::ipc::CallbackFn(1),
                url: if cfg!(windows) { "http://tauri.localhost" } else { "tauri://localhost" }.parse().unwrap(),
                body: Default::default(),
                headers: Default::default(),
                invoke_key: tauri::test::INVOKE_KEY.into(),
            };
            tauri::test::get_ipc_response(&window, request).map(|b| b.deserialize::<String>().unwrap())
        };
        assert_eq!(ask("main").unwrap(), "told");
        assert_eq!(ask("preview").unwrap_err(), "only the editor's window may ask");
    }

    /// The app's own pictures lie in .tomada-preview. Elsewhere than on Windows a scope leaves such names out unless told.
    #[cfg(target_os = "macos")]
    #[test]
    fn the_page_may_read_the_preview_folder() {
        let conf: serde_json::Value = serde_json::from_str(include_str!("../tauri.macos.conf.json")).unwrap();
        let base: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let scope = &conf["app"]["security"]["assetProtocol"]["scope"];
        assert_eq!(scope["allow"], base["app"]["security"]["assetProtocol"]["scope"]);
        assert_eq!((&scope["requireLiteralLeadingDot"], &conf["plugins"]["fs"]["requireLiteralLeadingDot"]), (&false.into(), &false.into()));
    }

    #[cfg(windows)]
    #[test]
    fn reads_the_disks_free_space() {
        assert!(super::free_space(&std::env::temp_dir()).unwrap() > 0);
        assert!(super::free_space(std::path::Path::new(r"C:\no such folder here")).is_err());
    }

    #[test]
    fn allows_only_existing_media_files() {
        let dir = std::env::temp_dir().join(format!("tomada-allow-media-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("folder.mp4")).unwrap();
        std::fs::write(dir.join("clip.MP4"), b"x").unwrap();
        std::fs::write(dir.join("notes.txt"), b"x").unwrap();
        assert!(media_file(&dir.join("clip.MP4")).is_ok());
        assert!(media_file(&dir.join("notes.txt")).is_err());
        assert!(media_file(&dir.join("missing.mp4")).is_err());
        assert!(media_file(&dir.join("folder.mp4")).is_err());
        assert!(media_file(std::path::Path::new("clip.mp4")).is_err());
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
            assert!(media_file(&dir.join("bad.mp4")).is_err());
            link(dir.join("clip.mp4"), dir.join("good.mp4")).unwrap();
            assert!(media_file(&dir.join("good.mp4")).is_ok());
        } else {
            assert!(cfg!(windows), "symlinks always work on unix");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
