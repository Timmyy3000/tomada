//! The floating preview's window: small, without a frame, over all others. The editor's page asks for it with
//! `window.open` and draws in it itself (src/features/preview), so it runs no script of its own, has no capability, and
//! the app's commands don't answer it (lib.rs, `for_the_editor`).

use tauri::webview::{NewWindowFeatures, NewWindowResponse};
use tauri::{AppHandle, LogicalSize, Manager, PhysicalPosition, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

const LABEL: &str = "preview";
/// Between it and the edges of the screen, where it first stands.
const MARGIN: f64 = 24.0;
const LEAST: LogicalSize<f64> = LogicalSize::new(240.0, 135.0);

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
    let window = WebviewWindowBuilder::new(app, LABEL, WebviewUrl::External("about:blank".parse().expect("a fixed address")))
        // Both share the browser's processes, which takes the same arguments.
        .additional_browser_args(&app.state::<crate::video::Video>().browser_arguments())
        .window_features(features)
        .title("Tomada preview")
        .min_inner_size(LEAST.width, LEAST.height)
        .decorations(false)
        .always_on_top(true)
        .shadow(false);
    // Its corners are round: what is beside them is seen through.
    #[cfg(windows)]
    let window = window.transparent(true);
    let window = window.build()?;
    if let Some(screen) = editor.current_monitor()? {
        let (area, size, margin) = (screen.work_area(), window.outer_size()?, (MARGIN * screen.scale_factor()) as i32);
        window.set_position(PhysicalPosition::new(area.position.x + area.size.width as i32 - size.width as i32 - margin, area.position.y + area.size.height as i32 - size.height as i32 - margin))?;
    }
    Ok(window)
}

/// The editor is gone, and with it the page that draws here.
pub fn close(app: &AppHandle) {
    if let Some(window) = app.get_webview_window(LABEL) {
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
