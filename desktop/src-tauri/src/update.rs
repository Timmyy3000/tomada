//! Updating from inside the app (Settings, About): downloads the installer of a newer release, checks who made it, and
//! hands over to it. The page only says which version: where it comes from and whose signature it must carry are fixed
//! here. Until `update_install` nothing on the computer has changed.
//!
//! The key that must have signed it is `plugins.updater.pubkey` in tauri.conf.json. Where this can't be used, as in a
//! developer's build or on a Mac, the person's browser downloads the installer instead (reveal.rs).

use serde::Serialize;
use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{ipc::Channel, AppHandle, Manager, State};
use tauri_plugin_updater::{Error, Update, UpdaterExt};

/// A connection that says nothing for this long is gone. The whole download may take as long as it needs.
const SILENT: Duration = Duration::from_secs(30);
/// The project that was open is opened again after an update, not whenever this app is started next.
const REOPEN_WITHIN: Duration = Duration::from_secs(15 * 60);

/// Why it didn't work, for the page to say in words.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Why {
    /// No answer, or it broke off.
    Offline,
    /// The release has nothing this Tomada can install.
    Missing,
    /// Not the file that was signed for this version.
    Wrong,
    /// Windows didn't start the installer.
    Refused,
    /// No room on the disk for it.
    Full,
    Stopped,
}

impl From<Error> for Why {
    fn from(e: Error) -> Self {
        crate::log::note(&format!("update: {e}"));
        match e {
            Error::Minisign(_) | Error::Base64(_) | Error::SignatureUtf8(_) | Error::MissingSignedVersion | Error::SignedVersionMismatch { .. } => Why::Wrong,
            Error::Reqwest(_) | Error::Network(_) => Why::Offline,
            Error::Io(e) if e.kind() == std::io::ErrorKind::StorageFull => Why::Full,
            Error::Io(_) => Why::Refused,
            _ => Why::Missing,
        }
    }
}

#[derive(Default)]
pub struct Updates(Mutex<Held>);

#[derive(Default)]
struct Held {
    /// Ends the download under way.
    loading: Option<Box<dyn Fn() + Send>>,
    /// Downloaded and checked, not installed.
    ready: Option<(Update, Vec<u8>)>,
}

impl Updates {
    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// Where the release says what to install. Only of a plain version: it goes into an address.
fn says(version: &str) -> Result<tauri::Url, Why> {
    // A test build, which never ships, asks a server on its own computer (.github/workflows/installer.yml sets nothing).
    if let Some(at) = option_env!("TOMADA_TEST_UPDATES") {
        return at.parse().map_err(|_| Why::Missing);
    }
    let page = crate::reveal::release_page(version).map_err(|_| Why::Missing)?;
    format!("{}/latest.json", page.replacen("/releases/tag/", "/releases/download/", 1)).parse().map_err(|_| Why::Missing)
}

/// The installed app's own name. A copy of another name beside it must not put the public one in its place.
const PUBLIC: &str = "dev.tomada.desktop";

/// Whether this Tomada can update itself.
#[tauri::command]
pub fn update_possible(app: AppHandle) -> bool {
    cfg!(all(windows, not(debug_assertions), not(feature = "dev-app"))) && app.config().identifier == PUBLIC && app.config().plugins.0.get("updater").and_then(|u| u.get("pubkey")?.as_str()).is_some_and(|k| !k.is_empty())
}

/// Downloads that version's installer and checks its signature. `on` hears how much of it is here, in percent.
#[tauri::command]
pub async fn update_download(app: AppHandle, version: String, on: Channel<u8>) -> Result<(), Why> {
    let from = says(&version)?;
    let get = {
        let app = app.clone();
        async move {
            let updater = app.updater_builder().endpoints(vec![from])?.configure_client(|c| c.read_timeout(SILENT)).build()?;
            // The page asked for one version; the release must be of that one.
            let update = updater.check().await?.filter(|u| u.version == version).ok_or(Error::ReleaseNotFound)?;
            let (mut have, mut said) = (0u64, 0u8);
            let bytes = update
                .download(
                    |n, of| {
                        have += n as u64;
                        let now = of.filter(|&of| of > 0).map_or(0, |of| (have * 100 / of).min(100) as u8);
                        if now != said {
                            said = now;
                            let _ = on.send(now);
                        }
                    },
                    || {},
                )
                .await?;
            Ok::<_, Error>((update, bytes))
        }
    };
    let task = {
        let state = app.state::<Updates>();
        let mut held = state.held();
        if let Some(stop) = held.loading.take() {
            stop();
        }
        held.ready = None;
        let task = tauri::async_runtime::spawn(get);
        let stop = task.inner().abort_handle();
        held.loading = Some(Box::new(move || stop.abort()));
        task
    };
    let got = match task.await {
        Ok(got) => got?,
        Err(tauri::Error::JoinError(e)) if e.is_cancelled() => return Err(Why::Stopped),
        Err(_) => return Err(Why::Missing),
    };
    let state = app.state::<Updates>();
    let mut held = state.held();
    held.loading = None;
    held.ready = Some(got);
    Ok(())
}

/// Stops the download, or lets go of what was downloaded.
#[tauri::command]
pub fn update_stop(state: State<'_, Updates>) {
    let mut held = state.held();
    if let Some(stop) = held.loading.take() {
        stop();
    }
    held.ready = None;
}

/// Hands over to the installer, which closes this app, replaces it and starts it again. Comes back only when Windows
/// didn't start it: then everything is as it was, the download too. The project that is open is opened again.
#[tauri::command(async)]
pub fn update_install(app: AppHandle, state: State<'_, Updates>) -> Result<(), Why> {
    let project = app.state::<Option<std::sync::Arc<crate::session::Session>>>().as_ref().and_then(|s| s.shown());
    let held = state.held();
    let (update, bytes) = held.ready.as_ref().ok_or(Why::Missing)?;
    let note = app.path().app_config_dir().ok().map(|d| d.join("reopen.txt"));
    if let Some(note) = &note {
        // Empty at Home: then nothing opens, not even what this app was once started with.
        let _ = std::fs::write(note, project.as_deref().unwrap_or_default());
    }
    crate::log::note(&format!("update: to {}", update.version));
    let why = update.install(bytes).err();
    if let Some(note) = &note {
        let _ = std::fs::remove_file(note);
    }
    why.map_or(Ok(()), |e| Err(e.into()))
}

/// The project that was open when an update closed the app, once; empty when there was none.
pub fn to_reopen(config: &Path) -> Option<String> {
    let note = config.join("reopen.txt");
    let fresh = note.metadata().and_then(|m| m.modified()).ok()?.elapsed().is_ok_and(|age| age < REOPEN_WITHIN);
    let path = std::fs::read_to_string(&note).ok();
    let _ = std::fs::remove_file(&note);
    path.filter(|_| fresh)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asks_only_the_release_of_a_plain_version() {
        assert_eq!(says("0.6.0").unwrap().as_str(), "https://github.com/Timmyy3000/tomada/releases/download/v0.6.0/latest.json");
        for bad in ["", "0.6", "../../evil", "0.6.0/../../x", "0.6.0?x", "v0.6.0"] {
            assert_eq!(says(bad), Err(Why::Missing), "{bad}");
        }
    }

    #[test]
    fn a_full_disk_is_told_from_a_refusal() {
        let io = |kind| Why::from(Error::Io(std::io::Error::from(kind)));
        assert_eq!(io(std::io::ErrorKind::StorageFull), Why::Full);
        assert_eq!(io(std::io::ErrorKind::PermissionDenied), Why::Refused);
    }

    #[test]
    fn reopens_a_project_once_and_only_soon_after() {
        let dir = std::env::temp_dir().join(format!("tomada-reopen-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(to_reopen(&dir), None);
        std::fs::write(dir.join("reopen.txt"), "C:\\Films\\a.toma").unwrap();
        assert_eq!(to_reopen(&dir).as_deref(), Some("C:\\Films\\a.toma"));
        assert_eq!(to_reopen(&dir), None);
        std::fs::write(dir.join("reopen.txt"), "C:\\Films\\a.toma").unwrap();
        let old = std::time::SystemTime::now() - REOPEN_WITHIN - Duration::from_secs(1);
        std::fs::File::options().write(true).open(dir.join("reopen.txt")).unwrap().set_modified(old).unwrap();
        assert_eq!(to_reopen(&dir), None);
        assert!(!dir.join("reopen.txt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
