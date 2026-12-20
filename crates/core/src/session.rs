//! Combat sessions: a session starts at the first hit and ends after
//! `idle_s` without hits. The recorder keeps every hit plus a 1 s timeline
//! (cumulative damage and rolling DPS) for charts and comparisons.

use crate::tracker::DamageEvent;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Hit {
    /// Milliseconds since the session's first hit.
    pub t_ms: f64,
    pub value: u128,
    pub class: u8,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TimelinePoint {
    pub t_s: u32,
    /// Cumulative damage at the end of this second.
    pub cumulative: u128,
    /// Rolling DPS over the window ending at this second.
    pub dps: f64,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct SessionSummary {
    pub id: Option<i64>,
    /// Unix time (ms) of the first hit.
    pub started_at_ms: i64,
    /// First to last hit, seconds.
    pub duration_s: f64,
    pub total: u128,
    pub hits: u64,
    pub avg_dps: f64,
    pub peak_dps: f64,
    pub biggest_hit: u128,
    pub label: String,
    /// Overflow displays seen during the session (not counted in totals).
    #[serde(default)]
    pub overflow_hits: u64,
    /// The biggest hit is at least `OUTLIER_RATIO` times the median hit.
    /// Informational only: the hit still counts.
    #[serde(default)]
    pub outlier: bool,
}

/// Biggest hit over median hit at which a session is marked as having an
/// outlier (a bug or an extreme proc), for context in comparisons.
pub const OUTLIER_RATIO: u128 = 100;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionRecord {
    pub summary: SessionSummary,
    pub hits: Vec<Hit>,
    pub timeline: Vec<TimelinePoint>,
}

pub struct SessionRecorder {
    pub idle_ms: f64,
    pub min_duration_s: f64,
    pub window_ms: f64,
    /// While true (inside a Pit, Tower or Echoing Hatred run) the idle
    /// cutoff is paused: the whole run is one session. The cutoff counts
    /// from the last hit once this goes false.
    pub hold: bool,
    current: Option<Current>,
}

struct Current {
    /// Pipeline clock of the first hit.
    t0: f64,
    wall_t0_ms: i64,
    last_hit: f64,
    hits: Vec<Hit>,
    total: i128,
    overflows: u64,
}

impl SessionRecorder {
    pub fn new(idle_s: f32, min_duration_s: f32, window_s: f32) -> Self {
        Self {
            idle_ms: idle_s as f64 * 1000.0,
            min_duration_s: min_duration_s as f64,
            hold: false,
            window_ms: window_s as f64 * 1000.0,
            current: None,
        }
    }

    pub fn active(&self) -> bool {
        self.current.is_some()
    }

    /// Feed events from one frame. `now_ms` is the pipeline clock and
    /// `wall_now_ms` the Unix time for the same instant. Returns a finished
    /// session if the gap before this frame's hits (or now) ended one.
    pub fn push(
        &mut self,
        events: &[DamageEvent],
        now_ms: f64,
        wall_now_ms: i64,
    ) -> Option<SessionRecord> {
        let mut finished = None;
        if let Some(c) = &self.current
            && !self.hold
            && now_ms - c.last_hit > self.idle_ms
        {
            finished = self.finish();
        }
        for e in events {
            let c = self.current.get_or_insert_with(|| Current {
                t0: e.t_ms,
                wall_t0_ms: wall_now_ms - (now_ms - e.t_ms) as i64,
                last_hit: e.t_ms,
                hits: Vec::new(),
                total: 0,
                overflows: 0,
            });
            c.total += e.delta;
            if e.correction {
                // Apply the correction to the most recent hit of that class.
                if let Some(h) = c.hits.iter_mut().rev().find(|h| h.class == e.class) {
                    h.value = (h.value as i128 + e.delta).max(0) as u128;
                }
            } else {
                c.last_hit = c.last_hit.max(e.t_ms);
                c.hits.push(Hit {
                    t_ms: e.t_ms - c.t0,
                    value: e.delta.max(0) as u128,
                    class: e.class,
                });
            }
        }
        finished
    }

    /// Take back hits at or after `t_ms` (pipeline clock): they were read
    /// from a UI panel (inventory gold), not combat. Drops the session if
    /// nothing is left. Returns how many hits were removed.
    pub fn drop_since(&mut self, t_ms: f64) -> usize {
        let Some(c) = &mut self.current else {
            return 0;
        };
        let rel = t_ms - c.t0;
        let before = c.hits.len();
        c.hits.retain(|h| h.t_ms < rel);
        let n = before - c.hits.len();
        if c.hits.is_empty() {
            self.current = None;
        } else if n > 0 {
            c.total = c.hits.iter().map(|h| h.value as i128).sum();
            c.last_hit = c.t0 + c.hits.iter().map(|h| h.t_ms).fold(0.0, f64::max);
        }
        n
    }

    /// Count an overflow display against the current session, if any.
    pub fn note_overflow(&mut self, n: u64) {
        if let Some(c) = &mut self.current {
            c.overflows += n;
        }
    }

    /// End the current session now (hotkey or app exit).
    pub fn finish(&mut self) -> Option<SessionRecord> {
        let mut c = self.current.take()?;
        let hits = std::mem::take(&mut c.hits);
        self.record(hits, &c)
    }

    /// The session so far, as `finish` would save it, without ending it
    /// (crash and shutdown checkpoints).
    pub fn snapshot(&self) -> Option<SessionRecord> {
        let c = self.current.as_ref()?;
        self.record(c.hits.clone(), c)
    }

    fn record(&self, hits: Vec<Hit>, c: &Current) -> Option<SessionRecord> {
        let duration_s = (c.last_hit - c.t0) / 1000.0;
        if duration_s < self.min_duration_s || hits.is_empty() {
            return None;
        }
        let mut rec = build_record(hits, c.wall_t0_ms, duration_s, self.window_ms);
        rec.summary.overflow_hits = c.overflows;
        Some(rec)
    }
}

pub fn build_record(
    mut hits: Vec<Hit>,
    started_at_ms: i64,
    duration_s: f64,
    window_ms: f64,
) -> SessionRecord {
    hits.sort_by(|a, b| a.t_ms.total_cmp(&b.t_ms));
    let total: u128 = hits.iter().map(|h| h.value).sum();
    let biggest = hits.iter().map(|h| h.value).max().unwrap_or(0);
    let outlier = hits.len() >= 5 && {
        let mut v: Vec<u128> = hits.iter().map(|h| h.value).collect();
        v.sort_unstable();
        let median = v[v.len() / 2].max(1);
        biggest >= median.saturating_mul(OUTLIER_RATIO)
    };
    let secs = duration_s.ceil().max(1.0) as u32;
    let mut timeline = Vec::with_capacity(secs as usize + 1);
    let (mut cum, mut i, mut lo, mut win) = (0u128, 0usize, 0usize, 0u128);
    let mut peak = 0f64;
    for s in 0..=secs {
        let end = s as f64 * 1000.0;
        while i < hits.len() && hits[i].t_ms <= end {
            cum += hits[i].value;
            win += hits[i].value;
            i += 1;
        }
        while lo < i && hits[lo].t_ms <= end - window_ms {
            win -= hits[lo].value;
            lo += 1;
        }
        // Early in the fight divide by elapsed time, not the full window.
        let span = (end.min(window_ms) / 1000.0).max(1.0);
        let dps = win as f64 / span;
        if end >= window_ms {
            peak = peak.max(dps);
        }
        timeline.push(TimelinePoint {
            t_s: s,
            cumulative: cum,
            dps,
        });
    }
    if peak == 0.0 {
        peak = timeline.iter().map(|p| p.dps).fold(0.0, f64::max);
    }
    let summary = SessionSummary {
        id: None,
        started_at_ms,
        duration_s,
        total,
        hits: hits.len() as u64,
        avg_dps: if duration_s > 0.0 {
            total as f64 / duration_s
        } else {
            0.0
        },
        peak_dps: peak,
        biggest_hit: biggest,
        label: String::new(),
        overflow_hits: 0,
        outlier,
    };
    SessionRecord {
        summary,
        hits,
        timeline,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ev(t: f64, v: i128) -> DamageEvent {
        DamageEvent {
            t_ms: t,
            delta: v,
            class: 1,
            text: String::new(),
            correction: false,
        }
    }

    #[test]
    fn splits_on_idle_and_summarizes() {
        let mut r = SessionRecorder::new(10.0, 3.0, 5.0);
        let mut done = vec![];
        for i in 0..=10 {
            let t = i as f64 * 500.0;
            done.extend(r.push(&[ev(t, 1_000_000_000_000)], t, 1_700_000_000_000 + t as i64));
        }
        assert!(done.is_empty());
        // 10.5 s of silence ends it.
        done.extend(r.push(&[], 15_600.0, 0));
        assert_eq!(done.len(), 1);
        let s = &done[0].summary;
        assert_eq!(s.hits, 11);
        assert_eq!(s.total, 11_000_000_000_000);
        assert_eq!(s.biggest_hit, 1_000_000_000_000);
        assert!((s.duration_s - 5.0).abs() < 1e-9);
        assert!((s.avg_dps - 2.2e12).abs() < 1.0);
        assert_eq!(done[0].timeline.last().unwrap().cumulative, s.total);
        assert!(!r.active());
    }

    #[test]
    fn drop_since_takes_back_panel_hits() {
        let mut r = SessionRecorder::new(10.0, 0.0, 5.0);
        r.push(&[ev(1000.0, 5), ev(2000.0, 7)], 2000.0, 0);
        r.push(&[ev(3000.0, 98_000)], 3000.0, 0);
        assert_eq!(r.drop_since(2500.0), 1);
        let rec = r.finish().unwrap();
        assert_eq!(rec.summary.total, 12);
        // A fight made only of panel reads is dropped entirely.
        r.push(&[ev(9000.0, 98_000)], 9000.0, 0);
        assert_eq!(r.drop_since(8000.0), 1);
        assert!(!r.active());
    }

    #[test]
    fn hold_keeps_one_session() {
        let mut r = SessionRecorder::new(10.0, 3.0, 5.0);
        r.hold = true;
        assert!(r.push(&[ev(0.0, 5)], 0.0, 0).is_none());
        // 60 s without hits inside the run: still one session.
        assert!(r.push(&[], 60_000.0, 0).is_none());
        assert!(r.push(&[ev(61_000.0, 5)], 61_000.0, 0).is_none());
        r.hold = false; // left the activity
        assert!(r.push(&[], 65_000.0, 0).is_none());
        let done = r.push(&[], 71_500.0, 0).expect("cutoff after leaving");
        assert_eq!(done.summary.hits, 2);
        assert!((done.summary.duration_s - 61.0).abs() < 1e-9);
    }

    #[test]
    fn drops_short_sessions() {
        let mut r = SessionRecorder::new(10.0, 3.0, 5.0);
        r.push(&[ev(0.0, 5), ev(1000.0, 5)], 1000.0, 0);
        assert!(r.finish().is_none());
    }
}
