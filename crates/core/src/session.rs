//! Combat sessions: a session starts at the first hit and ends after
//! `idle_s` without hits. The recorder keeps every hit plus a 1 s timeline
//! (cumulative damage and rolling DPS) for charts and comparisons.

use crate::activity::RunInfo;
use crate::tracker::DamageEvent;
use crate::vitals::VitalEvent;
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

/// Damage taken, once. Amounts are fractions of maximum life: the game does
/// not show the damage you take, so it is read off the life globe.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Taken {
    /// Seconds since the session's first hit.
    pub t_s: f64,
    pub life: f32,
    /// Absorbed by the barrier (estimate, see `vitals`).
    pub barrier: f32,
    /// Life left afterwards.
    pub left: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Fight,
    /// No hit for more than `WALK_GAP_S`.
    Walk,
    /// Loading screen.
    Load,
    /// From a death until the HUD is back.
    Dead,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Span {
    pub phase: Phase,
    pub from_s: f64,
    pub to_s: f64,
}

/// One floor of a Pit or Tower run.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Floor {
    pub floor: u32,
    pub from_s: f64,
    pub to_s: f64,
    pub damage: f64,
    pub walk_s: f64,
}

/// A boss fight: the hits while the tracker said "Slay the <boss>".
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BossFight {
    /// First and last hit, the same for a boss that died to one hit.
    pub from_s: f64,
    pub to_s: f64,
    pub damage: f64,
    pub hits: u64,
}

/// What happened during a session besides the hits. Times are seconds since
/// the first hit.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Details {
    /// The life globe was read, so no deaths means none happened.
    pub vitals: bool,
    pub taken: Vec<Taken>,
    pub deaths: Vec<f64>,
    /// Pit and Tower runs only, empty otherwise.
    pub spans: Vec<Span>,
    pub floors: Vec<Floor>,
    pub tier: Option<u32>,
    /// Boss fights, in any session.
    pub bosses: Vec<BossFight>,
}

impl Details {
    pub fn life_taken(&self) -> f64 {
        self.taken.iter().map(|t| t.life as f64).sum()
    }
}

/// Seconds without a hit after which a Pit or Tower run counts as walking.
pub const WALK_GAP_S: f64 = 2.0;
/// HUD gone shorter than this is not a loading screen.
const MIN_LOAD_MS: f64 = 500.0;

/// The boss line must be gone this long before the fight is over.
const BOSS_GONE_MS: f64 = 3000.0;
/// The last hit's number can be read just after the line goes.
const BOSS_TAIL_MS: f64 = 500.0;
/// The line came up between two looks this close together at most.
const BOSS_LOOK_MS: f64 = 1000.0;

/// Longest pause in the hits that a boss line bridges.
const BOSS_HOLD_MS: f64 = 60_000.0;

/// Biggest hit over median hit at which a session is marked as having an
/// outlier (a bug or an extreme proc), for context in comparisons.
pub const OUTLIER_RATIO: u128 = 100;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SessionRecord {
    pub summary: SessionSummary,
    pub hits: Vec<Hit>,
    pub timeline: Vec<TimelinePoint>,
    #[serde(default)]
    pub details: Details,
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
    run: RunLog,
    bosses: BossLog,
}

/// Boss fights as read from the tracker (pipeline clock). Kept outside the
/// session, since the line can show before the first hit.
#[derive(Clone, Default)]
struct BossLog {
    /// (start, end), oldest first.
    done: Vec<(f64, f64)>,
    open: Option<OpenBoss>,
    /// Last look without the line.
    clear: Option<f64>,
}

#[derive(Clone, Copy)]
struct OpenBoss {
    from: f64,
    /// Seen twice.
    sure: bool,
    /// When the line was first missing, if it is.
    gone: Option<f64>,
}

impl BossLog {
    fn seen(&mut self, now_ms: f64) {
        match &mut self.open {
            Some(o) => {
                o.sure = true;
                o.gone = None;
            }
            None => {
                // Hits since the last look belong to the fight.
                let clear = self.clear.filter(|t| now_ms - t <= BOSS_LOOK_MS);
                self.open = Some(OpenBoss {
                    from: clear.unwrap_or(now_ms),
                    sure: false,
                    gone: None,
                })
            }
        }
    }

    fn missing(&mut self, now_ms: f64) {
        self.clear = Some(now_ms);
        let Some(o) = &mut self.open else {
            return;
        };
        if !o.sure {
            self.open = None; // seen once: a misread
        } else if now_ms - *o.gone.get_or_insert(now_ms) >= BOSS_GONE_MS {
            self.close(now_ms);
        }
    }

    fn close(&mut self, now_ms: f64) {
        if let Some(o) = self.open.take()
            && o.sure
        {
            self.done.push((o.from, o.gone.unwrap_or(now_ms)));
        }
    }

    /// Fights in a session whose first hit was at `t0`. `hits` are in time
    /// order.
    fn within(&self, t0: f64, hits: &[Hit]) -> Vec<BossFight> {
        let open = self
            .open
            .filter(|o| o.sure)
            .map(|o| (o.from, o.gone.unwrap_or(f64::MAX)));
        self.done
            .iter()
            .copied()
            .chain(open)
            .filter_map(|(from, to)| {
                let during = || {
                    hits.iter()
                        .filter(|h| (from..=to + BOSS_TAIL_MS).contains(&(t0 + h.t_ms)))
                };
                Some(BossFight {
                    from_s: during().next()?.t_ms / 1000.0,
                    to_s: during().next_back()?.t_ms / 1000.0,
                    damage: during().map(|h| h.value as f64).sum(),
                    hits: during().count() as u64,
                })
            })
            .collect()
    }
}

/// Pit or Tower run as read from the HUD (pipeline clock). Kept outside the
/// session, since the floor is known before the first hit.
#[derive(Clone, Default)]
struct RunLog {
    active: bool,
    /// (time, floor), each floor once.
    floors: Vec<(f64, u32)>,
    /// A floor number seen once; it counts when seen again.
    next_floor: Option<(f64, u32)>,
    tiers: std::collections::BTreeMap<u32, u32>,
    loads: Vec<(f64, f64)>,
    load_start: Option<f64>,
    /// Deaths until the HUD came back.
    downs: Vec<(f64, f64)>,
    down_start: Option<f64>,
}

struct Current {
    /// Pipeline clock of the first hit.
    t0: f64,
    wall_t0_ms: i64,
    last_hit: f64,
    hits: Vec<Hit>,
    total: i128,
    overflows: u64,
    details: Details,
}

impl SessionRecorder {
    pub fn new(idle_s: f32, min_duration_s: f32, window_s: f32) -> Self {
        Self {
            idle_ms: idle_s as f64 * 1000.0,
            min_duration_s: min_duration_s as f64,
            hold: false,
            window_ms: window_s as f64 * 1000.0,
            current: None,
            run: RunLog::default(),
            bosses: BossLog::default(),
        }
    }

    pub fn active(&self) -> bool {
        self.current.is_some()
    }

    /// The boss line shows, so a pause in the hits (an immune phase) does not
    /// end the session. A line that stays up with no fight, such as a quest,
    /// holds it for `BOSS_HOLD_MS` at most.
    pub fn boss_holds(&self, now_ms: f64) -> bool {
        self.bosses.open.is_some_and(|o| o.sure)
            && self
                .current
                .as_ref()
                .is_some_and(|c| now_ms - c.last_hit <= BOSS_HOLD_MS)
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
            && !self.boss_holds(now_ms)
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
                details: Details::default(),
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

    /// The life globe was read at `now_ms` (`visible`), or there are events.
    /// Outside a session they are not kept.
    pub fn vitals(&mut self, now_ms: f64, visible: bool, events: &[VitalEvent]) {
        if self.run.active {
            for e in events {
                if let VitalEvent::Death { t_ms } = *e {
                    self.run.down_start = Some(t_ms);
                }
            }
            if visible && let Some(s) = self.run.down_start.take() {
                self.run.downs.push((s, now_ms));
            }
        }
        let Some(c) = &mut self.current else {
            return;
        };
        c.details.vitals = true;
        for e in events {
            match *e {
                VitalEvent::Taken {
                    t_ms,
                    life,
                    barrier,
                    left,
                } if t_ms >= c.t0 => c.details.taken.push(Taken {
                    t_s: (t_ms - c.t0) / 1000.0,
                    life,
                    barrier,
                    left,
                }),
                VitalEvent::Death { t_ms } if t_ms >= c.t0 => {
                    c.details.deaths.push((t_ms - c.t0) / 1000.0)
                }
                _ => {}
            }
        }
    }

    /// A Pit or Tower run started. Its floor and tier are kept until
    /// `end_run`.
    pub fn start_run(&mut self, now_ms: f64) {
        self.bosses.close(now_ms);
        self.run = RunLog {
            active: true,
            ..Default::default()
        };
    }

    pub fn end_run(&mut self, now_ms: f64) {
        self.bosses.close(now_ms);
        self.run = RunLog::default();
    }

    /// What the HUD showed at `now_ms` during a run.
    pub fn run_info(&mut self, now_ms: f64, info: &RunInfo) {
        if !self.run.active {
            return;
        }
        let r = &mut self.run;
        if let Some(t) = info.tier {
            *r.tiers.entry(t).or_default() += 1;
        }
        // Floors only go up. Two reads in a row rule out a misread digit.
        match info.floor {
            Some(f) if r.floors.last().is_none_or(|l| f > l.1) => match r.next_floor {
                Some((t, n)) if n == f => {
                    r.floors.push((t, f));
                    r.next_floor = None;
                }
                _ => r.next_floor = Some((now_ms, f)),
            },
            Some(_) => r.next_floor = None,
            None => {}
        }
    }

    /// Whether the tracker showed "Slay the <boss>" at `now_ms`. Don't call
    /// it while the HUD is hidden, which says nothing about the fight.
    pub fn boss(&mut self, now_ms: f64, shows: bool) {
        if shows {
            self.bosses.seen(now_ms);
        } else {
            self.bosses.missing(now_ms);
        }
    }

    /// Whether a loading screen shows. Feed every frame during a run.
    pub fn loading(&mut self, now_ms: f64, on: bool) {
        let r = &mut self.run;
        if !r.active {
            return;
        }
        match (on, r.load_start) {
            (true, None) => r.load_start = Some(now_ms),
            (false, Some(s)) => {
                r.load_start = None;
                if now_ms - s >= MIN_LOAD_MS {
                    r.loads.push((s, now_ms));
                }
            }
            _ => {}
        }
    }

    pub fn floor(&self) -> Option<u32> {
        self.run.floors.last().map(|f| f.1)
    }

    /// Damage taken (fractions of maximum life) and deaths so far.
    pub fn vitals_so_far(&self) -> Option<(f64, usize)> {
        let d = &self.current.as_ref()?.details;
        d.vitals.then(|| (d.life_taken(), d.deaths.len()))
    }

    /// End the current session now (hotkey or app exit).
    pub fn finish(&mut self) -> Option<SessionRecord> {
        let mut c = self.current.take()?;
        let hits = std::mem::take(&mut c.hits);
        let rec = self.record(hits, &c);
        self.bosses.done.clear();
        rec
    }

    /// The session so far, as `finish` would save it, without ending it
    /// (crash and shutdown checkpoints).
    pub fn snapshot(&self) -> Option<SessionRecord> {
        let c = self.current.as_ref()?;
        self.record(c.hits.clone(), c)
    }

    fn record(&self, mut hits: Vec<Hit>, c: &Current) -> Option<SessionRecord> {
        hits.sort_by(|a, b| a.t_ms.total_cmp(&b.t_ms));
        let duration_s = (c.last_hit - c.t0) / 1000.0;
        // A boss can die in seconds, or to one hit: keep it however short.
        let bosses = self.bosses.within(c.t0, &hits);
        if hits.is_empty() || (duration_s < self.min_duration_s && bosses.is_empty()) {
            return None;
        }
        let mut rec = build_record(hits, c.wall_t0_ms, duration_s, self.window_ms);
        rec.summary.overflow_hits = c.overflows;
        rec.details = c.details.clone();
        rec.details.bosses = bosses;
        if self.run.active {
            self.run.describe(&mut rec, c.t0);
        }
        Some(rec)
    }
}

impl RunLog {
    /// Fill in tier, floors and spans of a record whose first hit was
    /// at `t0`.
    fn describe(&self, rec: &mut SessionRecord, t0: f64) {
        let end = rec.summary.duration_s;
        let rel = |t: f64| ((t - t0) / 1000.0).clamp(0.0, end);
        let within = |v: &mut dyn Iterator<Item = (f64, f64)>| -> Vec<(f64, f64)> {
            v.map(|(a, b)| (rel(a), rel(b)))
                .filter(|(a, b)| b > a)
                .collect()
        };
        let loads = within(&mut self.loads.iter().copied());
        // Still dead: until the end.
        let open = self.down_start.map(|s| (s, f64::MAX));
        let downs = within(&mut self.downs.iter().copied().chain(open));
        let d = &mut rec.details;
        d.spans = spans(&rec.hits, &loads, &downs, end);
        d.tier = self.tiers.iter().max_by_key(|(_, n)| **n).map(|(t, _)| *t);
        // A floor starts when its loading screen ends; the number is read
        // up to a second or two later.
        let starts: Vec<(f64, u32)> = self
            .floors
            .iter()
            .map(|&(t, f)| {
                let t = self
                    .loads
                    .iter()
                    .map(|l| l.1)
                    .filter(|&e| e <= t && t - e < 5000.0)
                    .fold(None, |_, e| Some(e))
                    .unwrap_or(t);
                (rel(t), f)
            })
            .collect();
        for (i, &(from, floor)) in starts.iter().enumerate() {
            // The first floor read covers the fight from its first hit.
            let from_s = if i == 0 { 0.0 } else { from };
            let last = i + 1 == starts.len();
            let to_s = if last { end } else { starts[i + 1].0 };
            if to_s <= from_s && !(last && i == 0) {
                continue; // over before the first hit
            }
            let walk_s = d
                .spans
                .iter()
                .filter(|s| s.phase == Phase::Walk)
                .map(|s| (s.to_s.min(to_s) - s.from_s.max(from_s)).max(0.0))
                .sum();
            let damage = rec
                .hits
                .iter()
                .filter(|h| {
                    let t = h.t_ms / 1000.0;
                    t >= from_s && (t < to_s || last)
                })
                .map(|h| h.value as f64)
                .sum();
            d.floors.push(Floor {
                floor,
                from_s,
                to_s,
                damage,
                walk_s,
            });
        }
    }
}

/// Split `0..end` into phases. `hits` are in time order.
fn spans(hits: &[Hit], loads: &[(f64, f64)], downs: &[(f64, f64)], end: f64) -> Vec<Span> {
    // Walking: from one hit to the next when they are far apart.
    let mut cuts = vec![0.0, end];
    let mut walks = Vec::new();
    for w in hits.windows(2) {
        let (a, b) = (w[0].t_ms / 1000.0, w[1].t_ms / 1000.0);
        if b - a > WALK_GAP_S {
            walks.push((a, b));
        }
    }
    for (a, b) in walks.iter().chain(loads).chain(downs) {
        cuts.extend([*a, *b]);
    }
    cuts.sort_by(f64::total_cmp);
    let within = |v: &[(f64, f64)], t: f64| v.iter().any(|(a, b)| t > *a && t < *b);
    let mut out: Vec<Span> = Vec::new();
    for c in cuts.windows(2) {
        let (from_s, to_s) = (c[0], c[1]);
        if to_s - from_s < 1e-6 {
            continue;
        }
        let mid = (from_s + to_s) / 2.0;
        // The HUD is gone and often dark while dead, so that goes first.
        let phase = if within(downs, mid) {
            Phase::Dead
        } else if within(loads, mid) {
            Phase::Load
        } else if within(&walks, mid) {
            Phase::Walk
        } else {
            Phase::Fight
        };
        match out.last_mut() {
            Some(l) if l.phase == phase => l.to_s = to_s,
            _ => out.push(Span {
                phase,
                from_s,
                to_s,
            }),
        }
    }
    out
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
        // At least a second, so one lucky burst has no absurd average.
        avg_dps: total as f64 / duration_s.max(1.0),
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
        details: Details::default(),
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

    #[test]
    fn pit_run_details() {
        let mut r = SessionRecorder::new(10.0, 3.0, 5.0);
        r.hold = true;
        r.start_run(0.0);
        let info = |floor, tier| RunInfo {
            floor: Some(floor),
            tier: Some(tier),
        };
        r.run_info(0.0, &info(1, 100));
        r.run_info(1000.0, &info(1, 100));
        // Floor 1: hits from 2 s to 6 s.
        for t in [2000.0, 3000.0, 4000.0, 5000.0, 6000.0] {
            r.push(&[ev(t, 10)], t, 0);
        }
        let taken = VitalEvent::Taken {
            t_ms: 4000.0,
            life: 0.3,
            barrier: 0.1,
            left: 0.7,
        };
        r.vitals(4000.0, true, &[taken]);
        // Walks to the exit, loads from 10 s to 13 s, walks on.
        r.loading(10_000.0, true);
        r.loading(13_000.0, false);
        r.run_info(13_500.0, &info(2, 10)); // misread tier
        r.run_info(14_500.0, &info(2, 100));
        r.run_info(15_500.0, &info(7, 100)); // misread floor
        r.run_info(16_500.0, &info(2, 100));
        r.boss(16_300.0, false);
        r.boss(16_500.0, true);
        r.boss(16_700.0, true);
        for t in [16_000.0, 17_000.0, 18_000.0] {
            r.push(&[ev(t, 100)], t, 0);
        }
        // Dead from 17 s; the dark HUD spot looks like loading meanwhile.
        r.loading(17_100.0, true);
        r.vitals(17_500.0, false, &[VitalEvent::Death { t_ms: 17_000.0 }]);
        r.loading(17_800.0, false);
        r.vitals(17_800.0, true, &[]);
        let d = r.finish().unwrap().details;
        assert_eq!(d.tier, Some(100));
        assert_eq!(
            d.bosses,
            vec![BossFight {
                from_s: 15.0,
                to_s: 16.0,
                damage: 200.0,
                hits: 2
            }]
        );
        assert_eq!(d.deaths, vec![15.0]);
        assert_eq!(d.taken[0].t_s, 2.0);
        let s: Vec<_> = d
            .spans
            .iter()
            .map(|s| (s.phase, s.from_s, s.to_s))
            .collect();
        assert_eq!(
            s,
            vec![
                (Phase::Fight, 0.0, 4.0),
                (Phase::Walk, 4.0, 8.0),
                (Phase::Load, 8.0, 11.0),
                (Phase::Walk, 11.0, 14.0),
                (Phase::Fight, 14.0, 15.0),
                (Phase::Dead, 15.0, 15.8),
                (Phase::Fight, 15.8, 16.0),
            ]
        );
        let f: Vec<_> = d
            .floors
            .iter()
            .map(|f| (f.floor, f.from_s, f.to_s, f.damage, f.walk_s))
            .collect();
        assert_eq!(
            f,
            vec![(1, 0.0, 11.0, 50.0, 4.0), (2, 11.0, 16.0, 300.0, 3.0)]
        );
    }

    #[test]
    fn boss_fights_outside_runs() {
        let mut r = SessionRecorder::new(10.0, 3.0, 5.0);
        let hit = |r: &mut SessionRecorder, t: f64| r.push(&[ev(t, 10)], t, 0);
        r.boss(500.0, true); // before the first hit
        r.boss(1500.0, true);
        hit(&mut r, 2000.0);
        r.boss(5000.0, false); // hidden for a moment
        r.boss(6000.0, true);
        hit(&mut r, 8000.0);
        r.boss(9000.0, false);
        r.boss(10_000.0, false);
        r.boss(12_000.0, false); // over since 9 s
        r.boss(13_000.0, true); // seen once: a misread
        r.boss(14_000.0, false);
        hit(&mut r, 16_000.0);
        r.boss(20_000.0, true); // the next boss, still up at the end
        r.boss(21_000.0, true);
        hit(&mut r, 24_000.0);
        let fights = |rec: SessionRecord| -> Vec<_> {
            rec.details
                .bosses
                .iter()
                .map(|b| (b.from_s, b.to_s))
                .collect()
        };
        assert_eq!(fights(r.finish().unwrap()), vec![(0.0, 6.0), (22.0, 22.0)]);
        // The next session has only the fight that is still going.
        hit(&mut r, 40_000.0);
        r.boss(42_000.0, true);
        hit(&mut r, 44_000.0);
        assert_eq!(fights(r.finish().unwrap()), vec![(0.0, 4.0)]);
    }

    #[test]
    fn keeps_boss_fights_of_seconds() {
        // Looks every 200 ms; the line shows from `from` until `to`.
        let fight = |hits: &[(f64, i128)], from: f64, to: f64| {
            let mut r = SessionRecorder::new(10.0, 3.0, 5.0);
            let mut done = None;
            for i in 0..100 {
                let t = i as f64 * 200.0;
                r.boss(t, t >= from && t < to);
                let new: Vec<_> = hits
                    .iter()
                    .filter(|h| h.0 > t - 200.0 && h.0 <= t)
                    .map(|h| ev(h.0, h.1))
                    .collect();
                done = r.push(&new, t, 0).or(done);
            }
            done.map(|d| (d.details.bosses, d.summary.avg_dps))
        };
        let boss = |from_s, to_s, damage, hits| BossFight {
            from_s,
            to_s,
            damage,
            hits,
        };
        // Two seconds, the first hit just before the line is read and the
        // last one just after it goes.
        let hits = [(1050.0, 100), (2000.0, 100), (3050.0, 200)];
        let (b, dps) = fight(&hits, 1100.0, 3000.0).expect("saved");
        assert_eq!(b, vec![boss(0.0, 2.0, 400.0, 3)]);
        assert_eq!(dps, 200.0);
        // One hit.
        let (b, dps) = fight(&[(2000.0, 900)], 1100.0, 2100.0).expect("saved");
        assert_eq!(b, vec![boss(0.0, 0.0, 900.0, 1)]);
        assert_eq!(dps, 900.0);
        // Two seconds without a boss are still too short to keep.
        assert!(fight(&hits, 0.0, 0.0).is_none());
    }

    #[test]
    fn boss_line_pauses_the_idle_cutoff() {
        let start = || {
            let mut r = SessionRecorder::new(10.0, 3.0, 5.0);
            r.boss(0.0, true);
            r.boss(1000.0, true);
            r.push(&[ev(0.0, 5), ev(5000.0, 5)], 5000.0, 0);
            r
        };
        // An immune phase of 25 s, then the boss dies.
        let mut r = start();
        assert!(r.push(&[], 25_000.0, 0).is_none());
        assert!(r.push(&[ev(30_000.0, 5)], 30_000.0, 0).is_none());
        r.boss(31_000.0, false);
        r.boss(34_000.0, false);
        assert!(r.push(&[], 39_000.0, 0).is_none());
        let done = r.push(&[], 41_000.0, 0).expect("cutoff after the boss");
        assert_eq!(done.summary.hits, 3);
        // A line that stays up does not hold the session for good.
        let mut r = start();
        assert!(r.push(&[], 64_000.0, 0).is_none());
        let done = r.push(&[], 66_000.0, 0).expect("cutoff after a minute");
        assert!((done.summary.duration_s - 5.0).abs() < 1e-9);
    }

    #[test]
    fn no_run_details_outside_runs() {
        let mut r = SessionRecorder::new(10.0, 3.0, 5.0);
        r.push(&[ev(0.0, 5)], 0.0, 0);
        r.push(&[ev(5000.0, 5)], 5000.0, 0);
        let d = r.finish().unwrap().details;
        assert!(d.spans.is_empty() && d.floors.is_empty() && !d.vitals);
    }
}
