//! App settings, kept as `settings.json` in the app config dir.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Capture the monitor Diablo IV is on (follows the game window).
    pub monitor_auto: bool,
    /// Capture index used when `monitor_auto` is off.
    pub monitor: u32,
    pub ui_scale: f32,
    pub session_idle_s: f32,
    pub rolling_window_s: f32,
    pub min_session_s: f32,
    pub overlay_enabled: bool,
    /// top-right, top-left, top-center, bottom-right, bottom-left
    pub overlay_position: String,
    pub overlay_opacity: f32,
    /// Show the overlay only while a fight is going on.
    pub overlay_hide_idle: bool,
    /// After a fight, keep the overlay up with that run's summary and DPS
    /// sparkline until the next fight starts.
    pub overlay_keep_summary: bool,
    pub hotkey_toggle: String,
    pub hotkey_end_fight: String,
    pub open_on_startup: bool,
    pub start_minimized: bool,
    pub close_to_tray: bool,
    pub minimize_to_tray: bool,
    pub check_updates: bool,
    /// Count white (plain) damage numbers. On by default: in high-end builds
    /// white numbers can be the biggest hits.
    pub count_white: bool,
    /// The game shows full damage numbers ("104,676,656") instead of
    /// abbreviated ones ("104.6M").
    pub full_numbers: bool,
    /// Debug: save the screen crop and parsed value of every counted hit
    /// to `hit_snapshots` in the data folder.
    pub hit_snapshots: bool,
    /// HUD area saved by "Teach this activity": x is the distance from the
    /// right screen edge, and all values are fractions of the screen height,
    /// so it works on 16:9, 21:9 and 32:9 alike.
    pub activity_roi: [f32; 4],
    /// Settings file format. Missing in files written before 0.4.0.
    pub version: u32,
}

const SETTINGS_VERSION: u32 = 1;

impl Default for Settings {
    fn default() -> Self {
        Self {
            monitor_auto: true,
            monitor: 0,
            ui_scale: 1.0,
            session_idle_s: 10.0,
            rolling_window_s: 5.0,
            min_session_s: 3.0,
            overlay_enabled: true,
            overlay_position: "top-left".into(),
            overlay_opacity: 0.88,
            overlay_hide_idle: true,
            overlay_keep_summary: true,
            hotkey_toggle: "F9".into(),
            hotkey_end_fight: "F10".into(),
            open_on_startup: false,
            start_minimized: true,
            close_to_tray: true,
            minimize_to_tray: true,
            check_updates: true,
            count_white: true,
            full_numbers: false,
            hit_snapshots: false,
            // The activity tracker under the minimap (measured on 21:9).
            activity_roi: [0.01, 0.23, 0.30, 0.14],
            version: SETTINGS_VERSION,
        }
    }
}

impl Settings {
    pub fn path(dir: &Path) -> PathBuf {
        dir.join("settings.json")
    }

    pub fn load(dir: &Path) -> Self {
        std::fs::read_to_string(Self::path(dir))
            .ok()
            .and_then(|s| Self::parse(&s))
            .unwrap_or_default()
    }

    fn parse(text: &str) -> Option<Self> {
        let v: serde_json::Value = serde_json::from_str(text).ok()?;
        let old = v.get("version").and_then(|x| x.as_u64()).unwrap_or(0) as u32;
        let mut s: Self = serde_json::from_value(v).ok()?;
        // 0 -> 1: "Count white numbers" became on by default.
        if old < 1 {
            s.count_white = true;
        }
        s.version = SETTINGS_VERSION;
        Some(s)
    }

    pub fn save(&self, dir: &Path) -> anyhow::Result<()> {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join("settings.json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, Self::path(dir))?;
        Ok(())
    }

    /// The core pipeline config: `calibration.json` (from the CLI's
    /// `calibrate --write`) if present, with these settings on top.
    pub fn core_config(&self, dir: &Path) -> d4dps_core::Config {
        let mut c = d4dps_core::Config::load_or_default(Some(&dir.join("calibration.json")))
            .unwrap_or_default();
        c.ui_scale = self.ui_scale;
        c.session_idle_s = self.session_idle_s;
        c.dps_window_s = self.rolling_window_s;
        c.min_session_s = self.min_session_s;
        c.require_suffix = !self.full_numbers;
        for cls in c.colors.iter_mut().filter(|k| k.name == "white") {
            cls.count = self.count_white;
        }
        if c.templates_dir.is_none() && dir.join("templates").join("0.png").exists() {
            c.templates_dir = Some(dir.join("templates").to_string_lossy().into_owned());
        }
        c
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_file_turns_white_on() {
        let s = Settings::parse(r#"{"countWhite": false, "monitor": 1}"#).unwrap();
        assert!(s.count_white);
        assert_eq!(s.monitor, 1);
        assert_eq!(s.version, SETTINGS_VERSION);
    }

    #[test]
    fn current_file_keeps_choice() {
        let s = Settings::parse(r#"{"countWhite": false, "version": 1}"#).unwrap();
        assert!(!s.count_white);
    }
}
