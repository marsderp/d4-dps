//! Calibration / configuration. Everything resolution dependent is expressed
//! relative to a 1080p reference and scaled by `height / 1080 * ui_scale`.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// An HSV range used to classify a pixel as part of damage text.
/// h in degrees [0,360), s and v in [0,1]. If h_min > h_max the range wraps.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ColorClass {
    pub name: String,
    pub h_min: f32,
    pub h_max: f32,
    pub s_min: f32,
    pub s_max: f32,
    pub v_min: f32,
    pub v_max: f32,
    /// Count numbers of this color. Off: the color is ignored entirely.
    #[serde(default = "yes")]
    pub count: bool,
}

impl ColorClass {
    /// A looser copy used to keep thin strokes connected.
    pub fn weak(&self) -> ColorClass {
        let mut w = self.clone();
        if self.s_max > 0.2 {
            w.h_min = (self.h_min - 3.0).rem_euclid(360.0);
            w.h_max = (self.h_max + 3.0).rem_euclid(360.0);
            w.s_min = self.s_min * 0.8;
        }
        w.v_min = self.v_min * 0.85;
        w
    }

    pub fn matches(&self, h: f32, s: f32, v: f32) -> bool {
        if s < self.s_min || s > self.s_max || v < self.v_min || v > self.v_max {
            return false;
        }
        if self.s_max <= 0.2 {
            return true; // achromatic class: hue meaningless
        }
        if self.h_min <= self.h_max {
            h >= self.h_min && h <= self.h_max
        } else {
            h >= self.h_min || h <= self.h_max
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Config {
    /// UI scale from the game's settings (1.0 = 100%).
    pub ui_scale: f32,
    /// Region of interest as fractions of the screen: x, y, w, h.
    pub roi: [f32; 4],
    /// Digit glyph height in px at 1080p and ui_scale 1.0 (min, max).
    /// Numbers pop in with a scale animation, so the range is wide.
    pub glyph_height_ref: [f32; 2],
    /// Max horizontal gap between glyphs of one number, as a fraction of glyph height.
    pub max_gap_frac: f32,
    /// Max template distance (0..1, fraction of mismatching cells) to accept a glyph.
    pub max_glyph_dist: f32,
    /// Only accept numbers with a K/M/B/T/Q suffix. Endgame hits always have
    /// one, and this drops fragments of partly covered numbers ("2", "112").
    /// Turn off for low-level characters whose hits are below 1000.
    #[serde(default = "yes")]
    /// true: the game abbreviates damage ("92.4B"), so a number without a
    /// suffix is a fragment and ignored. false: the game shows full numbers
    /// ("104,676,656"), read exactly.
    pub require_suffix: bool,
    /// Minimum characters in a reading, suffix and dot included. 3 drops
    /// two-character fragments like "7T" of a covered "2.7T".
    #[serde(default = "default_min_chars")]
    pub min_chars: usize,
    pub colors: Vec<ColorClass>,
    /// Directory of glyph templates (0.png..9.png, dot.png, K.png, M.png, B.png, T.png, Q.png).
    /// If missing, the built-in synthetic font is used (only good for replay tests).
    pub templates_dir: Option<String>,
    pub tracker: TrackerConfig,
    /// Rolling DPS window in seconds.
    pub dps_window_s: f32,
    /// A combat session ends after this many seconds without a hit.
    #[serde(default = "default_idle")]
    pub session_idle_s: f32,
    /// Sessions shorter than this are not saved.
    #[serde(default = "default_min_session")]
    pub min_session_s: f32,
}

fn default_min_chars() -> usize {
    3
}
fn default_idle() -> f32 {
    10.0
}
fn default_min_session() -> f32 {
    3.0
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TrackerConfig {
    /// A track must be seen this many frames before it counts (filters flicker misreads).
    pub min_hits: u32,
    /// Drop a track if unseen this long.
    pub max_missing_ms: f32,
    /// Max movement between consecutive sightings as a multiple of glyph height
    /// per 16.7 ms frame (scaled by elapsed time).
    pub gate_per_frame: f32,
    /// A track older than this is closed even if still visible (stuck text guard).
    pub max_age_ms: f32,
}

fn yes() -> bool {
    true
}

impl Default for Config {
    fn default() -> Self {
        Self {
            ui_scale: 1.0,
            roi: [0.12, 0.0, 0.76, 0.86],
            glyph_height_ref: [10.0, 48.0],
            max_gap_frac: 0.8,
            max_glyph_dist: 0.22,
            require_suffix: true,
            min_chars: 3,
            colors: vec![
                // Normal damage (pale yellow). Measured on 3440x1440
                // screenshots (hue 49-54, fading to RGB(193,176,101)) and a
                // 1440p Pit recording (hue 56-58 median, BT.709 decode).
                ColorClass {
                    name: "normal".into(),
                    h_min: 42.0,
                    h_max: 64.0,
                    s_min: 0.25,
                    s_max: 0.68,
                    v_min: 0.55,
                    v_max: 1.0,
                    count: true,
                },
                // Saturated orange-yellow, seen once in the Pit recording
                // ("136B", about RGB(243,179,42), hue 34).
                ColorClass {
                    name: "critical".into(),
                    h_min: 22.0,
                    h_max: 42.0,
                    s_min: 0.55,
                    s_max: 1.0,
                    v_min: 0.75,
                    v_max: 1.0,
                    count: true,
                },
                // Unconfirmed: in the Pit recording vulnerable hits are
                // normal yellow numbers under a "Vulnerable" label.
                ColorClass {
                    name: "vulnerable".into(),
                    h_min: 265.0,
                    h_max: 310.0,
                    s_min: 0.35,
                    s_max: 1.0,
                    v_min: 0.60,
                    v_max: 1.0,
                    count: true,
                },
                // White/grey numbers ("2,556k", "1,347M"): source unclear
                // (party member, pet or DoT). Off by default.
                ColorClass {
                    name: "white".into(),
                    h_min: 0.0,
                    h_max: 360.0,
                    s_min: 0.0,
                    s_max: 0.12,
                    v_min: 0.80,
                    v_max: 1.0,
                    count: false,
                },
            ],
            templates_dir: None,
            tracker: TrackerConfig {
                min_hits: 4,
                max_missing_ms: 120.0,
                gate_per_frame: 1.2,
                max_age_ms: 2500.0,
            },
            dps_window_s: 5.0,
            session_idle_s: 10.0,
            min_session_s: 3.0,
        }
    }
}

impl Config {
    pub fn load_or_default(path: Option<&Path>) -> Result<Self> {
        match path {
            Some(p) if p.exists() => {
                let s = std::fs::read_to_string(p)
                    .with_context(|| format!("reading {}", p.display()))?;
                Ok(serde_json::from_str(&s).with_context(|| format!("parsing {}", p.display()))?)
            }
            _ => Ok(Self::default()),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        std::fs::write(path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }

    /// Pixel scale factor for a given screen height.
    pub fn scale(&self, screen_h: u32) -> f32 {
        screen_h as f32 / 1080.0 * self.ui_scale
    }

    pub fn glyph_height_px(&self, screen_h: u32) -> (f32, f32) {
        let s = self.scale(screen_h);
        (self.glyph_height_ref[0] * s, self.glyph_height_ref[1] * s)
    }

    /// ROI in pixels: (x, y, w, h), clamped to the frame.
    pub fn roi_px(&self, w: u32, h: u32) -> (u32, u32, u32, u32) {
        let x = (self.roi[0] * w as f32) as u32;
        let y = (self.roi[1] * h as f32) as u32;
        let rw = ((self.roi[2] * w as f32) as u32).min(w - x.min(w));
        let rh = ((self.roi[3] * h as f32) as u32).min(h - y.min(h));
        (x, y, rw, rh)
    }
}
