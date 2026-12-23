//! In-app updates, same scheme as nidi. The feed is `plugins.updater` in
//! tauri.conf.json: `latest.json` on the `d4dps-latest` release of
//! marsderp/packages, which the publish workflow replaces each release. Packages are minisign-signed; the plugin rejects
//! any package whose signature does not match `pubkey`.
//!
//! The UI asks through `update_check` / `update_install` (Settings, and the
//! tray's "Check for updates"). Release builds also check by themselves a
//! minute after start and then hourly, unless switched off in Settings, and
//! tell the UI with `update-available`.

use serde::Serialize;
use std::sync::Mutex;
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, State};
use tauri_plugin_updater::{Update, UpdaterExt};

const FIRST_CHECK: Duration = Duration::from_secs(60);
/// latest.json platform key of the portable exe.
const PORTABLE_TARGET: &str = "windows-x86_64-portable";
const RECHECK: Duration = Duration::from_secs(60 * 60);

#[derive(Default)]
pub struct Pending(Mutex<Option<Update>>);

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub current: String,
    pub notes: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Progress {
    done: u64,
    total: Option<u64>,
}

/// A build without a public key (local and CI test builds) cannot verify
/// packages, so it does not offer updates.
pub fn configured(app: &AppHandle) -> bool {
    app.config()
        .plugins
        .0
        .get("updater")
        .and_then(|u| u.get("pubkey"))
        .and_then(|k| k.as_str())
        .is_some_and(|k| !k.trim().is_empty())
}

/// Error text plus its causes (reqwest hides DNS/TLS/proxy details there).
fn describe(e: &dyn std::error::Error) -> String {
    let mut out = e.to_string();
    let mut cause = e.source();
    while let Some(c) = cause {
        let text = c.to_string();
        if !text.is_empty() && !out.contains(&text) {
            out.push_str(": ");
            out.push_str(&text);
        }
        cause = c.source();
    }
    out
}

/// Save a fight in progress before the installer replaces the app.
fn shutdown(app: &AppHandle) {
    if let Some(st) = app.try_state::<crate::AppState>() {
        let _ = st.engine.tx.send(crate::engine::Cmd::EndFight);
        std::thread::sleep(Duration::from_millis(200));
    }
}

async fn check(app: &AppHandle) -> Result<Option<UpdateInfo>, String> {
    if !configured(app) {
        return Err("This build has no update key, so it can't update itself.".into());
    }
    let app2 = app.clone();
    let mut builder = app
        .updater_builder()
        // The plugin exits the process to run the Windows installer, which
        // skips RunEvent::Exit.
        .on_before_exit(move || shutdown(&app2));
    if crate::portable::is_portable() {
        // The bare exe, not the installer.
        builder = builder.target(PORTABLE_TARGET);
    }
    let updater = builder.build().map_err(|e| describe(&e))?;
    let found = updater.check().await.map_err(|e| describe(&e))?;
    let info = found.as_ref().map(|u| UpdateInfo {
        version: u.version.clone(),
        current: u.current_version.clone(),
        notes: u.body.clone().filter(|b| !b.trim().is_empty()),
    });
    if let Ok(mut p) = app.state::<Pending>().0.lock() {
        *p = found;
    }
    // The overlay shows an "update available" icon while one is pending
    // (from both the background and the manual checks).
    let _ = app.emit_to(
        "overlay",
        "update-status",
        info.as_ref().map(|i| i.version.clone()),
    );
    Ok(info)
}

#[tauri::command]
pub async fn update_check(app: AppHandle) -> Result<Option<UpdateInfo>, String> {
    check(&app).await
}

/// Download and install the update found by the last check, then restart.
/// Progress goes to the UI as `update-progress`.
#[tauri::command]
pub async fn update_install(app: AppHandle, pending: State<'_, Pending>) -> Result<(), String> {
    let update = pending
        .0
        .lock()
        .map_err(|e| e.to_string())?
        .take()
        .ok_or("No update found. Check again.")?;
    let mut done = 0u64;
    let emitter = app.clone();
    if crate::portable::is_portable() {
        // download() checks the signature before returning the bytes.
        let bytes = update
            .download(
                move |chunk, total| {
                    done += chunk as u64;
                    let _ = emitter.emit("update-progress", Progress { done, total });
                },
                || {},
            )
            .await
            .map_err(|e| describe(&e))?;
        shutdown(&app);
        let exe = crate::portable::replace_exe(&bytes)
            .map_err(|e| format!("Could not replace the app file: {e}"))?;
        crate::portable::spawn_new(&exe).map_err(|e| format!("Could not restart: {e}"))?;
        app.exit(0);
        return Ok(());
    }
    update
        .download_and_install(
            move |chunk, total| {
                done += chunk as u64;
                let _ = emitter.emit("update-progress", Progress { done, total });
            },
            || {},
        )
        .await
        .map_err(|e| describe(&e))?;
    // Windows exits inside install() and the installer relaunches the app.
    shutdown(&app);
    app.restart();
}

/// Background checks for release builds.
pub fn spawn_checker(app: AppHandle) {
    if cfg!(debug_assertions) || !configured(&app) {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(FIRST_CHECK);
        loop {
            let enabled = app
                .try_state::<crate::AppState>()
                .and_then(|s| s.settings.lock().ok().map(|s| s.check_updates))
                .unwrap_or(true);
            if enabled {
                match tauri::async_runtime::block_on(check(&app)) {
                    Ok(Some(info)) => {
                        let _ = app.emit("update-available", info);
                    }
                    Ok(None) => {}
                    Err(e) => eprintln!("update check failed: {e}"),
                }
            }
            std::thread::sleep(RECHECK);
        }
    });
}
