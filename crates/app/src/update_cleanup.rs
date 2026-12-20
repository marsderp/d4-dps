//! Removes the installers that in-app updates leave in `%TEMP%`
//! (tauri-plugin-updater 2.x, same scheme as nidi's `update_cleanup.rs`).
//!
//! On Windows the plugin downloads the `.msi` to
//! `%TEMP%\<product>-<version>-updater-<random>\` and keeps that folder on
//! purpose, because msiexec runs after the app exits. So every update leaves
//! one installer behind. The folder name is the plugin's own, so the name
//! alone proves it is ours. Nothing younger than an hour is touched (an
//! install may still be running), and nothing that holds the running exe.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tauri::AppHandle;

const FIRST_RUN: Duration = Duration::from_secs(90);
const RERUN: Duration = Duration::from_secs(60 * 60);
const MIN_AGE: Duration = Duration::from_secs(60 * 60);

/// Runs the cleanup 90 s after start and then hourly, on its own thread.
pub fn spawn(app: AppHandle) {
    let product = app.package_info().name.clone();
    std::thread::Builder::new()
        .name("update-cleanup".into())
        .spawn(move || {
            std::thread::sleep(FIRST_RUN);
            loop {
                for p in sweep(&product, &std::env::temp_dir(), MIN_AGE, SystemTime::now()) {
                    eprintln!("update cleanup: removed {}", p.display());
                }
                std::thread::sleep(RERUN);
            }
        })
        .ok();
}

/// Removes `<temp>/<product>-<version>-updater-<random>/` folders older than
/// `min_age`. Returns what it removed.
fn sweep(product: &str, temp: &Path, min_age: Duration, now: SystemTime) -> Vec<PathBuf> {
    let running = std::env::current_exe()
        .ok()
        .and_then(|p| p.canonicalize().ok());
    let Ok(rd) = std::fs::read_dir(temp) else {
        return Vec::new();
    };
    let mut removed = Vec::new();
    for e in rd.flatten() {
        let Some(name) = e.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        if !is_updater_dir(&name, product) {
            continue;
        }
        let path = e.path();
        let Ok(meta) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        // A symlink is never followed or removed.
        let old = meta.is_dir()
            && meta
                .modified()
                .ok()
                .and_then(|m| now.duration_since(m).ok())
                .is_some_and(|age| age >= min_age);
        let holds_exe = match (&running, path.canonicalize()) {
            (Some(exe), Ok(dir)) => exe.starts_with(dir),
            _ => true,
        };
        if old && !holds_exe && std::fs::remove_dir_all(&path).is_ok() {
            removed.push(path);
        }
    }
    removed
}

/// `<product>-<version>-updater-<random>`, version starting with a digit.
fn is_updater_dir(name: &str, product: &str) -> bool {
    let Some(rest) = name.strip_prefix(product).and_then(|r| r.strip_prefix('-')) else {
        return false;
    };
    let Some((version, random)) = rest.split_once("-updater-") else {
        return false;
    };
    version.starts_with(|c: char| c.is_ascii_digit())
        && !random.is_empty()
        && random.chars().all(|c| c.is_ascii_alphanumeric())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(is_updater_dir("D4DPS-0.3.0-updater-Ab12xY", "D4DPS"));
        assert!(!is_updater_dir("D4DPS-0.3.0-updater-", "D4DPS"));
        assert!(!is_updater_dir("D4DPS-beta-updater-abc", "D4DPS"));
        assert!(!is_updater_dir("Nidi-0.3.0-updater-abc", "D4DPS"));
        assert!(!is_updater_dir("D4DPS-0.3.0-updater-a/b", "D4DPS"));
    }

    #[test]
    fn removes_only_old_updater_dirs() {
        let root = std::env::temp_dir().join(format!("d4dps-cleanup-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for d in [
            "D4DPS-0.2.0-updater-abc123",
            "D4DPS-data",
            "Other-0.2.0-updater-abc",
        ] {
            std::fs::create_dir_all(root.join(d)).unwrap();
        }
        std::fs::write(root.join("D4DPS-0.2.0-updater-abc123/D4DPS.msi"), b"x").unwrap();
        // Too young: nothing goes.
        assert!(sweep("D4DPS", &root, Duration::from_secs(3600), SystemTime::now()).is_empty());
        // An hour later the updater folder goes, nothing else.
        let later = SystemTime::now() + Duration::from_secs(7200);
        let gone = sweep("D4DPS", &root, Duration::from_secs(3600), later);
        assert_eq!(gone, vec![root.join("D4DPS-0.2.0-updater-abc123")]);
        assert!(root.join("D4DPS-data").exists() && root.join("Other-0.2.0-updater-abc").exists());
        std::fs::remove_dir_all(&root).unwrap();
    }
}
