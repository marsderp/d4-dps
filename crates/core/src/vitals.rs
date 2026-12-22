//! Damage taken and deaths, read from the life globe.
//!
//! Diablo IV never prints the damage you take, so this measures how far the
//! globe drops. Amounts are fractions of maximum life. Red is life; a purple
//! tint rising from the bottom is the barrier.
//!
//! Barrier layers also run out by themselves. Those losses are large and
//! instant, so only small barrier drops count as absorbed damage.

use crate::activity::{Marker, RectF};
use crate::frame::Frame;

/// Life globe center and radius relative to its marker, in marker widths.
const GLOBE_DX: f32 = -1.430;
const GLOBE_DY: f32 = 0.500;
const GLOBE_R: f32 = 1.023;

/// Rows sampled over the globe's height.
const ROWS: usize = 96;
/// The globe's fill spans this much of its radius above and below center.
const SPAN: f32 = 0.97;
/// With a barrier up, its glow hides the fill above these levels.
const LIFE_SEEN: f32 = 0.86;
const BARRIER_SEEN: f32 = 0.80;

/// Smallest drop that counts (reading noise is under 1%).
const MIN_DROP: f32 = 0.015;
/// Barrier drops above this are layers running out, not damage.
const MAX_BARRIER_HIT: f32 = 0.25;
/// Drops closer together than this are one entry (the globe animates).
const MERGE_MS: f64 = 200.0;
/// An empty globe for this long is a death.
const DEATH_MS: f64 = 400.0;
/// Life has to come back to this before another death can count.
const ALIVE: f32 = 0.15;
/// Below this share of its usual brightness the HUD is fading or gone.
const SHOWN: f32 = 0.6;
/// How often to check that the globe is still on screen when nothing drops.
const CHECK_MS: f64 = 100.0;

/// A fill level, 0..1.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Level {
    At(f32),
    /// Somewhere at or above this; the barrier's glow hides the exact level.
    AtLeast(f32),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reading {
    pub life: Level,
    pub barrier: Level,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum VitalEvent {
    Taken {
        t_ms: f64,
        /// Life lost, as a fraction of maximum life.
        life: f32,
        /// Lost from the barrier, same unit.
        barrier: f32,
        /// Life left afterwards.
        left: f32,
    },
    Death {
        t_ms: f64,
    },
}

/// Read the globe with center `(cx, cy)` and radius `r` (pixels). `None`
/// when it does not look like a globe (covered, or off screen).
pub fn read_globe(frame: &Frame, cx: f32, cy: f32, r: f32) -> Option<Reading> {
    let (x0, x1) = ((cx - 0.2 * r) as i32, (cx + 0.2 * r) as i32);
    let top = cy - SPAN * r;
    let bottom = cy + SPAN * r;
    if x0 < 0 || top < 0.0 || x1 >= frame.width as i32 || bottom >= frame.height as f32 {
        return None;
    }
    // Mean color of row `i` between two columns.
    let row_color = |i: usize, x0: i32, x1: i32| {
        let y = (top + (i as f32 + 0.5) * (bottom - top) / ROWS as f32) as usize;
        let line = &frame.data[y * frame.stride..];
        let (mut sum, mut n) = ([0f32; 3], 0f32);
        for x in (x0..=x1).step_by(2) {
            let p = &line[x as usize * 4..x as usize * 4 + 3];
            for (s, v) in sum.iter_mut().zip([p[2], p[1], p[0]]) {
                *s += v as f32;
            }
            n += 1.0;
        }
        sum.map(|v| v / n)
    };
    // A strip down the middle, top to bottom.
    let mut rows = [[0f32; 3]; ROWS];
    for (i, row) in rows.iter_mut().enumerate() {
        *row = row_color(i, x0, x1);
    }
    // Row `i` left and right of the strip, inside the globe.
    let sides = |i: usize| {
        let dy = SPAN * (2.0 * (i as f32 + 0.5) / ROWS as f32 - 1.0);
        let dx = (0.75 * (1.0 - dy * dy).max(0.0).sqrt()).min(0.55) * r;
        let w = 0.05 * r;
        [cx - dx, cx + dx].map(|x| row_color(i, (x - w) as i32, (x + w) as i32))
    };
    let level = |i: usize| 1.0 - i as f32 / ROWS as f32;
    let at = |l: f32| ((1.0 - l) * ROWS as f32) as usize;
    // The barrier draws a blue glow around the whole globe.
    // Two of three spots, so the mouse cursor cannot hide it.
    let glows = |[r, g, b]: [f32; 3]| b > 75.0 && b > r && b > g + 20.0;
    let g = at(0.93);
    let [gl, gr] = sides(g);
    let shielded = [rows[g], gl, gr].into_iter().filter(|c| glows(*c)).count() >= 2;

    // Empty glass is see-through, and fire or the red screen edges at low
    // life show in it. Life is a purer red than those, except at the
    // top edge and where the barrier's glow washes it out.
    let red = |i: usize, [r, g, b]: [f32; 3]| {
        let washed = level(i) > 0.9 || shielded && !(0.2..0.8).contains(&level(i));
        r > 40.0 && r > if washed { 1.3 } else { 1.9 } * g && r > 0.6 * b
    };
    // The last rows are the globe's rim, red even when it is empty.
    let end = at(0.04);
    let first_run = |from: usize, f: &dyn Fn(usize, [f32; 3]) -> bool| {
        (from..end).find(|&i| (i..(i + 3).min(end)).all(|j| f(j, rows[j])))
    };
    let start = if shielded { at(LIFE_SEEN + 0.04) } else { 0 };
    let life = match first_run(start, &red) {
        None if shielded => return None, // glow and no red: not readable
        None => {
            // Empty: dark glass. Anything bright is something in the way.
            let lit = rows[at(0.9)..end]
                .iter()
                .filter(|c| c.iter().sum::<f32>() > 240.0)
                .count();
            if lit > ROWS / 8 {
                return None;
            }
            return Some(Reading {
                life: Level::At(0.0),
                barrier: Level::At(0.0),
            });
        }
        Some(i) => {
            // The surface is level. Red beside the strip above it means
            // something (the cursor) covers the strip.
            if i >= start + 3 && sides(i - 3).into_iter().any(|c| red(i - 3, c)) {
                return None;
            }
            // Everything under the surface is filled, or it is no globe.
            let low = at(0.10).max(i + 1).min(end);
            let filled = (i..low).filter(|&j| red(j, rows[j])).count();
            if (filled as f32) < 0.8 * (low - i) as f32 {
                return None;
            }
            match level(i) {
                l if shielded && l >= LIFE_SEEN => Level::AtLeast(LIFE_SEEN),
                l if l >= 0.95 => Level::At(1.0),
                l => Level::At(l),
            }
        }
    };
    let barrier = if shielded {
        let from = at(BARRIER_SEEN);
        let tint = |_: usize, c: [f32; 3]| c[2] > 40.0 && c[2] > 0.48 * c[0];
        match first_run(from, &tint) {
            Some(i) if i <= from + 2 => Level::AtLeast(BARRIER_SEEN),
            // Lower down the glow tints the sides anyway.
            Some(i) if level(i) > 0.4 && sides(i - 3).into_iter().all(|c| tint(i - 3, c)) => {
                return None;
            }
            Some(i) => Level::At(level(i)),
            None => Level::At(0.0),
        }
    } else {
        Level::At(0.0)
    };
    Some(Reading { life, barrier })
}

/// Read the globe that belongs to the marker found at `r`.
pub fn read_at(frame: &Frame, r: RectF) -> Option<Reading> {
    read_globe(
        frame,
        r.0 + GLOBE_DX * r.2,
        r.1 + GLOBE_DY * r.2,
        GLOBE_R * r.2,
    )
}

/// Turns readings into damage taken and deaths. Feed one reading per frame.
#[derive(Default)]
pub struct VitalsTracker {
    recent: Vec<Reading>,
    life: Option<f32>,
    barrier: Option<Level>,
    /// Drop being added up: start, last change, life, barrier.
    pending: Option<(f64, f64, f32, f32)>,
    empty_since: Option<f64>,
    dead: bool,
}

impl VitalsTracker {
    /// The globe went away (loading screen, menu): forget the levels, since
    /// life can refill unseen.
    pub fn lost(&mut self, out: &mut Vec<VitalEvent>) {
        self.flush(out);
        self.recent.clear();
        self.life = None;
        self.barrier = None;
        self.empty_since = None;
    }

    pub fn life(&self) -> Option<f32> {
        self.life
    }

    /// Whether `r` is below the current levels, so worth a check that the
    /// globe is really there.
    fn drops(&self, r: &Reading) -> bool {
        matches!((r.life, self.life), (Level::At(l), Some(p)) if l < p - MIN_DROP)
            || matches!((r.barrier, self.barrier), (Level::At(b), Some(Level::At(p))) if b < p - MIN_DROP)
    }

    pub fn push(&mut self, t_ms: f64, r: Reading, out: &mut Vec<VitalEvent>) {
        // Middle of the last three readings: one odd frame (the cursor
        // passing over the globe) changes nothing.
        self.recent.push(r);
        if self.recent.len() > 3 {
            self.recent.remove(0);
        }
        if self.recent.len() < 3 {
            return;
        }
        let mid = |f: fn(&Reading) -> Level| {
            let mut v = [f(&self.recent[0]), f(&self.recent[1]), f(&self.recent[2])];
            v.sort_by(|a, b| key(*a).total_cmp(&key(*b)));
            v[1]
        };
        let (life, barrier) = (mid(|r| r.life), mid(|r| r.barrier));

        let mut lost_life = 0.0;
        match (life, self.life) {
            (Level::At(l), Some(p)) => {
                if l < p - MIN_DROP {
                    lost_life = p - l;
                    self.life = Some(l);
                } else if l > p {
                    self.life = Some(l);
                }
            }
            (Level::At(l), None) => self.life = Some(l),
            // Hidden by the glow: keep the last level if it fits.
            (Level::AtLeast(m), p) => self.life = Some(p.filter(|p| *p >= m).unwrap_or(1.0)),
        }
        let mut lost_barrier = 0.0;
        if let (Level::At(b), Some(Level::At(p))) = (barrier, self.barrier) {
            let d = p - b;
            // Gone entirely: it ran out, unless life dropped with it.
            let hit = if b > 0.0 {
                d <= MAX_BARRIER_HIT
            } else {
                lost_life > 0.0
            };
            if d > MIN_DROP && hit {
                lost_barrier = d;
            }
            if !(0.0..=MIN_DROP).contains(&d) {
                self.barrier = Some(barrier);
            }
        } else {
            self.barrier = Some(barrier);
        }
        if lost_life > 0.0 || lost_barrier > 0.0 {
            let p = self.pending.get_or_insert((t_ms, t_ms, 0.0, 0.0));
            p.1 = t_ms;
            p.2 += lost_life;
            p.3 += lost_barrier;
        } else if self.pending.is_some_and(|p| t_ms - p.1 > MERGE_MS) {
            self.flush(out);
        }

        if life == Level::At(0.0) {
            let since = *self.empty_since.get_or_insert(t_ms);
            if !self.dead && t_ms - since >= DEATH_MS {
                self.dead = true;
                self.flush(out);
                out.push(VitalEvent::Death { t_ms: since });
            }
        } else {
            self.empty_since = None;
            if key(life) >= ALIVE {
                self.dead = false;
            }
        }
    }

    fn flush(&mut self, out: &mut Vec<VitalEvent>) {
        if let Some((t_ms, _, life, barrier)) = self.pending.take() {
            out.push(VitalEvent::Taken {
                t_ms,
                life,
                barrier,
                left: self.life.unwrap_or(0.0),
            });
        }
    }
}

fn key(l: Level) -> f32 {
    match l {
        Level::At(v) | Level::AtLeast(v) => v,
    }
}

/// Follows the life globe from frame to frame.
pub struct Vitals {
    marker: Marker,
    /// Where the marker was found by the wide search, and how bright it was.
    spot: Option<(RectF, f32)>,
    checked: f64,
    present: bool,
    /// The globe last went away: when, the life left then, and whether that
    /// already counted as a death.
    gone: Option<(f64, f32, bool)>,
    tracker: VitalsTracker,
}

impl Vitals {
    pub fn new(marker: Marker) -> Self {
        Self {
            marker,
            spot: None,
            checked: f64::MIN,
            present: false,
            gone: None,
            tracker: VitalsTracker::default(),
        }
    }

    /// The wide search (another thread) found the marker at `r` in `frame`.
    pub fn found(&mut self, r: RectF, brightness: f32) {
        // The marker is opaque, so its brightness is constant; the highest
        // seen is the real one, lower is a fade.
        let known = self.spot.map_or(0.0, |s| 0.98 * s.1);
        self.spot = Some((r, brightness.max(known)));
    }

    pub fn life(&self) -> Option<f32> {
        self.tracker.life()
    }

    /// The globe is on screen as of the last frame.
    pub fn visible(&self) -> bool {
        self.present
    }

    /// The HUD is gone and its place is dark, as on a loading screen.
    pub fn dark(&self, frame: &Frame) -> bool {
        !self.present
            && self
                .spot
                .is_some_and(|(r, bright)| brightness(frame, r) < SHOWN * bright)
    }

    /// The death screen shows in the frame taken at `t_ms`. The HUD goes
    /// away the moment you die and the screen comes up a second or two
    /// later, so the death is dated back to that moment, and the life that
    /// was left then counts as taken.
    pub fn died(&mut self, t_ms: f64, out: &mut Vec<VitalEvent>) {
        let Some((at, life, counted)) = &mut self.gone else {
            return;
        };
        if *counted || *at > t_ms {
            return;
        }
        *counted = true;
        if *life > 0.0 {
            out.push(VitalEvent::Taken {
                t_ms: *at,
                life: *life,
                barrier: 0.0,
                left: 0.0,
            });
        }
        out.push(VitalEvent::Death { t_ms: *at });
    }

    fn lost(&mut self, t_ms: f64, out: &mut Vec<VitalEvent>) {
        if let Some(life) = self.tracker.life() {
            self.gone = Some((t_ms, life, self.tracker.dead));
        }
        self.tracker.lost(out);
    }

    pub fn pause(&mut self, out: &mut Vec<VitalEvent>) {
        self.present = false;
        self.checked = f64::MIN;
        self.tracker.lost(out);
    }

    pub fn update(&mut self, frame: &Frame, out: &mut Vec<VitalEvent>) {
        let Some((r, bright)) = self.spot else {
            return;
        };
        let reading = read_at(frame, r);
        // A drop only counts while the marker beside the globe still shows
        // at full brightness: fades and loading screens empty the globe too.
        let drop = reading.is_some_and(|x| self.tracker.drops(&x) || x.life == Level::At(0.0));
        if drop || frame.t_ms - self.checked >= CHECK_MS || frame.t_ms < self.checked {
            self.checked = frame.t_ms;
            self.present = self.marker.score_at(frame, r, 0.03 * r.2).0
                >= self.marker.spec.threshold
                && brightness(frame, r) >= SHOWN * bright;
        }
        if !self.present {
            self.lost(frame.t_ms, out);
        } else if let Some(x) = reading {
            self.tracker.push(frame.t_ms, x, out);
        }
    }
}

/// Mean brightness of a pixel rectangle.
pub fn brightness(frame: &Frame, r: RectF) -> f32 {
    let (x0, y0) = (r.0.max(0.0) as usize, r.1.max(0.0) as usize);
    let x1 = ((r.0 + r.2) as usize).min(frame.width as usize);
    let y1 = ((r.1 + r.3) as usize).min(frame.height as usize);
    let (mut sum, mut n) = (0u64, 0u64);
    for y in (y0..y1).step_by(2) {
        for x in (x0..x1).step_by(2) {
            let i = y * frame.stride + x * 4;
            sum += frame.data[i..i + 3].iter().map(|&v| v as u64).sum::<u64>();
            n += 3;
        }
    }
    if n == 0 { 0.0 } else { sum as f32 / n as f32 }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::OwnedFrame;

    const C: (f32, f32, f32) = (300.0, 300.0, 88.0);

    /// A globe in the game's colors: life and barrier as fill fractions.
    fn globe(life: f32, barrier: f32) -> OwnedFrame {
        let (cx, cy, r) = C;
        let mut f = OwnedFrame::new(600, 600, 0.0);
        for y in 0..600usize {
            for x in 0..600usize {
                let (dx, dy) = ((x as f32 - cx) / r, (y as f32 - cy) / r);
                let d = (dx * dx + dy * dy).sqrt();
                if d > 1.0 {
                    continue;
                }
                let level = (1.0 - dy / SPAN) / 2.0;
                let rgb: [u8; 3] = if barrier > 0.0 && d > 0.8 {
                    [90, 110, 178]
                } else if level > life {
                    [30, 34, 40]
                } else if level <= barrier {
                    [140, 21, 88]
                } else {
                    [140, 9, 34]
                };
                let i = y * f.stride + x * 4;
                f.data[i..i + 3].copy_from_slice(&[rgb[2], rgb[1], rgb[0]]);
            }
        }
        f
    }

    fn read(life: f32, barrier: f32) -> Option<Reading> {
        read_globe(&globe(life, barrier).view(), C.0, C.1, C.2)
    }

    fn near(l: Level, want: f32) -> bool {
        matches!(l, Level::At(v) if (v - want).abs() < 0.015)
    }

    #[test]
    fn reads_levels() {
        for want in [0.9, 0.7, 0.4, 0.15] {
            let r = read(want, 0.0).unwrap();
            assert!(near(r.life, want), "{want}: {r:?}");
        }
        assert_eq!(read(1.0, 0.0).unwrap().life, Level::At(1.0));
        assert_eq!(read(0.0, 0.0).unwrap().life, Level::At(0.0));
        let r = read(1.0, 0.5).unwrap();
        assert_eq!(r.life, Level::AtLeast(LIFE_SEEN));
        assert!(near(r.barrier, 0.5), "{r:?}");
        let r = read(0.6, 0.3).unwrap();
        assert!(near(r.life, 0.6) && near(r.barrier, 0.3), "{r:?}");
    }

    #[test]
    fn covered_globe_is_not_a_drop() {
        // A tooltip over the top half, and a cursor over the middle.
        for (x0, x1, y0, y1) in [(200, 400, 200, 300), (275, 325, 210, 250)] {
            let mut f = globe(1.0, 0.0);
            for y in y0..y1 {
                for x in x0..x1 {
                    let i = y * f.stride + x * 4;
                    f.data[i..i + 3].fill(if x1 == 400 { 25 } else { 200 });
                }
            }
            let r = read_globe(&f.view(), C.0, C.1, C.2);
            if x1 == 325 {
                assert_eq!(r, None);
            }
        }
    }

    fn run(steps: &[(f64, f32, f32)]) -> Vec<VitalEvent> {
        let mut t = VitalsTracker::default();
        let mut out = Vec::new();
        let mut now = 0.0;
        for &(until, life, barrier) in steps {
            while now < until {
                let r = Reading {
                    life: Level::At(life),
                    barrier: Level::At(barrier),
                };
                t.push(now, r, &mut out);
                now += 16.0;
            }
        }
        t.lost(&mut out);
        out
    }

    #[test]
    fn hits_heals_and_death() {
        let e = run(&[
            (500.0, 1.0, 0.0),
            (1000.0, 0.7, 0.0),
            (1500.0, 1.0, 0.0),
            (2000.0, 0.4, 0.0),
            (4000.0, 0.0, 0.0),
            // Still dead until life is back: one death.
            (4100.0, 0.05, 0.0),
            (5000.0, 0.0, 0.0),
            (6000.0, 1.0, 0.0),
        ]);
        let taken: f32 = e
            .iter()
            .map(|e| match e {
                VitalEvent::Taken { life, .. } => *life,
                _ => 0.0,
            })
            .sum();
        assert!((taken - 1.35).abs() < 0.01, "{taken} {e:?}");
        let deaths = e
            .iter()
            .filter(|e| matches!(e, VitalEvent::Death { .. }))
            .count();
        assert_eq!(deaths, 1, "{e:?}");
    }

    #[test]
    fn death_screen_counts_once() {
        let dir = std::env::temp_dir().join(format!("d4dps-died-{}", std::process::id()));
        let r = (100.0, 100.0, 90.0, 90.0);
        let f = globe(1.0, 0.0);
        let spec = serde_json::from_str(
            r#"{"name":"g","roi":[0.1,0.1,0.15,0.15],"readout":"life_globe"}"#,
        )
        .unwrap();
        crate::activity::teach_with(&f.view(), spec, &dir).unwrap();
        let marker = crate::activity::ActivityDetector::load_dir(&dir)
            .unwrap()
            .take_life_globe()
            .unwrap();
        let _ = std::fs::remove_dir_all(dir);
        let mut v = Vitals::new(marker);
        v.found(r, 50.0);
        v.tracker.life = Some(0.3);
        let mut out = Vec::new();
        v.lost(1000.0, &mut out);
        v.died(3000.0, &mut out);
        v.died(4000.0, &mut out);
        assert_eq!(
            out,
            vec![
                VitalEvent::Taken {
                    t_ms: 1000.0,
                    life: 0.3,
                    barrier: 0.0,
                    left: 0.0
                },
                VitalEvent::Death { t_ms: 1000.0 },
            ]
        );
    }

    #[test]
    fn expiring_barrier_is_not_damage() {
        assert!(run(&[(500.0, 1.0, 0.6), (1500.0, 1.0, 0.0)]).is_empty());
        assert!(run(&[(500.0, 1.0, 0.7), (1500.0, 1.0, 0.3)]).is_empty());
        let e = run(&[(500.0, 1.0, 0.6), (1500.0, 1.0, 0.5)]);
        assert!(
            matches!(e[..], [VitalEvent::Taken { life, barrier, .. }]
                if life == 0.0 && (barrier - 0.1).abs() < 0.001),
            "{e:?}"
        );
    }

    #[test]
    fn a_passing_glitch_is_ignored() {
        assert!(run(&[(496.0, 1.0, 0.0), (512.0, 0.3, 0.0), (900.0, 1.0, 0.0)]).is_empty());
    }
}
