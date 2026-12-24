//! A small log on this computer, for finding out afterwards what the app did when something went wrong on the screen.
//! It never holds a file's name or words from a project: callers write fixed words, codes and numbers, and what looks like
//! a path is refused. When it is full the older half goes.

use crate::session::utc;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri::Manager;

const MOST: usize = 5 << 20;
/// Room for what a live preview says of a dozen decoders.
const LONGEST: usize = 3000;

static FILE: Mutex<Option<PathBuf>> = Mutex::new(None);

/// Call once, at the start. Without a folder for it nothing is kept.
pub fn start(app: &tauri::AppHandle) {
    let Ok(dir) = app.path().app_log_dir() else { return };
    if std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    *FILE.lock().unwrap_or_else(|e| e.into_inner()) = Some(dir.join("tomada.log"));
    note(&format!("Tomada {} started", app.package_info().version));
}

/// One line. A log that can't be written never stops the app.
pub fn note(text: &str) {
    if let Some(file) = FILE.lock().unwrap_or_else(|e| e.into_inner()).as_deref() {
        let _ = add(file, text, MOST);
    }
}

fn line(text: &str, now: SystemTime) -> Option<String> {
    if text.contains(['\\', '/']) {
        return None;
    }
    let text: String = text.chars().map(|c| if c.is_control() { ' ' } else { c }).take(LONGEST).collect();
    let ms = now.duration_since(UNIX_EPOCH).map(|d| d.subsec_millis()).unwrap_or(0);
    Some(format!("{}.{ms:03}Z {text}\n", utc(now).trim_end_matches('Z')))
}

fn add(file: &Path, text: &str, most: usize) -> std::io::Result<()> {
    let Some(line) = line(text, SystemTime::now()) else { return Ok(()) };
    if std::fs::metadata(file).is_ok_and(|m| m.len() as usize + line.len() > most) {
        let all = std::fs::read(file)?;
        let half = all.len() / 2;
        let from = all[half..].iter().position(|&b| b == b'\n').map_or(all.len(), |at| half + at + 1);
        std::fs::write(file, &all[from..])?;
    }
    std::fs::OpenOptions::new().create(true).append(true).open(file)?.write_all(line.as_bytes())
}

/// The page's own lines (src/adapter/host/note.ts).
#[tauri::command(async)]
pub fn log_note(text: String) {
    note(&text);
}

/// It takes no path: the page can't have another folder opened.
#[tauri::command]
pub fn open_log_folder(app: tauri::AppHandle) -> Result<(), String> {
    let dir = app.path().app_log_dir().map_err(|e| e.to_string())?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    crate::open_folder(&dir)
}

/// What an engine says of itself on stderr that belongs in the log: the card it draws on, where it broke, and what a live
/// preview waited for when no frame came for a while (src/stall.rs, which leaves names out). Its other words can name files.
pub fn from_engine(said: &str) -> Option<String> {
    if let Some(adapter) = said.strip_prefix("[tomada] adapter: ") {
        return Some(format!("draws on {}", adapter.replace(['\\', '/'], "-")));
    }
    if let Some(live) = said.strip_prefix("[tomada] live: ") {
        return (live.starts_with("no frame for ") || live.contains(" ms without a frame, spent on: ")).then(|| live.into());
    }
    said.contains("panicked at").then(|| "broke (panicked)".into())
}

/// The browser's own processes ending, its graphics process among them: that is what a graphics card that hangs looks like
/// from here.
#[cfg(windows)]
pub fn watch_browser(window: &tauri::WebviewWindow) {
    use webview2_com::Microsoft::Web::WebView2::Win32::{ICoreWebView2ProcessFailedEventArgs2, COREWEBVIEW2_PROCESS_FAILED_KIND, COREWEBVIEW2_PROCESS_FAILED_REASON};
    use webview2_com::ProcessFailedEventHandler;
    use windows::core::Interface;
    let _ = window.with_webview(|page| {
        // SAFETY: on the window's thread, with the objects of a page that is open.
        let watching = unsafe {
            page.controller().CoreWebView2().and_then(|view| {
                let failed = ProcessFailedEventHandler::create(Box::new(|_, args| {
                    let Some(args) = args else { return Ok(()) };
                    let (mut kind, mut reason, mut code) = (COREWEBVIEW2_PROCESS_FAILED_KIND::default(), COREWEBVIEW2_PROCESS_FAILED_REASON::default(), 0);
                    args.ProcessFailedKind(&mut kind)?;
                    if let Ok(more) = args.cast::<ICoreWebView2ProcessFailedEventArgs2>() {
                        let _ = more.Reason(&mut reason);
                        let _ = more.ExitCode(&mut code);
                    }
                    note(&format!("browser process ended: {} (reason {}, exit code {code:#x})", kind_of(kind.0), reason.0));
                    Ok(())
                }));
                let mut token = 0;
                view.add_ProcessFailed(&failed, &mut token)
            })
        };
        if watching.is_err() {
            note("the browser's processes can't be watched");
        }
    });
}

/// COREWEBVIEW2_PROCESS_FAILED_KIND in words.
#[cfg(any(windows, test))]
fn kind_of(kind: i32) -> String {
    const KINDS: [&str; 9] = ["browser", "page", "page not responding", "frame", "utility", "sandbox helper", "graphics", "plugin", "plugin broker"];
    usize::try_from(kind).ok().and_then(|k| KINDS.get(k)).map_or_else(|| format!("kind {kind}"), |k| (*k).into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn a_line_has_its_time_and_never_a_path() {
        let at = UNIX_EPOCH + Duration::from_millis(1_798_146_251_042);
        assert_eq!(line("picture: still to video", at).unwrap(), "2026-12-24T21:04:11.042Z picture: still to video\n");
        assert_eq!(line("two\nlines", at).unwrap(), "2026-12-24T21:04:11.042Z two lines\n");
        assert_eq!(line(r"failed on C:\Users\me\film.toma", at), None);
        assert_eq!(line("failed on media/film.mp4", at), None);
        assert!(line(&"x".repeat(5000), at).unwrap().len() < LONGEST + 40);
    }

    #[test]
    fn when_full_the_older_half_goes() {
        let dir = std::env::temp_dir().join(format!("tomada-log-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("tomada.log");
        for i in 0..200 {
            add(&file, &format!("line {i}"), 2000).unwrap();
            assert!(std::fs::metadata(&file).unwrap().len() <= 2000);
        }
        let kept = std::fs::read_to_string(&file).unwrap();
        assert!(kept.ends_with("line 199\n") && !kept.contains("line 0\n"));
        // Whole lines only, each with its time, none missing in between.
        assert!(kept.lines().all(|l| l.starts_with("20") && l.contains("Z line ")));
        let first: usize = kept.lines().next().unwrap().rsplit(' ').next().unwrap().parse().unwrap();
        assert_eq!(kept.lines().count(), 200 - first);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn of_an_engines_words_only_the_card_a_stall_and_that_it_broke() {
        assert_eq!(from_engine("[tomada] adapter: AMD Radeon(TM) Graphics | Vulkan | IntegratedGpu").unwrap(), "draws on AMD Radeon(TM) Graphics | Vulkan | IntegratedGpu");
        assert_eq!(from_engine(r"thread 'main' panicked at C:\me\film.rs:3").unwrap(), "broke (panicked)");
        assert_eq!(from_engine("can't read my film.mp4"), None);
        // As src/stall.rs writes them: whole, however many decoders there are.
        let decoder = "0123456789ab wanted 312, last 280, started 4100 ms ago, first frame after 390 ms, not used: 90 frames behind";
        let still = format!("no frame for 512 ms: request 3, frame 612, 13 clips, for 480 ms at: starting a decoder; before that: placing the clips 9 ms; decoders: {}", [decoder; 13].join("; "));
        let kept = from_engine(&format!("[tomada] live: {still}")).unwrap();
        assert_eq!(kept, still);
        assert!(line(&format!("live 21 {kept}"), UNIX_EPOCH).unwrap().ends_with("90 frames behind\n"));
        let over = "request 3, frame 612, 13 clips: handed over after 1204 ms without a frame, spent on: starting a decoder 1100 ms";
        assert_eq!(from_engine(&format!("[tomada] live: {over}")).unwrap(), over);
        assert_eq!(from_engine("[tomada] live: request 3, frame 612: begun 2 ms after it was heard"), None);
    }

    #[test]
    fn names_the_graphics_process() {
        assert_eq!(kind_of(6), "graphics");
        assert_eq!(kind_of(42), "kind 42");
    }
}
