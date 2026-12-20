//! Tauri shell: main window, in-game overlay, tray, global hotkeys, launch on
//! startup and in-app updates. The damage pipeline runs on its own thread
//! (engine.rs); the windows only display what it publishes.

mod assets;
mod engine;
mod overlay;
mod portable;
mod settings;
mod store;
mod tray;
mod update_cleanup;
mod updater;

use engine::{Cmd, Engine, LiveState};
use settings::Settings;
use std::path::PathBuf;
use std::sync::Mutex;
use store::{Records, SessionDetail, SessionRow, Store};
use tauri::{AppHandle, Emitter, Manager, State, WindowEvent};
use tauri_plugin_autostart::{MacosLauncher, ManagerExt as _};
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

pub struct AppState {
    pub settings: Mutex<Settings>,
    pub config_dir: PathBuf,
    pub db_path: PathBuf,
    pub engine: Engine,
    /// Parsed hotkeys: (toggle window, end fight).
    pub hotkeys: Mutex<(Option<Shortcut>, Option<Shortcut>)>,
}

type CmdResult<T> = Result<T, String>;

fn err<E: std::fmt::Display>(e: E) -> String {
    e.to_string()
}

fn open_store(s: &AppState) -> CmdResult<Store> {
    Store::open(&s.db_path).map_err(err)
}

#[tauri::command]
fn get_live(state: State<'_, AppState>) -> LiveState {
    state
        .engine
        .live
        .lock()
        .map(|l| l.clone())
        .unwrap_or_default()
}

#[tauri::command]
fn list_sessions(
    state: State<'_, AppState>,
    limit: Option<i64>,
    offset: Option<i64>,
) -> CmdResult<(Vec<SessionRow>, i64)> {
    let st = open_store(&state)?;
    Ok((
        st.list(limit.unwrap_or(200), offset.unwrap_or(0))
            .map_err(err)?,
        st.count().map_err(err)?,
    ))
}

#[tauri::command]
fn get_session(state: State<'_, AppState>, id: i64) -> CmdResult<Option<SessionDetail>> {
    open_store(&state)?.get(id).map_err(err)
}

#[tauri::command]
fn rename_session(state: State<'_, AppState>, id: i64, label: String) -> CmdResult<()> {
    open_store(&state)?.rename(id, label.trim()).map_err(err)
}

#[tauri::command]
fn delete_session(state: State<'_, AppState>, id: i64) -> CmdResult<()> {
    open_store(&state)?.delete(id).map_err(err)?;
    // The all-time record may have come from this session.
    let _ = state.engine.tx.send(Cmd::RecordsChanged);
    Ok(())
}

#[tauri::command]
fn get_records(state: State<'_, AppState>) -> CmdResult<Records> {
    open_store(&state)?.records().map_err(err)
}

#[tauri::command]
fn end_fight(state: State<'_, AppState>) {
    let _ = state.engine.tx.send(Cmd::EndFight);
}

#[tauri::command]
fn reset_fight(state: State<'_, AppState>) {
    let _ = state.engine.tx.send(Cmd::Reset);
}

#[tauri::command]
fn teach_activity(state: State<'_, AppState>, name: String) -> CmdResult<()> {
    let name = name.trim().to_string();
    if name.is_empty() {
        return Err("Give the activity a name".into());
    }
    state.engine.tx.send(Cmd::TeachActivity(name)).map_err(err)
}

#[tauri::command]
fn get_settings(state: State<'_, AppState>) -> Settings {
    state.settings.lock().map(|s| s.clone()).unwrap_or_default()
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct MonitorInfo {
    index: u32,
    display: u32,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    primary: bool,
    /// Diablo IV was last seen on this monitor.
    game: bool,
    /// Being captured now.
    capturing: bool,
}

#[tauri::command]
fn list_monitors() -> Vec<MonitorInfo> {
    #[cfg(windows)]
    {
        use d4dps_core::capture_win::list_outputs;
        let cur = engine::CAPTURE_OUTPUT.load(std::sync::atomic::Ordering::Relaxed);
        let game = overlay::game_center();
        list_outputs()
            .into_iter()
            .map(|o| MonitorInfo {
                game: game.is_some_and(|(x, y)| {
                    x >= o.x && y >= o.y && x < o.x + o.width as i32 && y < o.y + o.height as i32
                }),
                capturing: cur == o.index as i32,
                index: o.index,
                display: o.display,
                x: o.x,
                y: o.y,
                width: o.width,
                height: o.height,
                primary: o.primary,
            })
            .collect()
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

#[tauri::command]
fn set_settings(app: AppHandle, state: State<'_, AppState>, settings: Settings) -> CmdResult<()> {
    let old = state.settings.lock().map_err(err)?.clone();
    settings.save(&state.config_dir).map_err(err)?;
    *state.settings.lock().map_err(err)? = settings.clone();
    if old.hotkey_toggle != settings.hotkey_toggle
        || old.hotkey_end_fight != settings.hotkey_end_fight
    {
        register_hotkeys(&app, &settings)?;
    }
    if old.open_on_startup != settings.open_on_startup {
        apply_autostart(&app, settings.open_on_startup)?;
    }
    let capture_changed = old.monitor != settings.monitor
        || old.monitor_auto != settings.monitor_auto
        || old.ui_scale != settings.ui_scale
        || old.session_idle_s != settings.session_idle_s
        || old.rolling_window_s != settings.rolling_window_s
        || old.min_session_s != settings.min_session_s
        || old.count_white != settings.count_white
        || old.full_numbers != settings.full_numbers
        || old.activity_roi != settings.activity_roi;
    if capture_changed {
        let _ = state
            .engine
            .tx
            .send(Cmd::Reload(Box::new(settings.clone())));
    }
    overlay::apply_settings(&app, &settings);
    let _ = app.emit("settings-changed", &settings);
    Ok(())
}

/// Defaults for the Settings view's per-setting reset icons.
#[tauri::command]
fn get_default_settings() -> Settings {
    Settings::default()
}

#[tauri::command]
fn app_version(app: AppHandle) -> String {
    let v = app.package_info().version.to_string();
    if portable::is_portable() {
        format!("{v} (portable)")
    } else {
        v
    }
}

pub fn toggle_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        if w.is_visible().unwrap_or(false) && !w.is_minimized().unwrap_or(false) {
            let _ = w.hide();
        } else {
            show_main(app);
        }
    }
}

pub fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn register_hotkeys(app: &AppHandle, s: &Settings) -> CmdResult<()> {
    let gs = app.global_shortcut();
    let _ = gs.unregister_all();
    let parse = |k: &str| -> CmdResult<Option<Shortcut>> {
        let k = k.trim();
        if k.is_empty() {
            return Ok(None);
        }
        k.parse::<Shortcut>()
            .map(Some)
            .map_err(|e| format!("Hotkey \"{k}\": {e}"))
    };
    let toggle = parse(&s.hotkey_toggle)?;
    let end = parse(&s.hotkey_end_fight)?;
    for k in [toggle, end].into_iter().flatten() {
        gs.register(k)
            .map_err(|e| format!("Could not register {k}: {e}. Another app may use it."))?;
    }
    if let Some(st) = app.try_state::<AppState>()
        && let Ok(mut h) = st.hotkeys.lock()
    {
        *h = (toggle, end);
    }
    Ok(())
}

fn apply_autostart(app: &AppHandle, on: bool) -> CmdResult<()> {
    let al = app.autolaunch();
    let enabled = al.is_enabled().unwrap_or(false);
    if on {
        // Always rewritten, so a portable exe that moved (or a Scoop
        // update) still starts from where it is now.
        al.enable().map_err(err)?;
    } else if !on && enabled {
        al.disable().map_err(err)?;
    }
    Ok(())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    portable::on_start();
    let launched_minimized = std::env::args().any(|a| a == "--minimized");
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            show_main(app)
        }))
        .plugin(tauri_plugin_autostart::init(
            MacosLauncher::LaunchAgent,
            Some(vec!["--minimized"]),
        ))
        .plugin(
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(|app, shortcut, event| {
                    if event.state() != ShortcutState::Pressed {
                        return;
                    }
                    let Some(st) = app.try_state::<AppState>() else {
                        return;
                    };
                    let (toggle, end) = st.hotkeys.lock().map(|h| *h).unwrap_or((None, None));
                    if toggle.as_ref() == Some(shortcut) {
                        // From the overlay's post-run summary: open that
                        // run's session instead of toggling.
                        let review = overlay::summary_shown()
                            .then(|| st.engine.live.lock().ok().and_then(|l| l.last_saved_id))
                            .flatten();
                        if let Some(id) = review {
                            show_main(app);
                            let _ = app.emit_to("main", "open-session", id);
                        } else {
                            toggle_main(app);
                        }
                    } else if end.as_ref() == Some(shortcut) {
                        let _ = st.engine.tx.send(Cmd::EndFight);
                    }
                })
                .build(),
        )
        .plugin(tauri_plugin_updater::Builder::new().build())
        .invoke_handler(tauri::generate_handler![
            get_live,
            list_sessions,
            get_session,
            rename_session,
            delete_session,
            get_records,
            end_fight,
            reset_fight,
            teach_activity,
            get_settings,
            set_settings,
            get_default_settings,
            app_version,
            list_monitors,
            updater::update_check,
            updater::update_install,
        ])
        .setup(move |app| {
            let handle = app.handle().clone();
            let (config_dir, data_dir) = match portable::data_dir() {
                Some(d) => {
                    let from = [app.path().app_config_dir()?, app.path().app_data_dir()?];
                    portable::migrate(&from, d);
                    (d.to_path_buf(), d.to_path_buf())
                }
                None => (app.path().app_config_dir()?, app.path().app_data_dir()?),
            };
            std::fs::create_dir_all(&config_dir)?;
            assets::install(&config_dir);
            let settings = Settings::load(&config_dir);
            let db_path = data_dir.join("sessions.db");
            let engine = engine::spawn(
                handle.clone(),
                settings.clone(),
                config_dir.clone(),
                db_path.clone(),
            );
            app.manage(AppState {
                settings: Mutex::new(settings.clone()),
                config_dir,
                db_path,
                engine,
                hotkeys: Mutex::new((None, None)),
            });
            app.manage(updater::Pending::default());
            if let Err(e) = register_hotkeys(&handle, &settings) {
                eprintln!("{e}");
            }
            let _ = apply_autostart(&handle, settings.open_on_startup);
            tray::create(&handle)?;
            overlay::setup(&handle, &settings);
            if !(launched_minimized && settings.start_minimized) {
                show_main(&handle);
            }
            updater::spawn_checker(handle.clone());
            update_cleanup::spawn(handle.clone());
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            let app = window.app_handle();
            let s = app
                .state::<AppState>()
                .settings
                .lock()
                .map(|s| s.clone())
                .unwrap_or_default();
            match event {
                WindowEvent::CloseRequested { api, .. } if s.close_to_tray => {
                    api.prevent_close();
                    let _ = window.hide();
                }
                WindowEvent::Resized(_)
                    if s.minimize_to_tray && window.is_minimized().unwrap_or(false) =>
                {
                    let _ = window.hide();
                }
                _ => {}
            }
        })
        .build(tauri::generate_context!());
    let app = match app {
        Ok(a) => a,
        Err(e) => {
            portable::startup_failed(&e.to_string());
            return;
        }
    };
    app.run(|app, event| {
        if let tauri::RunEvent::ExitRequested { .. } = event {
            // Save a fight in progress before quitting.
            if let Some(st) = app.try_state::<AppState>() {
                let _ = st.engine.tx.send(Cmd::EndFight);
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
        }
    });
}
