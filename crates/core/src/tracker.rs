//! Track damage numbers across frames so each on-screen number counts once.
//!
//! A number is visible for many frames while it floats and scales. Each
//! detection is matched to the nearest live track of the same color class
//! within a motion gate. A track counts once it has been seen `min_hits`
//! times, using the most frequent reading; if later frames change the
//! majority (a misread early frame), a correction is emitted.

use crate::config::TrackerConfig;
use crate::ocr::Detection;
use std::collections::HashMap;

#[derive(Clone, Debug)]
pub struct DamageEvent {
    pub t_ms: f64,
    /// Signed change to the total. Positive for a new hit, either sign for a correction.
    pub delta: i128,
    pub class: u8,
    pub text: String,
    pub correction: bool,
}

struct Track {
    class: u8,
    cx: f32,
    cy: f32,
    h: f32,
    vx: f32,
    vy: f32,
    first_t: f64,
    last_t: f64,
    hits: u32,
    votes: HashMap<u128, (u32, String)>,
    /// Longest reading so far. Shorter readings are partial (covered) views and do not vote.
    max_len: usize,
    counted: Option<u128>,
}

impl Track {
    fn majority(&self) -> (u128, &str) {
        let (v, (_, s)) = self
            .votes
            .iter()
            .max_by(|a, b| a.1.0.cmp(&b.1.0).then(b.0.cmp(a.0)))
            .expect("track has at least one vote");
        (*v, s.as_str())
    }
}

/// After this long a counted track's value is final. Numbers render whole
/// within the pop-in animation; later changes come from overlaps.
const FREEZE_MS: f64 = 120.0;

pub struct Tracker {
    cfg: TrackerConfig,
    tracks: Vec<Track>,
    pub live_count: usize,
}

impl Tracker {
    pub fn new(cfg: TrackerConfig) -> Self {
        Self {
            cfg,
            tracks: Vec::new(),
            live_count: 0,
        }
    }

    pub fn reset(&mut self) {
        self.tracks.clear();
    }

    pub fn update(&mut self, t_ms: f64, dets: &[Detection], events: &mut Vec<DamageEvent>) {
        // Candidate pairs (cost, track, det), greedy assignment by lowest cost.
        let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
        for (ti, tr) in self.tracks.iter().enumerate() {
            let dt = (t_ms - tr.last_t).max(1.0) as f32;
            let px = tr.cx + tr.vx * dt;
            let py = tr.cy + tr.vy * dt;
            let gate = tr.h * (0.5 + self.cfg.gate_per_frame * dt / 16.7);
            for (di, d) in dets.iter().enumerate() {
                if d.class != tr.class {
                    continue;
                }
                let hr = d.h() / tr.h;
                if !(0.5..=2.0).contains(&hr) {
                    continue;
                }
                let dist = ((d.cx() - px).powi(2) + (d.cy() - py).powi(2)).sqrt();
                if dist > gate {
                    continue;
                }
                let same_value = tr.votes.contains_key(&d.value);
                // Once counted, a different reading of the same length is a
                // different number passing nearby, not this one. Only a longer
                // (more complete) reading may correct a counted track.
                let frozen = tr.counted.is_some() && t_ms - tr.first_t > FREEZE_MS;
                if tr.counted.is_some() && !same_value && (frozen || d.text.len() <= tr.max_len) {
                    continue;
                }
                let cost = dist / tr.h + if same_value { 0.0 } else { 0.75 };
                pairs.push((cost, ti, di));
            }
        }
        pairs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut t_used = vec![false; self.tracks.len()];
        let mut d_used = vec![false; dets.len()];
        for (_, ti, di) in pairs {
            if t_used[ti] || d_used[di] {
                continue;
            }
            t_used[ti] = true;
            d_used[di] = true;
            let d = &dets[di];
            let tr = &mut self.tracks[ti];
            let dt = (t_ms - tr.last_t).max(1.0) as f32;
            let (nvx, nvy) = ((d.cx() - tr.cx) / dt, (d.cy() - tr.cy) / dt);
            // Light smoothing; first sighting sets velocity directly.
            let a = if tr.hits == 1 { 1.0 } else { 0.5 };
            tr.vx = tr.vx * (1.0 - a) + nvx * a;
            tr.vy = tr.vy * (1.0 - a) + nvy * a;
            tr.cx = d.cx();
            tr.cy = d.cy();
            tr.h = d.h();
            tr.last_t = t_ms;
            tr.hits += 1;
            let len = d.text.len();
            if tr.counted.is_some() && t_ms - tr.first_t > FREEZE_MS {
                continue; // value is settled; just follow the number
            }
            if len > tr.max_len {
                tr.max_len = len;
                tr.votes.clear();
            }
            if len == tr.max_len {
                tr.votes.entry(d.value).or_insert((0, d.text.clone())).0 += 1;
            }
        }
        for (di, d) in dets.iter().enumerate() {
            if d_used[di] {
                continue;
            }
            // A partial view of a live number (its left part covered by
            // another number) reads as a suffix of it, e.g. "7B" of "9.7B".
            // Treat it as that number, not a new hit.
            let partial_of = self.tracks.iter().position(|tr| {
                if tr.class != d.class || tr.votes.is_empty() {
                    return false;
                }
                let (_, text) = tr.majority();
                let dt = (t_ms - tr.last_t).max(1.0) as f32;
                let (px, py) = (tr.cx + tr.vx * dt, tr.cy + tr.vy * dt);
                let full: String = text.chars().filter(|c| *c != '.' && *c != ',').collect();
                let part: String = d.text.chars().filter(|c| *c != '.' && *c != ',').collect();
                full.len() > part.len()
                    && (full.ends_with(part.as_str())
                        || full.starts_with(part.trim_end_matches(['k', 'K', 'M', 'B', 'T', 'Q'])))
                    && (d.cy() - py).abs() < tr.h
                    && (d.cx() - px).abs() < tr.h * text.len() as f32
            });
            if let Some(ti) = partial_of {
                self.tracks[ti].last_t = t_ms;
                continue;
            }
            let mut votes = HashMap::new();
            votes.insert(d.value, (1, d.text.clone()));
            self.tracks.push(Track {
                class: d.class,
                cx: d.cx(),
                cy: d.cy(),
                h: d.h(),
                vx: 0.0,
                vy: 0.0,
                first_t: t_ms,
                last_t: t_ms,
                hits: 1,
                votes,
                max_len: d.text.len(),
                counted: None,
            });
        }
        // Count / correct.
        for tr in &mut self.tracks {
            if tr.hits < self.cfg.min_hits {
                continue;
            }
            // Count only once one reading has been seen min_hits times:
            // overlap misreads are brief, real numbers stay up for ~1 s.
            let top = tr.votes.values().map(|v| v.0).max().unwrap_or(0);
            if top < self.cfg.min_hits {
                continue;
            }
            let (v, text) = tr.majority();
            match tr.counted {
                None => {
                    events.push(DamageEvent {
                        t_ms: tr.first_t,
                        delta: v as i128,
                        class: tr.class,
                        text: text.to_string(),
                        correction: false,
                    });
                    tr.counted = Some(v);
                }
                Some(old) if old != v => {
                    events.push(DamageEvent {
                        t_ms,
                        delta: v as i128 - old as i128,
                        class: tr.class,
                        text: text.to_string(),
                        correction: true,
                    });
                    tr.counted = Some(v);
                }
                _ => {}
            }
        }
        let (max_missing, max_age) = (self.cfg.max_missing_ms as f64, self.cfg.max_age_ms as f64);
        self.tracks
            .retain(|tr| t_ms - tr.last_t <= max_missing && t_ms - tr.first_t <= max_age);
        self.live_count = self.tracks.len();
    }
}
