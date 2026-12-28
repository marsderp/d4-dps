//! In-game overlay: a small transparent window that shows "DPS: #.## M".
//! It is click-through, never takes focus, is left out of screen capture
//! (so the meter never reads its own text), and is shown only while
//! Diablo IV is the foreground window (and, by default, a fight is on). D4 must run borderless windowed:
//! exclusive fullscreen draws over every other window.
//!
//! Placement is relative to the game window and scales with its height, so
//! it lands in the same spot on 16:9, 21:9 and 32:9 screens. Default is top
//! left, because the minimap is top right.

use crate::settings::Settings;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{AppHandle, Emitter, Manager, PhysicalPosition};

static ENABLED: AtomicBool = AtomicBool::new(true);
static HIDE_IDLE: AtomicBool = AtomicBool::new(true);
static IN_FIGHT: AtomicBool = AtomicBool::new(false);
static KEEP_SUMMARY: AtomicBool = AtomicBool::new(true);
/// A session was saved in this app run, so there is a run to summarize.
static HAS_SUMMARY: AtomicBool = AtomicBool::new(false);
/// The post-run summary is on screen right now.
static SUMMARY_SHOWN: AtomicBool = AtomicBool::new(false);

pub fn set_has_summary(v: bool) {
    HAS_SUMMARY.store(v, Ordering::Relaxed);
}

/// The overlay shows the last run's summary (with its "press F9 to review"
/// hint), so the toggle hotkey should open that session.
pub fn summary_shown() -> bool {
    SUMMARY_SHOWN.load(Ordering::Relaxed)
}

/// Called by the engine about 10 times a second. A fight lasts until the
/// session's idle cutoff (a whole Pit, Tower or Echoing Hatred run).
pub fn set_in_fight(v: bool) {
    IN_FIGHT.store(v, Ordering::Relaxed);
}
static POSITION: Mutex<String> = Mutex::new(String::new());

pub fn setup(app: &AppHandle, s: &Settings) {
    let Some(w) = app.get_webview_window("overlay") else {
        return;
    };
    // Aborts on Linux while the window is hidden; only a development build runs there.
    #[cfg(windows)]
    let _ = w.set_ignore_cursor_events(true);
    let _ = w.set_skip_taskbar(true);
    #[cfg(windows)]
    win::prepare(&w);
    apply_settings(app, s);
    let app = app.clone();
    std::thread::Builder::new()
        .name("overlay-watch".into())
        .spawn(move || watch(app))
        .ok();
}

pub fn apply_settings(app: &AppHandle, s: &Settings) {
    ENABLED.store(s.overlay_enabled, Ordering::Relaxed);
    HIDE_IDLE.store(s.overlay_hide_idle, Ordering::Relaxed);
    KEEP_SUMMARY.store(s.overlay_keep_summary, Ordering::Relaxed);
    if let Ok(mut p) = POSITION.lock() {
        *p = s.overlay_position.clone();
    }
    // The page applies opacity itself.
    let _ = app.emit_to("overlay", "overlay-settings", s.overlay_opacity);
    if !s.overlay_enabled
        && let Some(w) = app.get_webview_window("overlay")
    {
        hide(&w);
    }
}

/// Hides the overlay. On Windows this goes through the Win32 call, because
/// the overlay is shown with ShowWindow(SW_SHOWNOACTIVATE), which Tauri does
/// not track: Tauri's own hide() then thinks the window is already hidden
/// and does nothing, which left the overlay up over other apps.
fn hide(w: &tauri::WebviewWindow) {
    #[cfg(windows)]
    win::hide(w);
    #[cfg(not(windows))]
    let _ = w.hide();
}

/// Whether the overlay window is on screen, as Windows sees it.
fn is_visible(w: &tauri::WebviewWindow) -> bool {
    #[cfg(windows)]
    {
        win::is_visible(w)
    }
    #[cfg(not(windows))]
    {
        w.is_visible().unwrap_or(false)
    }
}

/// Where the overlay goes inside a game window `(x, y, w, h)` in pixels.
pub fn place(pos: &str, game: (i32, i32, i32, i32), size: (i32, i32)) -> (i32, i32) {
    let (gx, gy, gw, gh) = game;
    let m = (gh as f32 * 0.02) as i32; // margin scales with the game height
    let x = match pos {
        p if p.ends_with("right") => gx + gw - size.0 - m,
        p if p.ends_with("center") => gx + (gw - size.0) / 2,
        _ => gx + m,
    };
    let y = if pos.starts_with("bottom") {
        gy + gh - size.1 - m * 4
    } else {
        gy + m
    };
    (x, y)
}

/// Diablo IV is the foreground window (updated 4 times a second).
static GAME_FRONT: AtomicBool = AtomicBool::new(false);

pub fn game_in_front() -> bool {
    GAME_FRONT.load(Ordering::Relaxed)
}

/// Center of the Diablo IV window, last time it was in the foreground.
static GAME_CENTER: Mutex<Option<(i32, i32)>> = Mutex::new(None);

pub fn game_center() -> Option<(i32, i32)> {
    GAME_CENTER.lock().ok().and_then(|g| *g)
}

fn watch(app: AppHandle) {
    let mut shown = false;
    let mut last_rect = (0, 0, 0, 0);
    loop {
        std::thread::sleep(Duration::from_millis(250));
        let Some(w) = app.get_webview_window("overlay") else {
            continue;
        };
        let in_fight = IN_FIGHT.load(Ordering::Relaxed);
        let summary = !in_fight
            && KEEP_SUMMARY.load(Ordering::Relaxed)
            && HAS_SUMMARY.load(Ordering::Relaxed);
        let wanted = ENABLED.load(Ordering::Relaxed)
            && (!HIDE_IDLE.load(Ordering::Relaxed) || in_fight || summary);
        let fg = game_window_rect();
        SUMMARY_SHOWN.store(wanted && summary && fg.is_some(), Ordering::Relaxed);
        GAME_FRONT.store(fg.is_some(), Ordering::Relaxed);
        if let Some((x, y, gw, gh)) = fg
            && let Ok(mut c) = GAME_CENTER.lock()
        {
            *c = Some((x + gw / 2, y + gh / 2));
        }
        let game = if wanted { fg } else { None };
        match game {
            Some(rect) => {
                let pos = POSITION.lock().map(|p| p.clone()).unwrap_or_default();
                if rect != last_rect || !shown {
                    let size = w
                        .outer_size()
                        .map(|s| (s.width as i32, s.height as i32))
                        .unwrap_or((280, 84));
                    let (x, y) = place(&pos, rect, size);
                    let _ = w.set_position(PhysicalPosition::new(x, y));
                    last_rect = rect;
                }
                if !shown {
                    #[cfg(windows)]
                    win::show_no_activate(&w);
                    #[cfg(not(windows))]
                    let _ = w.show();
                    shown = true;
                }
            }
            // Checked every tick, not only on the change, so the overlay can
            // never stay up while another window is in front.
            None => {
                if shown || is_visible(&w) {
                    hide(&w);
                }
                shown = false;
            }
        }
    }
}

/// Whether Diablo IV is running at all (`None`: unknown, or not Windows).
pub fn game_running() -> Option<bool> {
    #[cfg(windows)]
    {
        win::game_running()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// The game window's rectangle when Diablo IV is in the foreground.
fn game_window_rect() -> Option<(i32, i32, i32, i32)> {
    #[cfg(windows)]
    {
        win::foreground_d4()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

#[cfg(windows)]
mod win {
    use windows::Win32::Foundation::{CloseHandle, HWND, RECT};
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        GWL_EXSTYLE, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect,
        GetWindowThreadProcessId, IsWindowVisible, SW_HIDE, SW_SHOWNOACTIVATE,
        SetWindowDisplayAffinity, SetWindowLongPtrW, ShowWindow, WDA_EXCLUDEFROMCAPTURE,
        WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TRANSPARENT,
    };
    use windows::core::PWSTR;

    const GAME_EXE: &str = "diablo iv.exe";

    fn hwnd(w: &tauri::WebviewWindow) -> Option<HWND> {
        w.hwnd().ok().map(|h| HWND(h.0 as _))
    }

    pub fn prepare(w: &tauri::WebviewWindow) {
        let Some(h) = hwnd(w) else { return };
        unsafe {
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE);
            let add =
                (WS_EX_TRANSPARENT.0 | WS_EX_LAYERED.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0)
                    as isize;
            SetWindowLongPtrW(h, GWL_EXSTYLE, ex | add);
            // Keep the overlay out of Desktop Duplication (Windows 10 2004+).
            let _ = SetWindowDisplayAffinity(h, WDA_EXCLUDEFROMCAPTURE);
        }
    }

    pub fn show_no_activate(w: &tauri::WebviewWindow) {
        if let Some(h) = hwnd(w) {
            unsafe {
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
            }
        }
    }

    pub fn hide(w: &tauri::WebviewWindow) {
        if let Some(h) = hwnd(w) {
            unsafe {
                let _ = ShowWindow(h, SW_HIDE);
            }
        }
    }

    pub fn is_visible(w: &tauri::WebviewWindow) -> bool {
        hwnd(w).is_some_and(|h| unsafe { IsWindowVisible(h).as_bool() })
    }

    fn is_game(pid: u32) -> bool {
        unsafe {
            let Ok(proc) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
                return false;
            };
            let mut buf = [0u16; 512];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(
                proc,
                PROCESS_NAME_WIN32,
                PWSTR(buf.as_mut_ptr()),
                &mut len,
            )
            .is_ok();
            let _ = CloseHandle(proc);
            ok && String::from_utf16_lossy(&buf[..len as usize])
                .to_lowercase()
                .ends_with(GAME_EXE)
        }
    }

    /// Whether a Diablo IV process exists (`None` if the list failed).
    pub fn game_running() -> Option<bool> {
        let mut pids = vec![0u32; 4096];
        let mut needed = 0u32;
        unsafe {
            windows::Win32::System::ProcessStatus::EnumProcesses(
                pids.as_mut_ptr(),
                (pids.len() * 4) as u32,
                &mut needed,
            )
            .ok()?;
        }
        let n = (needed as usize / 4).min(pids.len());
        Some(pids[..n].iter().any(|&p| p != 0 && is_game(p)))
    }

    pub fn foreground_d4() -> Option<(i32, i32, i32, i32)> {
        unsafe {
            let fg = GetForegroundWindow();
            if fg.0.is_null() {
                return None;
            }
            let mut pid = 0u32;
            GetWindowThreadProcessId(fg, Some(&mut pid));
            if pid == 0 {
                return None;
            }
            if !is_game(pid) {
                return None;
            }
            let mut r = RECT::default();
            GetWindowRect(fg, &mut r).ok()?;
            Some((r.left, r.top, r.right - r.left, r.bottom - r.top))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::place;

    #[test]
    fn top_left_default_scales_with_height() {
        assert_eq!(place("top-left", (0, 0, 3440, 1440), (280, 84)), (28, 28));
        assert_eq!(place("top-left", (0, 0, 1920, 1080), (280, 84)), (21, 21));
        assert_eq!(
            place("top-right", (0, 0, 3440, 1440), (280, 84)),
            (3440 - 280 - 28, 28)
        );
    }
}
