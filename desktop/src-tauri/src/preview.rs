//! The floating preview's window: small, without a frame, over all others. The editor's page asks for it with
//! `window.open` and draws in it itself (src/features/preview), so it runs no script of its own, has no capability, and
//! the app's commands don't answer it (lib.rs, `for_the_editor`).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst};
use tauri::webview::{NewWindowFeatures, NewWindowResponse};
use tauri::{AppHandle, Manager, PhysicalPosition, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const LABEL: &str = "preview";
/// Between it and the edges of the screen, where it first stands.
const MARGIN: f64 = 24.0;

/// The editor was closed and the floating preview is left. Its page goes on, unseen: it plays the film and draws here.
#[derive(Default)]
pub struct Alone(AtomicBool);

impl Alone {
    /// From the start, with a film to watch (watch.rs).
    pub fn begins(&self) {
        self.0.store(true, SeqCst);
    }
}

/// How many films agents asked for and wait to hear of. A preview that opens meanwhile leaves the keyboard where the
/// person is typing.
#[derive(Default)]
pub struct Quiet(AtomicUsize);

/// A film is to be watched. Whether the editor is out of sight.
pub fn asked_quietly(app: &AppHandle) -> bool {
    app.state::<Quiet>().0.fetch_add(1, SeqCst);
    app.state::<Alone>().0.load(SeqCst)
}

/// How long the floating preview may take to come when it is all there is to see.
const COMES: std::time::Duration = std::time::Duration::from_secs(30);

/// Started with no editor's window: when no preview comes either, that window does, and says why. Else Tomada would run unseen.
pub fn or_the_editor(app: &AppHandle) {
    let app = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(COMES);
        if app.state::<Alone>().0.load(SeqCst) && app.get_webview_window(LABEL).is_none() {
            crate::log::note("floating preview: it didn't come, so the editor does");
            show(&app, false);
        }
    });
}

/// The page's word on a film to watch, for the command that asked (watch.rs).
#[tauri::command]
pub fn watch_answer(app: AppHandle, session: tauri::State<'_, Option<std::sync::Arc<crate::session::Session>>>, answer: crate::session::Answer) -> Result<(), String> {
    let _ = app.state::<Quiet>().0.fetch_update(SeqCst, SeqCst, |n| n.checked_sub(1));
    session.as_ref().map_or(Ok(()), |s| s.answer(answer).map_err(|e| e.to_string()))
}

/// The person closes the editor. True when the floating preview stays: then the editor is only hidden. Its web view too,
/// or the page would go on drawing.
pub fn stays(app: &AppHandle) -> bool {
    let (Some(editor), Some(small)) = (app.get_webview_window("main"), app.get_webview_window(LABEL)) else { return false };
    if app.state::<Alone>().0.swap(true, SeqCst) {
        return false;
    }
    let _ = small.set_skip_taskbar(false);
    let _ = editor.hide();
    let _ = editor.as_ref().hide();
    true
}

/// The floating preview is about to close.
#[cfg(target_os = "macos")]
pub fn closing(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        crate::mac::as_window(&window);
    }
}

/// The floating preview is gone. Left alone, it was all there was of Tomada: the editor closes as it always does.
pub fn gone(app: &AppHandle) {
    if app.state::<Alone>().0.load(SeqCst) {
        if let Some(editor) = app.get_webview_window("main") {
            let _ = editor.close();
        }
    }
}

/// The editor in front, wherever it was.
#[tauri::command]
pub fn show_editor(app: AppHandle) {
    show(&app, true);
}

/// `front`: with the keyboard too.
fn show(app: &AppHandle, front: bool) {
    let Some(editor) = app.get_webview_window("main") else { return };
    if app.state::<Alone>().0.swap(false, SeqCst) {
        let _ = editor.as_ref().show();
        if let Some(small) = app.get_webview_window(LABEL) {
            let _ = small.set_skip_taskbar(true);
        }
    }
    let _ = editor.show();
    if front {
        let _ = editor.unminimize();
        let _ = editor.set_focus();
    }
}

/// Where it is on the screen: x, y, width and height in the screen's pixels.
#[tauri::command]
pub fn preview_place(app: AppHandle) -> Result<(i32, i32, u32, u32), String> {
    let window = app.get_webview_window(LABEL).ok_or("there is no preview")?;
    let (at, size) = window.outer_position().and_then(|at| Ok((at, window.outer_size()?))).map_err(|e| e.to_string())?;
    Ok((at.x, at.y, size.width, size.height))
}

/// Move and size it at once.
#[tauri::command]
pub fn place_preview(app: AppHandle, x: i32, y: i32, width: u32, height: u32) -> Result<(), String> {
    let window = app.get_webview_window(LABEL).ok_or("there is no preview")?;
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{SetWindowPos, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER};
        let hwnd = window.hwnd().map_err(|e| e.to_string())?;
        // SAFETY: a plain call on this process's own window. In one step: moved and then sized, its far edge would tremble.
        unsafe { SetWindowPos(hwnd, None, x, y, width as i32, height as i32, SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOZORDER) }.map_err(|e| e.to_string())
    }
    #[cfg(not(windows))]
    window.set_size(tauri::PhysicalSize::new(width, height)).and_then(|()| window.set_position(PhysicalPosition::new(x, y))).map_err(|e| e.to_string())
}

/// Where it was before it filled the screen.
#[derive(Default)]
pub struct Before(#[cfg(target_os = "macos")] std::sync::Mutex<Option<(PhysicalPosition<i32>, tauri::PhysicalSize<u32>)>>);

/// Over the whole screen, or as it was.
#[tauri::command]
pub fn preview_full(app: AppHandle, on: bool) -> Result<(), String> {
    let window = app.get_webview_window(LABEL).ok_or("there is no preview")?;
    #[cfg(not(target_os = "macos"))]
    return window.set_fullscreen(on).map_err(|e| e.to_string());
    // The system's full screen is a space of its own, which a panel can't have: it covers the screen instead.
    #[cfg(target_os = "macos")]
    {
        let state = app.state::<Before>();
        let mut before = state.0.lock().unwrap_or_else(|e| e.into_inner());
        let to = if on {
            let screen = window.current_monitor().map_err(|e| e.to_string())?.ok_or("no screen")?;
            let now = window.outer_position().and_then(|at| Ok((at, window.outer_size()?))).map_err(|e| e.to_string())?;
            before.get_or_insert(now);
            Some((*screen.position(), *screen.size()))
        } else {
            before.take()
        };
        let Some((at, size)) = to else { return Ok(()) };
        crate::mac::shape(&window, on);
        window.set_size(size).and_then(|()| window.set_position(at)).map_err(|e| e.to_string())
    }
}

/// The one page a window may be opened for, of the app itself.
fn is_ours(url: &Url, editor: &Url) -> bool {
    url.path() == "/preview.html" && url.scheme() == editor.scheme() && url.host_str() == editor.host_str() && url.port() == editor.port()
}

/// The editor's page asks for a window. Only the floating preview's is made, and only one.
pub fn asked_for(app: &AppHandle, url: Url, features: NewWindowFeatures) -> NewWindowResponse<tauri::Wry> {
    let Some(editor) = app.get_webview_window("main") else { return NewWindowResponse::Deny };
    if !editor.url().is_ok_and(|at| is_ours(&url, &at)) || app.get_webview_window(LABEL).is_some() {
        return NewWindowResponse::Deny;
    }
    match open(app, &editor, features) {
        Ok(window) => NewWindowResponse::Create { window },
        Err(e) => {
            crate::log::note(&format!("floating preview: no window: {e}"));
            NewWindowResponse::Deny
        }
    }
}

fn open(app: &AppHandle, editor: &WebviewWindow, features: NewWindowFeatures) -> tauri::Result<WebviewWindow> {
    let alone = || app.state::<Alone>().0.load(SeqCst);
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External("about:blank".parse().expect("a fixed address")))
        // Both share the browser's processes, which takes the same arguments.
        .additional_browser_args(&app.state::<crate::video::Video>().browser_arguments())
        .window_features(features)
        .title("Tomada preview")
        .decorations(false)
        // Its page sizes it, by its edges and in the film's shape (src/features/preview/grab.ts).
        .resizable(false)
        .always_on_top(true)
        // The editor stands for both there, until this is all that is left.
        .skip_taskbar(!alone())
        .focused(app.state::<Quiet>().0.load(SeqCst) == 0)
        // A click on its place there would hide the one window there is.
        .minimizable(false)
        .shadow(false)
        .on_document_title_changed(|window, title| {
            let _ = window.set_title(&title);
        });
    // Its corners are round: what is beside them is seen through.
    #[cfg(windows)]
    let window = window.transparent(true);
    // Its buttons act at the first click, whichever program is in front.
    #[cfg(target_os = "macos")]
    let window = window.accept_first_mouse(true);
    let window = window.build()?;
    #[cfg(target_os = "macos")]
    {
        crate::mac::as_panel(&window)?;
        crate::mac::watch_pointer(app, LABEL);
    }
    if let Some(screen) = editor.current_monitor()? {
        let (area, size, margin) = (screen.work_area(), window.outer_size()?, (MARGIN * screen.scale_factor()) as i32);
        window.set_position(PhysicalPosition::new(area.position.x + area.size.width as i32 - size.width as i32 - margin, area.position.y + area.size.height as i32 - size.height as i32 - margin))?;
    }
    // Its web view was awake until now, to make its page ready in a window nobody sees.
    // Asked anew: while the window was made, a double click can have brought the editor back.
    if alone() {
        let _ = editor.as_ref().hide();
    } else {
        let _ = window.set_skip_taskbar(true);
    }
    Ok(window)
}

/// The editor is gone, and with it the page that draws here.
pub fn close(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
        #[cfg(target_os = "macos")]
        crate::mac::as_window(&window);
        let _ = window.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_opens_only_for_the_apps_own_preview_page() {
        let ours = |url: &str, editor: &str| is_ours(&url.parse().unwrap(), &editor.parse().unwrap());
        assert!(ours("http://tauri.localhost/preview.html", "http://tauri.localhost/"));
        assert!(ours("tauri://localhost/preview.html", "tauri://localhost/index.html"));
        assert!(ours("http://127.0.0.1:5173/preview.html", "http://127.0.0.1:5173/"));
        for other in ["http://tauri.localhost/", "http://tauri.localhost/other/preview.html", "https://tauri.localhost/preview.html", "http://example.com/preview.html", "http://tauri.localhost:81/preview.html", "about:blank"] {
            assert!(!ours(other, "http://tauri.localhost/"), "{other}");
        }
    }
}
