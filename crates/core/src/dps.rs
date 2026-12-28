//! Rolling DPS, fight totals and session totals.

use crate::tracker::DamageEvent;
use serde::Serialize;
use std::collections::VecDeque;

#[derive(Clone, Debug, Default, Serialize)]
pub struct DpsReport {
    /// DPS over the rolling window.
    pub rolling_dps: f64,
    /// Total / duration of the current fight.
    pub fight_dps: f64,
    pub fight_total: u128,
    pub fight_secs: f64,
    pub fight_hits: u64,
    pub session_total: u128,
    pub biggest_hit: u128,
}

pub struct DpsMeter {
    window_ms: f64,
    /// A gap longer than this ends the fight; the next hit starts a new one.
    pub idle_reset_ms: f64,
    /// While true (a boss fight), a pause in the hits does not end the fight.
    pub hold: bool,
    window: VecDeque<(f64, i128)>,
    window_sum: i128,
    fight_start: Option<f64>,
    last_hit: f64,
    fight_total: i128,
    fight_hits: u64,
    session_total: i128,
    biggest: u128,
}

impl DpsMeter {
    pub fn new(window_s: f32) -> Self {
        Self {
            window_ms: window_s as f64 * 1000.0,
            idle_reset_ms: 8000.0,
            hold: false,
            window: VecDeque::new(),
            window_sum: 0,
            fight_start: None,
            last_hit: 0.0,
            fight_total: 0,
            fight_hits: 0,
            session_total: 0,
            biggest: 0,
        }
    }

    pub fn reset_fight(&mut self) {
        self.fight_start = None;
        self.fight_total = 0;
        self.fight_hits = 0;
        self.window.clear();
        self.window_sum = 0;
    }

    pub fn push(&mut self, e: &DamageEvent) {
        if !e.correction {
            if self.fight_start.is_none()
                || (!self.hold && e.t_ms - self.last_hit > self.idle_reset_ms)
            {
                self.reset_fight();
                self.fight_start = Some(e.t_ms);
            }
            self.last_hit = self.last_hit.max(e.t_ms);
            self.fight_hits += 1;
            if e.delta > 0 {
                self.biggest = self.biggest.max(e.delta as u128);
            }
        }
        self.fight_total += e.delta;
        self.session_total += e.delta;
        self.window.push_back((e.t_ms, e.delta));
        self.window_sum += e.delta;
    }

    /// Take back hits from `t_ms` on (read from a UI panel, not combat).
    /// Only hits still inside the rolling window can be found; older ones
    /// stay. Ends the fight if nothing is left.
    pub fn drop_since(&mut self, t_ms: f64) {
        let mut kept = VecDeque::with_capacity(self.window.len());
        for (t, d) in self.window.drain(..) {
            if t >= t_ms {
                self.window_sum -= d;
                self.fight_total -= d;
                self.session_total -= d;
                if d > 0 {
                    self.fight_hits = self.fight_hits.saturating_sub(1);
                }
            } else {
                kept.push_back((t, d));
            }
        }
        self.window = kept;
        if self.fight_hits == 0 {
            self.reset_fight();
        }
    }

    pub fn report(&mut self, now_ms: f64) -> DpsReport {
        while let Some(&(t, d)) = self.window.front() {
            if now_ms - t > self.window_ms {
                self.window.pop_front();
                self.window_sum -= d;
            } else {
                break;
            }
        }
        let (fight_secs, span) = match self.fight_start {
            Some(s) => {
                // Duration runs while hits keep coming, and freezes once idle.
                let end = if !self.hold && now_ms - self.last_hit > self.idle_reset_ms {
                    self.last_hit
                } else {
                    now_ms
                };
                let secs = ((end - s) / 1000.0).max(0.0);
                (secs, ((now_ms - s).min(self.window_ms) / 1000.0).max(1.0))
            }
            None => (0.0, 1.0),
        };
        let clamp = |v: i128| v.max(0) as u128;
        DpsReport {
            rolling_dps: self.window_sum.max(0) as f64 / span,
            fight_dps: if fight_secs > 0.5 {
                clamp(self.fight_total) as f64 / fight_secs
            } else {
                0.0
            },
            fight_total: clamp(self.fight_total),
            fight_secs,
            fight_hits: self.fight_hits,
            session_total: clamp(self.session_total),
            biggest_hit: self.biggest,
        }
    }
}
