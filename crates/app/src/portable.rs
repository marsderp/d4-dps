//! Portable mode: the app runs from any folder without an installer.
//!
//! The same .exe is shipped inside the .msi and on its own. It is portable
//! when it does not run from Program Files. Then settings, markers and
//! sessions live in a `data` folder next to the exe, and updates replace the
//! exe in place (signature checked by the updater plugin) and relaunch it.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// `data` next to the exe when running portable.
pub fn data_dir() -> Option<&'static Path> {
    static DIR: OnceLock<Option<PathBuf>> = OnceLock::new();
    DIR.get_or_init(detect).as_deref()
}

pub fn is_portable() -> bool {
    data_dir().is_some()
}

fn detect() -> Option<PathBuf> {
    if cfg!(debug_assertions) || !cfg!(windows) {
        return None;
    }
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?;
    let lower = dir.to_string_lossy().to_lowercase();
    for var in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
        if let Ok(p) = std::env::var(var)
            && !p.is_empty()
            && lower.starts_with(&p.to_lowercase())
        {
            return None;
        }
    }
    let data = dir.join("data");
    std::fs::create_dir_all(&data).ok()?;
    Some(data)
}

/// First portable start: bring over settings and sessions from an earlier
/// installed copy (the MSI keeps them in AppData).
pub fn migrate(from: &[PathBuf], to: &Path) {
    let empty = std::fs::read_dir(to)
        .map(|mut d| d.next().is_none())
        .unwrap_or(false);
    if !empty {
        return;
    }
    for src in from {
        if src.is_dir() && src != to {
            let _ = copy_dir(src, to);
        }
    }
}

fn copy_dir(src: &Path, dst: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dst)?;
    for e in std::fs::read_dir(src)? {
        let e = e?;
        let name = e.file_name();
        // WebView2's own cache is not ours to move.
        if name == "EBWebView" {
            continue;
        }
        let target = dst.join(&name);
        if e.file_type()?.is_dir() {
            copy_dir(&e.path(), &target)?;
        } else if !target.exists() {
            std::fs::copy(e.path(), &target)?;
        }
    }
    Ok(())
}

fn old_exe(exe: &Path) -> PathBuf {
    exe.with_extension("exe.old")
}

/// Swap the running exe for `bytes` (already verified). Windows lets a
/// running exe be renamed, not overwritten, so the old one moves aside and
/// is deleted on the next start.
pub fn replace_exe(bytes: &[u8]) -> std::io::Result<PathBuf> {
    let exe = std::env::current_exe()?;
    let new = exe.with_extension("exe.new");
    std::fs::write(&new, bytes)?;
    let old = old_exe(&exe);
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&exe, &old)?;
    if let Err(e) = std::fs::rename(&new, &exe) {
        let _ = std::fs::rename(&old, &exe);
        return Err(e);
    }
    Ok(exe)
}

const AFTER_UPDATE: &str = "--after-update=";

/// Start the new exe. It waits for this process to exit before it starts
/// (single-instance would otherwise hand off to us and quit).
pub fn spawn_new(exe: &Path) -> std::io::Result<()> {
    let mut args: Vec<String> = std::env::args()
        .skip(1)
        .filter(|a| !a.starts_with(AFTER_UPDATE) && a != "--minimized")
        .collect();
    args.push(format!("{AFTER_UPDATE}{}", std::process::id()));
    std::process::Command::new(exe).args(args).spawn()?;
    Ok(())
}

/// Call first thing in `run()`: after an update, wait for the old process to
/// exit, then delete the old exe.
pub fn on_start() {
    let pid = std::env::args().find_map(|a| {
        a.strip_prefix(AFTER_UPDATE)
            .and_then(|p| p.parse::<u32>().ok())
    });
    if let Some(pid) = pid {
        wait_for(pid);
    }
    if is_portable()
        && let Ok(exe) = std::env::current_exe()
    {
        let old = old_exe(&exe);
        for _ in 0..10 {
            if !old.exists() || std::fs::remove_file(&old).is_ok() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
    }
}

#[cfg(windows)]
fn wait_for(pid: u32) {
    use windows::Win32::Foundation::CloseHandle;
    use windows::Win32::System::Threading::{
        OpenProcess, PROCESS_SYNCHRONIZE, WaitForSingleObject,
    };
    unsafe {
        if let Ok(h) = OpenProcess(PROCESS_SYNCHRONIZE, false, pid) {
            let _ = WaitForSingleObject(h, 15_000);
            let _ = CloseHandle(h);
        }
    }
}

#[cfg(not(windows))]
fn wait_for(_pid: u32) {}

/// Shown when the app cannot start, most likely because WebView2 is missing
/// (it ships with Windows 11 and current Windows 10; the .msi installs it).
pub fn startup_failed(err: &str) {
    #[cfg(windows)]
    {
        use windows::Win32::UI::WindowsAndMessaging::{MB_ICONERROR, MB_OK, MessageBoxW};
        use windows::core::HSTRING;
        let text = format!(
            "D4 DPS could not start.\n\n{err}\n\nIt needs the Microsoft Edge WebView2 Runtime. Get it from https://developer.microsoft.com/microsoft-edge/webview2/ or use the .msi installer, which includes it."
        );
        unsafe {
            MessageBoxW(
                None,
                &HSTRING::from(text),
                &HSTRING::from("D4 DPS"),
                MB_OK | MB_ICONERROR,
            );
        }
    }
    eprintln!("startup failed: {err}");
}
