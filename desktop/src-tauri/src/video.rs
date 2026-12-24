//! How the page plays video: the arguments its browser (WebView2) starts with, and the user's choice to play without the
//! graphics card's video decoder. The browser reads them once, so a change counts from the next start.

use serde::Serialize;
use std::path::PathBuf;
use tauri::State;

/// What Tauri passes by itself (wry 0.58, webview2/mod.rs). Arguments of our own replace all of these, so they are kept here.
const TAURIS: &str = "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection --autoplay-policy=no-user-gesture-required";
/// Video is drawn with the rest of the page, never on a display plane of its own: switching those can flicker or turn the
/// screen black. It is the name of a driver workaround in Chromium (gpu_workaround_list.txt), so with underscores; the same
/// with hyphens does nothing.
const NO_PLANES: &str = "--disable_direct_composition_video_overlays";
/// The editor's page keeps its pace while its window is closed and the floating preview shows the film (preview.rs): else a
/// hidden page's timers run once a second, and its videos stop. At rest this costs next to nothing.
const AWAKE: &str = "--disable-background-timer-throttling --disable-renderer-backgrounding --disable-background-media-suspend";
const NO_CARD: &str = "--disable-accelerated-video-decode";

pub struct Video {
    /// Where the choice is kept. None where there is no such choice: other systems' webviews take none of these arguments.
    file: Option<PathBuf>,
    /// What this run plays with.
    without_card: bool,
}

#[derive(Serialize)]
pub struct Setting {
    /// The choice, for the next start.
    saved: bool,
    /// What this run started with.
    now: bool,
}

/// Before the app is built nothing else knows its folder: the one Tauri calls app_config_dir on Windows.
fn file(identifier: &str) -> Option<PathBuf> {
    let base = std::env::var_os("APPDATA").filter(|v| cfg!(windows) && !v.is_empty())?;
    Some(PathBuf::from(base).join(identifier).join("video.json"))
}

fn read(file: &std::path::Path) -> bool {
    std::fs::read(file).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).is_some_and(|v| v["without_card"] == true)
}

fn arguments(without_card: bool) -> String {
    [TAURIS, NO_PLANES, AWAKE].into_iter().chain(without_card.then_some(NO_CARD)).collect::<Vec<_>>().join(" ")
}

impl Video {
    pub fn load(identifier: &str) -> Self {
        let file = file(identifier);
        Self { without_card: file.as_deref().is_some_and(read), file }
    }

    pub fn browser_arguments(&self) -> String {
        arguments(self.without_card)
    }

    /// Tells the page before its first script runs: what it can play depends on it (src/adapter/playability.ts).
    pub fn tell_page(&self) -> tauri::plugin::TauriPlugin<tauri::Wry> {
        tauri::plugin::Builder::<tauri::Wry, ()>::new("tomada-video").js_init_script(format!("window.__TOMADA_WITHOUT_CARD__ = {};", self.without_card)).build()
    }
}

/// Null where there is nothing to choose.
#[tauri::command]
pub fn video_setting(video: State<'_, Video>) -> Option<Setting> {
    video.file.as_deref().map(|f| Setting { saved: read(f), now: video.without_card })
}

#[tauri::command]
pub fn set_video_setting(video: State<'_, Video>, without_card: bool) -> Result<(), String> {
    let file = video.file.as_deref().ok_or("there is no such setting here")?;
    std::fs::create_dir_all(file.parent().ok_or("no folder for it")?).map_err(|e| e.to_string())?;
    std::fs::write(file, serde_json::json!({ "without_card": without_card }).to_string()).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_tauris_arguments_and_adds_the_decoder_only_when_chosen() {
        for chosen in [false, true] {
            let all = arguments(chosen);
            let has = |a: &str| all.split(' ').any(|b| b == a);
            assert!(has("--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection"));
            assert!(has("--autoplay-policy=no-user-gesture-required"));
            assert!(has("--disable_direct_composition_video_overlays"));
            assert!(has("--disable-background-timer-throttling") && has("--disable-renderer-backgrounding"));
            assert_eq!(has("--disable-accelerated-video-decode"), chosen);
        }
    }

    #[test]
    fn a_missing_or_broken_file_is_the_usual_way() {
        let dir = std::env::temp_dir().join(format!("tomada-video-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("video.json");
        assert!(!read(&file));
        std::fs::write(&file, "{ not json").unwrap();
        assert!(!read(&file));
        std::fs::write(&file, r#"{"without_card":true}"#).unwrap();
        assert!(read(&file));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
