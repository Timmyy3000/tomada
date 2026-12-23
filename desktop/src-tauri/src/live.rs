//! The live preview's memory (docs/live-preview.md of the engine): frames the engine draws reach the page through
//! memory the two share. Only this side can make it and hand it to both. Where it can't, the engine serves the same
//! frames over a local connection, and the page is told so.

use crate::sidecar::{home_folder, os_folders, work_folder, Sidecars};
use serde_json::Value;
use std::path::Path;
use tauri::{State, WebviewWindow};
use tauri_plugin_fs::FsExt;

/// More than the page's ring ever takes (src/live/frames.ts, MOST_BYTES).
const MOST_BYTES: u64 = 64 << 20;

/// A live engine, and the number of its `open` line.
type Opening = (u32, i64);

/// `line` as the engine gets it: an `open` in the folder `root`, with the memory if there is some. What the webview says
/// of either in the line itself never counts.
fn opening(line: &str, root: &str, shared: Option<(u64, u64)>) -> Result<String, String> {
    let mut open: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
    let said = open.as_object_mut().filter(|o| o.get("do").and_then(Value::as_str) == Some("open")).ok_or("not an open line")?;
    said.remove("shared");
    said.insert("root".into(), root.into());
    if let Some((handle, bytes)) = shared {
        said.insert("shared".into(), serde_json::json!({ "handle": handle, "bytes": bytes }));
    }
    Ok(open.to_string())
}

/// `line` as the webview may send it by itself: a place in the project that is open, or that it is left. Never an `open`,
/// which names a folder. What is passed on is written anew from what was read, so the engine can't read it another way.
pub fn within(line: &str) -> Result<String, String> {
    let said: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
    match said.get("do").and_then(Value::as_str) {
        Some("show" | "play" | "at" | "rest" | "close") => Ok(said.to_string()),
        _ => Err("not a line for a live engine".into()),
    }
}

/// Send the live engine `id` the `open` line, with `bytes` of memory it shares with this page. The page gets the memory
/// in a `sharedbufferreceived` event whose data is `{"live": <the line's id>}`. False when there is none: the engine's
/// answer then names a local connection. The engine may come from a project in another folder: it works in `folder` from
/// here on, which is checked as when one is started.
#[tauri::command(async)]
pub fn live_open(window: WebviewWindow, sidecars: State<'_, Sidecars>, id: u32, folder: String, line: String, bytes: u64) -> Result<bool, String> {
    let scope = window.fs_scope();
    work_folder(Path::new(&folder), home_folder().as_deref(), &os_folders(), &|p| scope.is_allowed(p))?;
    opening(&line, &folder, None)?;
    let request = serde_json::from_str::<Value>(&line).ok().and_then(|v| v["id"].as_i64()).ok_or("an open line needs an id")?;
    let pid = sidecars.live_pid(id).ok_or("no such live engine runs")?;
    let shared = if bytes == 0 || bytes > MOST_BYTES { None } else { share(&window, (id, request), pid, bytes) };
    eprintln!("[tomada] live preview: frames through {}", if shared.is_some() { "shared memory" } else { "a local connection" });
    sidecars.write(id, &opening(&line, &folder, shared.map(|handle| (handle, bytes)))?)?;
    Ok(shared.is_some())
}

#[cfg(not(windows))]
fn share(_: &WebviewWindow, _: Opening, _: u32, _: u64) -> Option<u64> {
    None
}

/// The page no longer reads the memory it got for the line `request` of the engine `id`: this side's hold on it ends too.
/// Memory made since, for another line or engine, stays.
#[tauri::command(async)]
pub fn live_release(window: WebviewWindow, id: u32, request: i64) {
    #[cfg(windows)]
    let _ = window.with_webview(move |_| com::release((id, request)));
    #[cfg(not(windows))]
    let _ = (window, id, request);
}

/// Make the memory, post it to the page, and give the process `pid` a handle of its own to it: that handle's number.
/// WebView2 is only to be called on the window's thread.
#[cfg(windows)]
fn share(window: &WebviewWindow, opening: Opening, pid: u32, bytes: u64) -> Option<u64> {
    let (done, wait) = std::sync::mpsc::channel();
    window
        .with_webview(move |page| {
            // SAFETY: on the window's thread, with the objects of a page that is open.
            let made = unsafe { com::share(&page.controller(), &page.environment(), opening, pid, bytes) };
            let _ = done.send(made.map_err(|e| eprintln!("[tomada] live preview: no shared memory, using a local connection: {e}")).ok());
        })
        .ok()?;
    wait.recv_timeout(std::time::Duration::from_secs(5)).ok().flatten()
}

#[cfg(windows)]
mod com {
    use std::cell::RefCell;
    use webview2_com::Microsoft::Web::WebView2::Win32::{
        ICoreWebView2Controller, ICoreWebView2Environment, ICoreWebView2Environment12, ICoreWebView2SharedBuffer, ICoreWebView2_17, COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_WRITE,
    };
    use windows::core::{Interface, Result, HSTRING};
    use windows::Win32::Foundation::{CloseHandle, DuplicateHandle, DUPLICATE_SAME_ACCESS, HANDLE};
    use windows::Win32::System::Threading::{GetCurrentProcess, OpenProcess, PROCESS_DUP_HANDLE};

    thread_local! {
        /// The memory in use. The next `open` takes its place; the page and the engine keep what they have until they let go.
        static HELD: RefCell<Option<(super::Opening, ICoreWebView2SharedBuffer)>> = const { RefCell::new(None) };
    }

    pub unsafe fn share(controller: &ICoreWebView2Controller, environment: &ICoreWebView2Environment, opening: super::Opening, pid: u32, bytes: u64) -> Result<u64> {
        let buffer = environment.cast::<ICoreWebView2Environment12>()?.CreateSharedBuffer(bytes)?;
        let mut mapping = HANDLE::default();
        buffer.FileMappingHandle(&mut mapping)?;
        let engine = OpenProcess(PROCESS_DUP_HANDLE, false, pid)?;
        let mut theirs = HANDLE::default();
        let given = DuplicateHandle(GetCurrentProcess(), mapping, engine, &mut theirs, 0, false, DUPLICATE_SAME_ACCESS);
        let _ = CloseHandle(engine);
        given?;
        let page = controller.CoreWebView2()?.cast::<ICoreWebView2_17>()?;
        page.PostSharedBufferToScript(&buffer, COREWEBVIEW2_SHARED_BUFFER_ACCESS_READ_WRITE, &HSTRING::from(format!("{{\"live\":{}}}", opening.1)))?;
        HELD.with(|held| held.replace(Some((opening, buffer))));
        Ok(theirs.0 as usize as u64)
    }

    /// Call it on the window's thread, as `share` is.
    pub fn release(opening: super::Opening) {
        HELD.with(|held| {
            let mut held = held.borrow_mut();
            if held.as_ref().is_some_and(|(of, _)| *of == opening) {
                *held = None;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_webview_moves_an_engine_only_within_its_project() {
        for line in [r#"{"do":"show","id":1,"frame":3}"#, r#"{"do":"play","id":2}"#, r#"{"do":"at","frame":4}"#, r#"{"do":"rest","id":5}"#, r#"{"do":"close","id":6}"#] {
            assert_eq!(serde_json::from_str::<Value>(&within(line).unwrap()).unwrap(), serde_json::from_str::<Value>(line).unwrap());
        }
        for line in [
            r#"{"do":"open","id":1,"project":"a.toma","width":640,"height":360,"root":"C:/Users/me"}"#,
            // However it is written.
            r#" { "d\u006f" : "op\u0065n", "id": 1, "root": "C:/" }"#,
            r#"{"do":"rest","do":"open","id":1,"root":"C:/"}"#,
            r#"[{"do":"rest"}]"#,
            r#"{"id":1}"#,
            r#"{"do":["open"]}"#,
            "{\"do\":\"rest\"}\u{2028}{\"do\":\"open\"}",
            "open",
        ] {
            assert!(within(line).is_err(), "{line}");
        }
        // Said twice, only what was read is passed on.
        assert_eq!(within(r#"{"do":"open","do":"rest","id":1}"#).unwrap().matches("do").count(), 1);
    }

    #[test]
    fn only_this_side_names_the_memory() {
        let line = r#"{"do":"open","id":1,"project":"a.toma","width":640,"height":360,"shared":{"handle":4,"bytes":9}}"#;
        let said = |shared| serde_json::from_str::<Value>(&opening(line, "D:/films", shared).unwrap()).unwrap();
        assert!(said(None).get("shared").is_none());
        assert_eq!(said(Some((812, 4096)))["shared"], serde_json::json!({ "handle": 812, "bytes": 4096 }));
        assert_eq!((&said(None)["project"], &said(None)["root"]), (&"a.toma".into(), &"D:/films".into()));
        let elsewhere = opening(r#"{"do":"open","id":1,"project":"a.toma","root":"C:/"}"#, "D:/films", None).unwrap();
        assert_eq!(serde_json::from_str::<Value>(&elsewhere).unwrap()["root"], "D:/films", "the webview names no folder in the line");
        assert!(opening(r#"{"do":"play","id":1}"#, "D:/films", None).is_err());
        assert!(opening("not json", "D:/films", None).is_err());
    }
}
