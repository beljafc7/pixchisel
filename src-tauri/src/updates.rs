use std::{
    fs,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{
    async_runtime::{Mutex, RwLock},
    ipc::Channel,
    menu::{Menu, MenuItem, HELP_SUBMENU_ID},
    AppHandle, Manager, State,
};
use tauri_plugin_updater::{Update, UpdaterExt};

pub const CHECK_EVENT: &str = "check-for-updates";
const DAY: u64 = 24 * 60 * 60;
const RELEASES: &str = "https://github.com/beljafc7/pixchisel/releases/download/";

#[derive(Default)]
pub struct Updates {
    // Keep the signed package description in Rust. The webview can only approve its version.
    pending: Mutex<Option<Update>>,
    pub processing: RwLock<()>,
}

pub fn menu(app: &AppHandle) -> tauri::Result<Menu<tauri::Wry>> {
    let menu = Menu::default(app)?;
    let help = menu.get(HELP_SUBMENU_ID).expect("Tauri default Help menu");
    let check = MenuItem::with_id(app, CHECK_EVENT, "Check for Updates…", true, None::<&str>)?;
    help.as_submenu_unchecked().append(&check)?;
    Ok(menu)
}

fn due(last: Option<u64>, now: u64) -> bool {
    last.is_none_or(|previous| previous > now || now - previous >= DAY)
}

// Record attempts, including offline launches, to avoid a request on every startup.
fn automatic_check_due(app: &AppHandle) -> bool {
    let Ok(directory) = app.path().app_config_dir() else {
        return false;
    };
    let path = directory.join("last-update-check");
    let last = fs::read_to_string(&path)
        .ok()
        .and_then(|s| s.trim().parse().ok());
    let Ok(now) = SystemTime::now().duration_since(UNIX_EPOCH) else {
        return false;
    };
    due(last, now.as_secs())
        && fs::create_dir_all(directory).is_ok()
        && fs::write(path, now.as_secs().to_string()).is_ok()
}

fn release_asset(url: &str, version: &str) -> bool {
    url.strip_prefix(RELEASES)
        .and_then(|path| path.strip_prefix(&format!("v{version}/")))
        .is_some_and(|file| !file.is_empty() && !file.contains(['/', '?', '#']))
}

#[tauri::command]
pub async fn check_for_updates(
    app: AppHandle,
    updates: State<'_, Updates>,
    automatic: bool,
) -> Result<Option<String>, &'static str> {
    if cfg!(debug_assertions) {
        return Err("unbundled");
    }
    #[cfg(target_os = "macos")]
    if !std::env::current_exe().ok().is_some_and(|p| {
        p.parent().is_some_and(|dir| {
            dir.ends_with("Contents/MacOS")
                && dir
                    .ancestors()
                    .nth(2)
                    .and_then(|path| path.extension())
                    .is_some_and(|ext| ext == "app")
        })
    }) {
        return Err("unbundled");
    }
    let mut pending = updates.pending.lock().await;
    if automatic && !automatic_check_due(&app) {
        return Ok(None);
    }
    *pending = None;
    let updater = app
        .updater_builder()
        .timeout(Duration::from_secs(12))
        .build()
        .map_err(|_| "configuration")?;
    let Some(mut update) = updater.check().await.map_err(|_| "unavailable")? else {
        return Ok(None);
    };
    if !release_asset(update.download_url.as_str(), &update.version) || update.signature.is_empty()
    {
        return Err("invalidRelease");
    }
    update.timeout = Some(Duration::from_secs(300));
    let version = update.version.clone();
    *pending = Some(update);
    Ok(Some(version))
}

#[tauri::command]
pub async fn install_update(
    app: AppHandle,
    updates: State<'_, Updates>,
    version: String,
    progress: Channel<u8>,
) -> Result<(), &'static str> {
    let _exclusive = updates.processing.try_write().map_err(|_| "busy")?;
    let mut pending = updates.pending.try_lock().map_err(|_| "busy")?;
    let update = pending
        .take()
        .filter(|u| u.version == version)
        .ok_or("expired")?;
    let mut received = 0_u64;
    let mut previous = 0;
    update
        .download_and_install(
            |chunk, total| {
                received += chunk as u64;
                if let Some(size) = total.filter(|n| *n > 0) {
                    let percent = (received.saturating_mul(100) / size).min(99) as u8;
                    if percent > previous {
                        let _ = progress.send(percent);
                        previous = percent;
                    }
                }
            },
            || {
                let _ = progress.send(100);
            },
        )
        .await
        .map_err(|_| "installFailed")?;
    // The Windows installer exits and relaunches the app itself.
    app.restart()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn daily_checks_survive_restarts_and_clock_changes() {
        assert!(due(None, 0));
        assert!(!due(Some(1), 1));
        assert!(!due(Some(1), DAY));
        assert!(due(Some(1), DAY + 1));
        assert!(due(Some(2), 1));
    }

    #[test]
    fn only_versioned_release_assets_from_this_project_are_accepted() {
        let valid = format!("{RELEASES}v1.0.1/PixChisel_1.0.1_x64.app.tar.gz");
        assert!(release_asset(&valid, "1.0.1"));
        assert!(!release_asset(&valid, "1.0.2"));
        assert!(!release_asset(&valid.replace("https:", "http:"), "1.0.1"));
        assert!(!release_asset(&valid.replace("beljafc7", "other"), "1.0.1"));
        assert!(!release_asset(&format!("{RELEASES}v1.0.1/"), "1.0.1"));
    }

    #[test]
    fn updates_and_image_writes_are_mutually_exclusive() {
        let updates = Updates::default();
        let first = updates.processing.try_read().unwrap();
        assert!(updates.processing.try_read().is_ok());
        assert!(updates.processing.try_write().is_err());
        drop(first);
        let _install = updates.processing.try_write().unwrap();
        assert!(updates.processing.try_read().is_err());
        assert!(updates.processing.try_write().is_err());
    }
}
