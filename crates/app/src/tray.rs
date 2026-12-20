//! Tray icon: left click shows the window; menu with Show/Hide, End fight,
//! Check for updates and Quit. While damage is being read (Diablo IV in
//! front and capture running), the icon shows a red recording dot.

use crate::engine::Cmd;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Manager};

pub fn create(app: &AppHandle) -> tauri::Result<()> {
    let toggle = MenuItem::with_id(app, "toggle", "Show / hide window", true, None::<&str>)?;
    let end = MenuItem::with_id(app, "end", "End fight and save", true, None::<&str>)?;
    let update = MenuItem::with_id(app, "update", "Check for updates", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Exit", true, None::<&str>)?;
    let sep = PredefinedMenuItem::separator(app)?;
    let menu = Menu::with_items(app, &[&toggle, &end, &update, &sep, &quit])?;
    let mut b = TrayIconBuilder::with_id("main")
        .tooltip("D4 DPS")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, e| match e.id().as_ref() {
            "toggle" => crate::toggle_main(app),
            "end" => {
                let _ = app.state::<crate::AppState>().engine.tx.send(Cmd::EndFight);
            }
            "update" => {
                // The Settings view runs the check and shows the result.
                crate::show_main(app);
                let _ = app.emit("check-updates", ());
            }
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, e| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = e
            {
                crate::show_main(tray.app_handle());
            }
        });
    let idle = app.default_window_icon().map(|i| i.clone().to_owned());
    if let Some(icon) = &idle {
        b = b.icon(icon.clone());
    }
    let tray = b.build(app)?;
    let capturing = tauri::image::Image::from_bytes(include_bytes!("../icons/tray-capturing.png"))?;
    let app = app.clone();
    std::thread::Builder::new()
        .name("tray-state".into())
        .spawn(move || {
            let mut shown = false;
            loop {
                std::thread::sleep(std::time::Duration::from_millis(500));
                let live = app
                    .try_state::<crate::AppState>()
                    .and_then(|st| st.engine.live.lock().ok().map(|l| l.capturing))
                    .unwrap_or(false);
                let on = live && crate::overlay::game_in_front();
                if on != shown {
                    shown = on;
                    let icon = if on {
                        Some(capturing.clone())
                    } else {
                        idle.clone()
                    };
                    let _ = tray.set_icon(icon);
                    let _ = tray.set_tooltip(Some(if on {
                        "D4 DPS (reading damage)"
                    } else {
                        "D4 DPS"
                    }));
                }
            }
        })
        .ok();
    Ok(())
}
