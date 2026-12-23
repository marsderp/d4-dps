//! Activity detection (Pit, Tower, Echoing Hatred, dummy...) by finding a
//! reference crop of a HUD element (tracker title, zone name) on screen.
//!
//! The HUD layout changes with resolution and aspect ratio, so a marker is
//! not tied to a spot: each check searches a wide part of the screen
//! (`region`, by default the right half, top 60%) at several scales. Once
//! found, the spot and scale are remembered and checked first next time, so
//! the steady-state cost is a small local match. A full search runs for one
//! marker per call (round robin), which keeps every call cheap enough for
//! the capture thread.
//!
//! A marker is `<dir>/<name>.json` plus `<dir>/<name>.png`, the reference crop.
//! `teach` makes both from the current screen.

use crate::frame::Frame;
use crate::glyph::GlyphSet;
use crate::readout::number_after;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Both halves of the boss marker must score this: "Slay the", not
/// "Slay enemies to summon a Guardian".
const BOSS_HALF: f32 = 0.7;

/// Crops are compared at this width (height keeps the aspect ratio).
const CMP_W: usize = 96;

/// Screen edge a HUD element is anchored to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Anchor {
    Left,
    Center,
    #[default]
    Right,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct MarkerSpec {
    pub name: String,
    /// Box the reference was taken from, `[x, y, w, h]` in screen heights;
    /// `x` is the distance from the anchor edge to the near edge of the box
    /// (for `center`, from the middle of the screen to the box's left edge).
    /// Only its size matters for detection (it sets the scale range).
    pub roi: [f32; 4],
    #[serde(default)]
    pub anchor: Anchor,
    /// Minimum normalized cross-correlation (-1..1) to count as a match.
    #[serde(default = "default_threshold")]
    pub threshold: f32,
    /// Part of the screen to search, `[x, y, w, h]` as fractions of the
    /// screen width and height.
    #[serde(default = "default_region")]
    pub region: [f32; 4],
    /// Smallest and largest size to try, relative to the taught size measured
    /// in screen heights.
    #[serde(default = "default_scales")]
    pub scales: [f32; 2],
    /// Whole run is one session: no idle cutoff while this marker shows
    /// (Pit, Tower, Echoing Hatred). Off for the training grounds.
    #[serde(default = "yes")]
    pub whole_run: bool,
    /// Not an activity: when this shows (the tracker's "Dungeon cleared"),
    /// the current whole run is over and its session ends right away.
    #[serde(default)]
    pub ends_run: bool,
    /// Not an activity: part of the in-game HUD (the statue beside the skill
    /// bar). Missing on loading screens, fades and cutscenes, which tells a
    /// floor change apart from leaving the run.
    #[serde(default)]
    pub hud: bool,
    /// Not an activity: a UI panel (inventory, with the blacksmith, vendor
    /// or stash beside it). Its gold total is the same khaki as damage
    /// numbers, so damage is not read while it is open.
    #[serde(default)]
    pub panel: bool,
    /// Not an activity: something to read or time, not a place.
    #[serde(default)]
    pub readout: Option<Readout>,
}

/// What a readout marker is for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Readout {
    /// The gargoyle beside the life globe; the globe sits at a fixed offset
    /// from it, measured in marker widths.
    LifeGlobe,
    /// "Pit Depth" / "Tower Floor" beside the clock; the floor number follows.
    Floor,
    /// "(Tier" in the tracker; the tier number follows.
    Tier,
    /// The start of the tracker's "Slay the <boss>" line.
    Boss,
    /// The skull over "You have died".
    Death,
}

/// Pit or Tower details read from one full frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RunInfo {
    pub floor: Option<u32>,
    pub tier: Option<u32>,
}

fn yes() -> bool {
    true
}

fn default_threshold() -> f32 {
    0.62
}

fn default_region() -> [f32; 4] {
    [0.5, 0.0, 0.5, 0.6]
}

fn default_scales() -> [f32; 2] {
    [0.6, 1.6]
}

/// Pixel rectangle `(x, y, w, h)` as floats.
pub type RectF = (f32, f32, f32, f32);

/// The spec's box in pixels for a HUD area starting at `ax` with width `aw`.
pub fn rect_px(roi: [f32; 4], anchor: Anchor, fh: f32, ax: f32, aw: f32) -> RectF {
    let (w, h) = (roi[2] * fh, roi[3] * fh);
    let x = match anchor {
        Anchor::Left => ax + roi[0] * fh,
        Anchor::Right => ax + aw - roi[0] * fh - w,
        Anchor::Center => ax + aw * 0.5 + roi[0] * fh,
    };
    (x, roi[1] * fh, w, h)
}

/// Convert a box given in pixels back to spec units for `anchor`.
pub fn roi_from_px(r: RectF, anchor: Anchor, fw: f32, fh: f32) -> [f32; 4] {
    let x = match anchor {
        Anchor::Left => r.0 / fh,
        Anchor::Right => (fw - r.0 - r.2) / fh,
        Anchor::Center => (r.0 - fw * 0.5) / fh,
    };
    [x, r.1 / fh, r.2 / fh, r.3 / fh]
}

pub struct Marker {
    pub spec: MarkerSpec,
    w: usize,
    h: usize,
    gray: Vec<f32>,
    /// Coarse copy of `gray` (zero mean) for the wide search.
    coarse: Vec<f32>,
    cw: usize,
    ch: usize,
    /// Where it was last found: pixel rect, for the quick local check.
    last: std::cell::Cell<Option<RectF>>,
}

/// Coarse template width for the wide search.
const COARSE_W: usize = 32;

impl Marker {
    /// An activity marker, not "Dungeon cleared", the HUD, a UI panel or a
    /// readout.
    fn is_activity(&self) -> bool {
        !self.spec.ends_run && !self.spec.hud && !self.spec.panel && self.spec.readout.is_none()
    }

    fn new(spec: MarkerSpec, w: usize, h: usize, gray: Vec<f32>) -> Self {
        let cw = COARSE_W.min(w);
        let ch = ((h * cw) as f32 / w as f32).round().max(3.0) as usize;
        let mut coarse = vec![0f32; cw * ch];
        for y in 0..ch {
            let (ya, yb) = (y * h / ch, ((y + 1) * h / ch).max(y * h / ch + 1));
            for x in 0..cw {
                let (xa, xb) = (x * w / cw, ((x + 1) * w / cw).max(x * w / cw + 1));
                let mut sum = 0f32;
                for yy in ya..yb {
                    for xx in xa..xb {
                        sum += gray[yy * w + xx];
                    }
                }
                coarse[y * cw + x] = sum / ((yb - ya) * (xb - xa)) as f32;
            }
        }
        zero_mean(&mut coarse);
        Self {
            spec,
            w,
            h,
            gray,
            coarse,
            cw,
            ch,
            last: Default::default(),
        }
    }

    /// Quick check around the last spot. Returns the score, or -1 when the
    /// marker has not been found yet.
    pub fn score_local(&self, frame: &Frame) -> f32 {
        let Some(r) = self.last.get() else {
            return -1.0;
        };
        let m = 0.15 * r.3.max(r.2 * 0.1);
        self.match_fine(frame, r, m).0
    }

    /// Score with the marker expected at `r` (moved by up to `margin` px),
    /// and where it matched best.
    pub fn score_at(&self, frame: &Frame, r: RectF, margin: f32) -> (f32, RectF) {
        self.match_fine(frame, r, margin)
    }

    /// Where the marker is, or `None` when it does not show.
    pub fn locate(&self, frame: &Frame) -> Option<RectF> {
        if self.score(frame) < self.spec.threshold {
            return None;
        }
        let r = self.last.get()?;
        let m = 0.15 * r.3.max(r.2 * 0.1);
        Some(self.match_fine(frame, r, m).1)
    }

    /// Lower score of the marker's left and right half at `r`. A line that
    /// shares only its first word scores well as a whole but not here.
    pub fn weaker_half(&self, frame: &Frame, r: RectF) -> f32 {
        let half = self.w / 2;
        let step = r.2 / self.w as f32;
        let score = |x0: usize, w: usize| {
            let mut t: Vec<f32> = (0..self.h)
                .flat_map(|y| &self.gray[y * self.w + x0..y * self.w + x0 + w])
                .copied()
                .collect();
            zero_mean(&mut t);
            // One template pixel of play each way.
            let area = (
                r.0 + (x0 as f32 - 1.0) * step,
                r.1 - step,
                (w + 2) as f32 * step,
                r.3 + 2.0 * step,
            );
            sample_gray(frame, area, w + 2, self.h + 2).map_or(-1.0, |img| {
                best_match(&img, w + 2, self.h + 2, &t, w, self.h).0
            })
        };
        score(0, half).min(score(half, self.w - half))
    }

    /// Full search over the region and scale range; remembers the best spot.
    pub fn score(&self, frame: &Frame) -> f32 {
        let local = self.score_local(frame);
        if local >= self.spec.threshold {
            return local;
        }
        let (best, rect) = self.search(frame, self.spec.scales);
        if best >= self.spec.threshold {
            self.last.set(Some(rect));
        }
        best
    }

    /// Size it was last found at, relative to the taught size.
    fn scale(&self, frame: &Frame) -> Option<f32> {
        Some(self.last.get()?.2 / (self.spec.roi[2] * frame.height as f32))
    }

    fn search(&self, frame: &Frame, scales: [f32; 2]) -> (f32, RectF) {
        let (fw, fh) = (frame.width as f32, frame.height as f32);
        let g = self.spec.region;
        let reg = (g[0] * fw, g[1] * fh, g[2] * fw, g[3] * fh);
        let (tw, th) = (self.spec.roi[2] * fh, self.spec.roi[3] * fh); // taught size in px
        let (mut best, mut best_rect) = (-1f32, (0.0, 0.0, 0.0, 0.0));
        let [smin, smax] = scales;
        let mut s = smin;
        while s <= smax * 1.001 {
            // Coarse pixels per screen pixel at this scale.
            let k = self.cw as f32 / (tw * s);
            let gw = (reg.2 * k) as usize;
            let gh = (reg.3 * k) as usize;
            if gw >= self.cw
                && gh >= self.ch
                && let Some(img) = sample_gray(frame, reg, gw, gh)
            {
                let (sc, ox, oy) = best_match(&img, gw, gh, &self.coarse, self.cw, self.ch);
                if sc > -1.0 {
                    let rect = (reg.0 + ox as f32 / k, reg.1 + oy as f32 / k, tw * s, th * s);
                    // Verify at full detail around the coarse hit, which
                    // also covers scales between the coarse steps.
                    let (fs, fr) = self.refine(frame, rect, 1.0 / k);
                    let _ = sc;
                    if fs > best {
                        best = fs;
                        best_rect = fr;
                    }
                }
            }
            s *= 1.12;
        }
        (best, best_rect)
    }

    fn refine(&self, frame: &Frame, r: RectF, cell: f32) -> (f32, RectF) {
        let mut best = (-1f32, r);
        for f in [0.95f32, 1.0, 1.05] {
            let rr = (
                r.0 - r.2 * (f - 1.0) * 0.5,
                r.1 - r.3 * (f - 1.0) * 0.5,
                r.2 * f,
                r.3 * f,
            );
            let got = self.match_fine(frame, rr, cell * 1.5);
            if got.0 > best.0 {
                best = got;
            }
        }
        best
    }

    /// Best full-detail correlation with `r` moved by up to `margin` pixels.
    fn match_fine(&self, frame: &Frame, r: RectF, margin: f32) -> (f32, RectF) {
        let (fw, fh) = (frame.width as f32, frame.height as f32);
        let k = self.w as f32 / r.2.max(1.0); // template px per screen px
        let bx0 = (r.0 - margin).max(0.0);
        let by0 = (r.1 - margin).max(0.0);
        let bx1 = (r.0 + r.2 + margin).min(fw);
        let by1 = (r.1 + r.3 + margin).min(fh);
        let big = (bx0, by0, bx1 - bx0, by1 - by0);
        let gw = (big.2 * k).round() as usize;
        let gh = (big.3 * k).round() as usize;
        if gw < self.w || gh < self.h {
            return (-1.0, r);
        }
        let Some(img) = sample_gray(frame, big, gw, gh) else {
            return (-1.0, r);
        };
        let mut t = self.gray.clone();
        zero_mean(&mut t);
        let (sc, ox, oy) = best_match(&img, gw, gh, &t, self.w, self.h);
        (sc, (bx0 + ox as f32 / k, by0 + oy as f32 / k, r.2, r.3))
    }
}

fn zero_mean(v: &mut [f32]) {
    let m = v.iter().sum::<f32>() / v.len().max(1) as f32;
    v.iter_mut().for_each(|x| *x -= m);
}

/// Normalized cross-correlation of zero-mean template `t` (tw x th) at every
/// position in `img` (gw x gh). Window sums come from integral images, so
/// each position costs one dot product. Returns (score, x, y).
fn best_match(
    img: &[f32],
    gw: usize,
    gh: usize,
    t: &[f32],
    tw: usize,
    th: usize,
) -> (f32, usize, usize) {
    let tn = t.iter().map(|x| x * x).sum::<f32>().sqrt();
    if tn < 1e-3 || gw < tw || gh < th {
        return (-1.0, 0, 0);
    }
    // Integral images of the image and its square (f64 for precision).
    let iw = gw + 1;
    let mut s1 = vec![0f64; iw * (gh + 1)];
    let mut s2 = vec![0f64; iw * (gh + 1)];
    for y in 0..gh {
        let (mut r1, mut r2) = (0f64, 0f64);
        for x in 0..gw {
            let v = img[y * gw + x] as f64;
            r1 += v;
            r2 += v * v;
            s1[(y + 1) * iw + x + 1] = s1[y * iw + x + 1] + r1;
            s2[(y + 1) * iw + x + 1] = s2[y * iw + x + 1] + r2;
        }
    }
    let n = (tw * th) as f64;
    let rect = |s: &[f64], x: usize, y: usize| {
        s[(y + th) * iw + x + tw] - s[y * iw + x + tw] - s[(y + th) * iw + x] + s[y * iw + x]
    };
    let mut best = (-1f32, 0, 0);
    for oy in 0..=gh - th {
        for ox in 0..=gw - tw {
            let sum = rect(&s1, ox, oy);
            let var = rect(&s2, ox, oy) - sum * sum / n;
            if var < 1.0 {
                continue;
            }
            let mut dot = 0f32;
            for y in 0..th {
                let row = &img[(oy + y) * gw + ox..(oy + y) * gw + ox + tw];
                let tr = &t[y * tw..(y + 1) * tw];
                dot += row.iter().zip(tr).map(|(a, b)| a * b).sum::<f32>();
            }
            let sc = dot / (var.sqrt() as f32 * tn);
            if sc > best.0 {
                best = (sc, ox, oy);
            }
        }
    }
    best
}

/// Sample a pixel rectangle (clamped to the frame) into an `out_w` x `out_h` gray grid.
fn sample_gray(frame: &Frame, r: RectF, out_w: usize, out_h: usize) -> Option<Vec<f32>> {
    let (fw, fh) = (frame.width as f32, frame.height as f32);
    let x0 = r.0.max(0.0);
    let y0 = r.1.max(0.0);
    let x1 = (r.0 + r.2).min(fw);
    let y1 = (r.1 + r.3).min(fh);
    if x1 - x0 < 1.0 || y1 - y0 < 1.0 || out_w == 0 || out_h == 0 {
        return None;
    }
    let (rw, rh) = (x1 - x0, y1 - y0);
    let (maxx, maxy) = (frame.width as usize - 1, frame.height as usize - 1);
    // Area average over each output cell, so the result barely depends on
    // the screen resolution.
    let mut g = vec![0f32; out_w * out_h];
    for oy in 0..out_h {
        let ya = (y0 + oy as f32 * rh / out_h as f32) as usize;
        let yb = ((y0 + (oy + 1) as f32 * rh / out_h as f32) as usize).max(ya + 1);
        for ox in 0..out_w {
            let xa = (x0 + ox as f32 * rw / out_w as f32) as usize;
            let xb = ((x0 + (ox + 1) as f32 * rw / out_w as f32) as usize).max(xa + 1);
            let (mut sum, mut n) = (0f32, 0f32);
            for sy in ya.min(maxy)..yb.min(maxy + 1) {
                let row = sy * frame.stride;
                for sx in xa.min(maxx)..xb.min(maxx + 1) {
                    let p = &frame.data[row + sx * 4..row + sx * 4 + 3];
                    sum += 0.114 * p[0] as f32 + 0.587 * p[1] as f32 + 0.299 * p[2] as f32;
                    n += 1.0;
                }
            }
            g[oy * out_w + ox] = if n > 0.0 { sum / n } else { 0.0 };
        }
    }
    Some(g)
}

#[derive(Default)]
pub struct ActivityDetector {
    pub markers: Vec<Marker>,
    /// Next marker to give a full search.
    turn: std::cell::Cell<usize>,
}

impl ActivityDetector {
    pub fn load_dir(dir: &Path) -> Result<Self> {
        let mut markers = Vec::new();
        let Ok(rd) = std::fs::read_dir(dir) else {
            return Ok(Self::default());
        };
        for e in rd.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) != Some("json") {
                continue;
            }
            let spec: MarkerSpec = serde_json::from_str(&std::fs::read_to_string(&p)?)
                .with_context(|| format!("{}", p.display()))?;
            let img = image::open(p.with_extension("png"))
                .with_context(|| format!("{}.png", spec.name))?
                .to_luma8();
            let (w, h) = (img.width() as usize, img.height() as usize);
            markers.push(Marker::new(
                spec,
                w,
                h,
                img.pixels().map(|p| p[0] as f32).collect(),
            ));
        }
        Ok(Self {
            markers,
            turn: Default::default(),
        })
    }

    /// Best matching activity above its threshold.
    pub fn detect(&self, frame: &Frame) -> Option<(&str, f32)> {
        self.detect_marker(frame)
            .map(|(m, s)| (m.spec.name.as_str(), s))
    }

    /// Every marker gets the quick local check; one marker per call (round
    /// robin) gets the full search. Use for live frames.
    pub fn detect_marker(&self, frame: &Frame) -> Option<(&Marker, f32)> {
        if self.markers.is_empty() {
            return None;
        }
        let t = self.turn.get() % self.markers.len();
        self.turn.set(t + 1);
        self.markers
            .iter()
            .enumerate()
            .filter(|(_, m)| m.is_activity())
            .map(|(i, m)| {
                (
                    m,
                    if i == t {
                        m.score(frame)
                    } else {
                        m.score_local(frame)
                    },
                )
            })
            .filter(|(m, s)| *s >= m.spec.threshold)
            .max_by(|a, b| a.1.total_cmp(&b.1))
    }

    /// True when a run-end marker ("Dungeon cleared") shows. Searched on
    /// every call, since it matters only while a run is held.
    pub fn run_ended(&self, frame: &Frame) -> bool {
        self.markers
            .iter()
            .filter(|m| m.spec.ends_run)
            .any(|m| m.score(frame) >= m.spec.threshold)
    }

    /// Whether a UI panel with a gold total (inventory) is open.
    pub fn panel_open(&self, frame: &Frame) -> bool {
        self.markers
            .iter()
            .filter(|m| m.spec.panel)
            .any(|m| m.score_local(frame) >= m.spec.threshold || m.score(frame) >= m.spec.threshold)
    }

    /// Whether the game HUD shows, or `None` without a HUD marker.
    pub fn hud_visible(&self, frame: &Frame) -> Option<bool> {
        let hud: Vec<_> = self.markers.iter().filter(|m| m.spec.hud).collect();
        if hud.is_empty() {
            return None;
        }
        Some(hud.iter().any(|m| m.score(frame) >= m.spec.threshold))
    }

    fn readouts(&self, kind: Readout) -> impl Iterator<Item = &Marker> {
        self.markers
            .iter()
            .filter(move |m| m.spec.readout == Some(kind))
    }

    /// Where the life globe's marker is, if it shows.
    pub fn life_globe(&self, frame: &Frame) -> Option<RectF> {
        self.readouts(Readout::LifeGlobe)
            .find_map(|m| m.locate(frame))
    }

    /// Take the life globe marker out, to track it on another thread.
    pub fn take_life_globe(&mut self) -> Option<Marker> {
        let i = self
            .markers
            .iter()
            .position(|m| m.spec.readout == Some(Readout::LifeGlobe))?;
        Some(self.markers.swap_remove(i))
    }

    /// The death screen shows.
    pub fn dead(&self, frame: &Frame) -> bool {
        self.readouts(Readout::Death)
            .any(|m| m.score(frame) >= m.spec.threshold)
    }

    /// Floor and tier of a Pit or Tower run.
    pub fn run_info(&self, frame: &Frame, digits: &GlyphSet) -> RunInfo {
        let number = |kind| {
            self.readouts(kind)
                .filter_map(|m| m.locate(frame))
                .find_map(|r| number_after(frame, r, digits))
        };
        RunInfo {
            floor: number(Readout::Floor),
            tier: number(Readout::Tier),
        }
    }

    /// Full search for every marker (tests, one-off screenshots).
    pub fn detect_full(&self, frame: &Frame) -> Option<(&str, f32)> {
        self.markers
            .iter()
            .filter(|m| m.is_activity())
            .map(|m| (m, m.score(frame)))
            .filter(|(m, s)| *s >= m.spec.threshold)
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(m, s)| (m.spec.name.as_str(), s))
    }
}

/// Watches the tracker for "Slay the <boss>". A boss can die within a second
/// or two, so this runs several times a second: it searches at the one size
/// the HUD is known to have, which takes a tenth of a full search.
pub struct BossWatch {
    boss: Marker,
    hud: Option<Marker>,
    /// Last searches over all sizes (ms, frame clock).
    boss_search: f64,
    hud_search: f64,
}

/// Time between searches over all sizes, with and without a known size.
const BOSS_SEARCH_MS: [f64; 2] = [5000.0, 1000.0];
const HUD_SEARCH_MS: f64 = 1000.0;

impl BossWatch {
    /// `None` without a boss marker.
    pub fn load_dir(dir: &Path) -> Result<Option<Self>> {
        let (mut boss, mut hud) = (None, None);
        for m in ActivityDetector::load_dir(dir)?.markers {
            if m.spec.readout == Some(Readout::Boss) {
                boss = Some(m);
            } else if m.spec.hud {
                hud = Some(m);
            }
        }
        Ok(boss.map(|boss| Self {
            boss,
            hud,
            boss_search: f64::NEG_INFINITY,
            hud_search: f64::NEG_INFINITY,
        }))
    }

    /// Whether the line shows, or `None` while the HUD is hidden, which says
    /// nothing about the fight.
    pub fn check(&mut self, frame: &Frame) -> Option<bool> {
        if self.at_last_spot(frame) {
            return Some(true);
        }
        // Without the line, only a visible HUD says that there is none.
        let absent = self.hud_visible(frame).then_some(false);
        let size = self
            .boss
            .scale(frame)
            .or_else(|| self.hud.as_ref()?.scale(frame));
        let every = BOSS_SEARCH_MS[size.is_none() as usize];
        let scales = if frame.t_ms - self.boss_search >= every {
            self.boss_search = frame.t_ms;
            self.boss.spec.scales
        } else if let Some(s) = size {
            [s, s]
        } else {
            return absent;
        };
        let (score, r) = self.boss.search(frame, scales);
        if score < self.boss.spec.threshold {
            return absent;
        }
        self.boss.last.set(Some(r));
        if self.boss.weaker_half(frame, r) >= BOSS_HALF {
            Some(true)
        } else {
            absent
        }
    }

    fn at_last_spot(&self, frame: &Frame) -> bool {
        let Some(r) = self.boss.last.get() else {
            return false;
        };
        let (score, r) = self.boss.match_fine(frame, r, 0.15 * r.3);
        score >= self.boss.spec.threshold && self.boss.weaker_half(frame, r) >= BOSS_HALF
    }

    fn hud_visible(&mut self, frame: &Frame) -> bool {
        let Some(hud) = &self.hud else {
            return true;
        };
        if hud.score_local(frame) >= hud.spec.threshold {
            return true;
        }
        if frame.t_ms - self.hud_search < HUD_SEARCH_MS {
            return false;
        }
        self.hud_search = frame.t_ms;
        hud.score(frame) >= hud.spec.threshold
    }
}

/// Save the current screen's `roi` (spec units, see [`MarkerSpec`]) as the
/// reference crop for `name`.
pub fn teach(frame: &Frame, name: &str, roi: [f32; 4], anchor: Anchor, dir: &Path) -> Result<()> {
    teach_with(
        frame,
        MarkerSpec {
            name: name.to_string(),
            roi,
            anchor,
            threshold: default_threshold(),
            region: default_region(),
            scales: default_scales(),
            whole_run: true,
            ends_run: false,
            hud: false,
            panel: false,
            readout: None,
        },
        dir,
    )
}

pub fn teach_with(frame: &Frame, spec: MarkerSpec, dir: &Path) -> Result<()> {
    let name = spec.name.clone();
    std::fs::create_dir_all(dir)?;
    let safe: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() { c } else { '_' })
        .collect();
    let fh = frame.height as f32;
    let r = rect_px(spec.roi, spec.anchor, fh, 0.0, frame.width as f32);
    let w = CMP_W;
    let h = ((r.3 / r.2 * CMP_W as f32).round() as usize).max(4);
    let g = sample_gray(frame, r, w, h).context("marker box is outside the screen")?;
    let img = image::GrayImage::from_fn(w as u32, h as u32, |x, y| {
        image::Luma([g[y as usize * w + x as usize] as u8])
    });
    img.save(dir.join(format!("{safe}.png")))?;
    std::fs::write(
        dir.join(format!("{safe}.json")),
        serde_json::to_string_pretty(&spec)?,
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::OwnedFrame;
    use crate::synth::draw_text;

    #[test]
    fn teaches_and_detects() {
        let dir = std::env::temp_dir().join(format!("d4dps-act-{}", std::process::id()));
        let roi = [0.08, 0.05, 0.26, 0.06];
        let mut pit = OwnedFrame::new(1920, 1080, 0.0);
        draw_text(&mut pit, "12K", 1560, 60, 30, [230, 200, 120], 1.0);
        let mut tower = OwnedFrame::new(1920, 1080, 0.0);
        draw_text(&mut tower, "7M", 1600, 64, 30, [120, 200, 230], 1.0);
        teach(&pit.view(), "Pit", roi, Anchor::Right, &dir).unwrap();
        teach(&tower.view(), "Tower", roi, Anchor::Right, &dir).unwrap();
        let d = ActivityDetector::load_dir(&dir).unwrap();
        assert_eq!(d.detect_full(&pit.view()).map(|x| x.0), Some("Pit"));
        assert_eq!(d.detect_full(&tower.view()).map(|x| x.0), Some("Tower"));
        let blank = OwnedFrame::new(1920, 1080, 0.0);
        assert!(d.detect_full(&blank.view()).is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Same HUD element, right-anchored and scaled by height, on screens of
    /// different size and aspect ratio.
    #[test]
    fn detects_across_resolutions() {
        let dir = std::env::temp_dir().join(format!("d4dps-act-res-{}", std::process::id()));
        // Draw "PIT" 0.02 screen heights tall, 0.30 heights from the right edge.
        let make = |w: u32, h: u32| {
            let mut f = OwnedFrame::new(w, h, 0.0);
            let fh = h as f32;
            let x = w as i32 - (0.30 * fh) as i32;
            draw_text(
                &mut f,
                "12K",
                x,
                (0.06 * fh) as i32,
                (0.03 * fh) as usize,
                [230, 200, 120],
                1.0,
            );
            f
        };
        let roi = [0.08, 0.05, 0.26, 0.06];
        teach(&make(3440, 1440).view(), "Pit", roi, Anchor::Right, &dir).unwrap();
        let d = ActivityDetector::load_dir(&dir).unwrap();
        for (w, h) in [
            (1920, 1080),
            (2560, 1080),
            (2560, 1440),
            (3840, 2160),
            (5120, 1440),
        ] {
            let s = d.markers[0].score(&make(w, h).view());
            assert!(s > 0.8, "{w}x{h}: {s}");
        }
        // HUD at another scale and spot than where it was taught.
        for (w, h, x, y, th) in [
            (3440, 1440, 2300, 300, 0.024f32),
            (1920, 1080, 1500, 40, 0.04),
        ] {
            let mut f = OwnedFrame::new(w, h, 0.0);
            draw_text(
                &mut f,
                "12K",
                x,
                y,
                (th * h as f32) as usize,
                [230, 200, 120],
                1.0,
            );
            let s = d.markers[0].score(&f.view());
            assert!(s > 0.8, "{w}x{h}: {s}");
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
