//! What Help opens in the person's own browser: the providers' pages, and our form for a bug.

use tauri::AppHandle;

/// The pages the app sends people to, by name: the page can't have any other opened.
fn page(name: &str) -> Option<&'static str> {
    Some(match name {
        "claude-plans" => "https://claude.com/pricing",
        "claude-help" => "https://code.claude.com/docs/en/troubleshoot-install",
        "codex-plans" => "https://chatgpt.com/pricing",
        "codex-help" => "https://learn.chatgpt.com/docs/codex/cli",
        "telemetry" => "https://github.com/Timmyy3000/tomada/blob/main/docs/telemetry.md",
        _ => return None,
    })
}

/// This computer's system, as a report needs it. It names no one.
#[cfg(windows)]
fn about() -> String {
    use windows::core::w;
    let said = |name| crate::chat::registry(windows::Win32::System::Registry::HKEY_LOCAL_MACHINE, w!(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion"), name).unwrap_or_default();
    // Its ProductName still says Windows 10 on Windows 11; the build tells them apart.
    format!("Windows {}, build {}", said(w!("DisplayVersion")), said(w!("CurrentBuild")))
}
#[cfg(target_os = "macos")]
use crate::mac::about;
#[cfg(not(any(windows, target_os = "macos")))]
fn about() -> String {
    std::env::consts::OS.into()
}

/// Our form for a bug on GitHub, with what we always have to ask filled in. Nothing is sent before the person sends it.
pub fn report(app: &AppHandle) -> String {
    form(&app.package_info().version.to_string(), &app.config().identifier)
}

/// `id`: the app's own, which its log's folder is named by.
fn form(version: &str, id: &str) -> String {
    let (system, log) = if cfg!(target_os = "macos") {
        ("Mac", "in Tomada, choose Help > Show Log and drag tomada.log in here.".to_owned())
    } else {
        ("Windows", format!(r"press the Windows key and R, paste %LOCALAPPDATA%\{id}\logs, press Enter, and drag tomada.log in here."))
    };
    let environment = format!("Tomada {version} for {system}\n{}\n\nThe log helps a lot: {log}", about());
    let fields = [("template", "bug_report.yml"), ("environment", environment.as_str())];
    tauri::Url::parse_with_params("https://github.com/Timmyy3000/tomada/issues/new", fields).map_or_else(|_| "https://github.com/Timmyy3000/tomada/issues".into(), String::from)
}

/// Opens one of them in the person's own browser.
#[tauri::command(async)]
pub fn open_page(app: AppHandle, name: String) -> Result<(), String> {
    if name == "report" {
        return crate::reveal::browse(&report(&app));
    }
    crate::reveal::browse(page(&name).ok_or("no such page")?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opens_only_the_pages_it_knows() {
        for name in ["claude-plans", "claude-help", "codex-plans", "codex-help"] {
            assert!(page(name).unwrap().starts_with("https://"), "{name}");
        }
        assert!(page("https://example.com").is_none());
    }

    #[test]
    fn a_report_says_what_we_ask_for_and_names_no_one() {
        let url = form("0.4.0", "dev.tomada.trial");
        let said = tauri::Url::parse(&url).unwrap().query_pairs().find(|(k, _)| k == "environment").unwrap().1.into_owned();
        #[cfg(target_os = "macos")]
        assert!(said.starts_with("Tomada 0.4.0 for Mac\nmacOS 1") || said.starts_with("Tomada 0.4.0 for Mac\nmacOS 2"), "{said}");
        #[cfg(windows)]
        assert!(said.starts_with("Tomada 0.4.0 for Windows\nWindows 2") && said.contains(", build 2") && said.contains(r"\dev.tomada.trial\logs"), "{said}");
        let own = std::env::var(if cfg!(windows) { "USERNAME" } else { "USER" }).unwrap_or_else(|_| "nobody".into());
        assert!(!said.contains(&own));
    }
}
