//! The capture/OCR loop on its own thread. It owns the pipeline and the
//! session recorder, saves finished sessions, and publishes a `LiveState`
//! about 10 times a second as the `live` event.

use crate::settings::Settings;
use crate::store::Store;
use crossbeam_channel::{Receiver, Sender, TryRecvError};
use d4dps_core::activity::{RectF, RunInfo};
use d4dps_core::ocr::Detection;
use d4dps_core::session::SessionRecorder;
use d4dps_core::tracker::DamageEvent;
use d4dps_core::vitals::{Vitals, brightness};
use d4dps_core::{OwnedFrame, Pipeline, format_short};
use serde::Serialize;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tauri::{AppHandle, Emitter};

/// A run (Pit, Tower, Nightmare Dungeon, Echoing Hatred, Helltide) is one session from its tracker's
/// first sighting until "Dungeon cleared" or an abort. Loading screens and
/// fades between floors hide the whole HUD, tracker included, so they do
/// not count. Aborted means: after such a screen the HUD is back without the
/// tracker (you are in town) for this long.
const RUN_GRACE: Duration = Duration::from_secs(5);
/// Open-world activities with no loading screen to leave through (Helltide):
/// gone this long with the HUD up means you left the zone or it ended.
const ROAM_GRACE: Duration = Duration::from_secs(20);
/// Tracker missing this long with no loading screen (a panel left open, a
/// missed detection): the run is over anyway.
const RUN_MAX_GAP: Duration = Duration::from_secs(120);
/// How often the fight in progress is written to disk, so a crash, power
/// loss or Windows shutdown loses at most this much of it.
/// Hits read this long before the inventory was seen open are taken back.
const PANEL_LOOKBACK_MS: f64 = 1500.0;
const CHECKPOINT: Duration = Duration::from_secs(10);
/// How often to check that Diablo IV is still running.
const GAME_CHECK: Duration = Duration::from_secs(2);

/// The whole run being recorded.
struct Run {
    name: String,
    /// Tracker last seen.
    seen: Instant,
    /// A loading screen or fade (no HUD) happened since then.
    left_hud: bool,
    /// HUD back without the tracker since.
    hud_back: Option<Instant>,
}

impl Run {
    fn new(name: String, now: Instant) -> Self {
        Self {
            name,
            seen: now,
            left_hud: false,
            hud_back: None,
        }
    }

    /// Tracker not found at `now`; `hud` is whether the game HUD shows
    /// (`None`: no HUD marker, treated as a loading screen seen and HUD up).
    /// Helltide is entered and left by walking, not through a loading screen.
    fn roaming(&self) -> bool {
        self.name == "Helltide"
    }

    fn missing(&mut self, hud: Option<bool>, now: Instant) {
        if self.roaming() && hud != Some(false) {
            self.hud_back.get_or_insert(now);
            return;
        }
        match hud {
            Some(false) => {
                self.left_hud = true;
                self.hud_back = None;
            }
            Some(true) | None => {
                if hud.is_none() {
                    self.left_hud = true;
                }
                if self.left_hud {
                    self.hud_back.get_or_insert(now);
                }
            }
        }
    }

    fn aborted(&self, now: Instant) -> bool {
        let grace = if self.roaming() {
            ROAM_GRACE
        } else {
            RUN_GRACE
        };
        self.hud_back.is_some_and(|t| now.duration_since(t) > grace)
            || now.duration_since(self.seen) > RUN_MAX_GAP
    }
}

pub enum Cmd {
    EndFight,
    Reset,
    Reload(Box<Settings>),
    /// Save the current HUD area as the marker for this activity name.
    TeachActivity(String),
    /// Sessions were deleted: read the all-time record hit again.
    RecordsChanged,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct RecentHit {
    pub text: String,
    pub class: u8,
    pub ago_s: f64,
}

#[derive(Serialize, Clone, Debug, Default)]
#[serde(rename_all = "camelCase")]
pub struct LiveState {
    pub capturing: bool,
    pub status: String,
    pub source: String,
    pub frame_ms: f64,
    pub width: u32,
    pub height: u32,
    pub rolling_dps: f64,
    pub rolling_dps_text: String,
    pub fight_avg_dps: f64,
    pub fight_total: String,
    pub fight_total_f: f64,
    pub fight_secs: f64,
    pub fight_hits: u64,
    pub biggest_hit: f64,
    pub peak_dps: f64,
    pub record_hit: f64,
    pub in_fight: bool,
    pub recent: Vec<RecentHit>,
    /// Rolling DPS once per second, oldest first, up to 60 points.
    pub spark: Vec<f64>,
    pub last_saved_id: Option<i64>,
    /// Activity seen on screen right now, if a marker matches.
    pub activity: Option<String>,
    /// Floor of the current Pit or Tower run.
    pub floor: Option<u32>,
    /// Damage taken this fight as a fraction of maximum life, or `None`
    /// when the life globe cannot be read.
    pub life_taken: Option<f64>,
    pub deaths: usize,
    pub notice: Option<String>,
}

pub struct Engine {
    pub tx: Sender<Cmd>,
    pub live: Arc<Mutex<LiveState>>,
}

fn wall_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

trait Source {
    /// Hand the next frame to `cb`. Returns false when nothing changed (timeout).
    /// A callback avoids copying full-screen frames.
    fn next(&mut self, cb: &mut dyn FnMut(&OwnedFrame, bool)) -> anyhow::Result<bool>;
    fn name(&self) -> String;
    /// Ask for a full-screen frame next (live capture copies only the ROI).
    fn request_full(&mut self) {}
}

/// Replay of a video or folder (D4DPS_REPLAY), or the synthetic dummy when no
/// capture is available (development on non-Windows).
struct Replay {
    src: Box<dyn d4dps_core::source::FrameSource>,
    name: String,
    start: Instant,
    frame_no: u64,
}

impl Source for Replay {
    fn next(&mut self, cb: &mut dyn FnMut(&OwnedFrame, bool)) -> anyhow::Result<bool> {
        // Pace to the source frame rate.
        let due = Duration::from_secs_f64(self.frame_no as f64 / self.src.fps());
        if let Some(wait) = due.checked_sub(self.start.elapsed()) {
            std::thread::sleep(wait);
        }
        self.frame_no += 1;
        match self.src.next_frame()? {
            Some(mut f) => {
                f.t_ms = self.start.elapsed().as_secs_f64() * 1000.0;
                cb(&f, true);
                Ok(true)
            }
            None => {
                std::thread::sleep(Duration::from_millis(200));
                Ok(false)
            }
        }
    }
    fn name(&self) -> String {
        self.name.clone()
    }
}

fn open_replay() -> Option<Box<dyn Source>> {
    if let Ok(p) = std::env::var("D4DPS_REPLAY") {
        let path = PathBuf::from(&p);
        if let Ok(src) = d4dps_core::source::open_path(&path, None) {
            return Some(Box::new(Replay {
                src,
                name: format!("Replay: {p}"),
                start: Instant::now(),
                frame_no: 0,
            }));
        }
    }
    if cfg!(not(windows)) || std::env::var("D4DPS_DEMO").is_ok() {
        let mut scene = d4dps_core::synth::Scene::new(1920, 1080, 60.0, 1);
        scene.hit_interval_ms = 250.0;
        scene.value_range = (2e11, 2e13);
        let src = Box::new(d4dps_core::source::Synthetic {
            scene,
            frames: u64::MAX,
        });
        return Some(Box::new(Replay {
            src,
            name: "Demo (synthetic dummy)".into(),
            start: Instant::now(),
            frame_no: 0,
        }));
    }
    None
}

#[cfg(windows)]
struct Live {
    cap: d4dps_core::capture_win::DesktopDuplication,
}

#[cfg(windows)]
impl Source for Live {
    fn next(&mut self, cb: &mut dyn FnMut(&OwnedFrame, bool)) -> anyhow::Result<bool> {
        match self.cap.next_frame_full(50)? {
            Some((f, full)) => {
                cb(f, full);
                Ok(true)
            }
            None => Ok(false),
        }
    }
    fn name(&self) -> String {
        format!("Screen {}×{}", self.cap.width, self.cap.height)
    }
    fn request_full(&mut self) {
        self.cap.request_full();
    }
}

/// Capture index in use, or -1 when not capturing a screen (for the UI).
pub static CAPTURE_OUTPUT: std::sync::atomic::AtomicI32 = std::sync::atomic::AtomicI32::new(-1);

/// The monitor to capture: the one Diablo IV is on (auto), else the chosen
/// one. Auto falls back to the primary monitor until the game is seen.
#[cfg(windows)]
fn wanted_output(settings: &Settings) -> u32 {
    use d4dps_core::capture_win::{list_outputs, output_at};
    if !settings.monitor_auto {
        return settings.monitor;
    }
    crate::overlay::game_center()
        .and_then(|(x, y)| output_at(x, y))
        .or_else(|| {
            list_outputs()
                .into_iter()
                .find(|o| o.primary)
                .map(|o| o.index)
        })
        .unwrap_or(0)
}

fn open_source(settings: &Settings, roi: [f32; 4]) -> anyhow::Result<Box<dyn Source>> {
    use std::sync::atomic::Ordering;
    CAPTURE_OUTPUT.store(-1, Ordering::Relaxed);
    if let Some(r) = open_replay() {
        return Ok(r);
    }
    #[cfg(windows)]
    {
        let idx = wanted_output(settings);
        // Down to the bottom edge, so the life globe is in every frame too.
        let area = [roi[0], roi[1], roi[2], 1.0 - roi[1]];
        let cap = d4dps_core::capture_win::DesktopDuplication::new(idx, Some(area))?;
        CAPTURE_OUTPUT.store(idx as i32, Ordering::Relaxed);
        Ok(Box::new(Live { cap }))
    }
    #[cfg(not(windows))]
    {
        let _ = (settings, roi);
        anyhow::bail!("no capture on this OS")
    }
}

pub fn spawn(app: AppHandle, settings: Settings, config_dir: PathBuf, db_path: PathBuf) -> Engine {
    let (tx, rx) = crossbeam_channel::unbounded();
    let live = Arc::new(Mutex::new(LiveState {
        status: "Starting".into(),
        ..Default::default()
    }));
    let live2 = live.clone();
    std::thread::Builder::new()
        .name("engine".into())
        .spawn(move || run(app, settings, config_dir, db_path, rx, live2))
        .expect("spawn engine thread");
    Engine { tx, live }
}

fn run(
    app: AppHandle,
    mut settings: Settings,
    config_dir: PathBuf,
    db_path: PathBuf,
    rx: Receiver<Cmd>,
    live: Arc<Mutex<LiveState>>,
) {
    let mut store = match Store::open(&db_path) {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("session store unavailable: {e:#}");
            None
        }
    };
    let checkpoint = db_path.with_file_name("unsaved_session.json");
    let recovered = recover(&mut store, &checkpoint);
    let snapshots = SnapshotWriter::spawn(db_path.with_file_name("hit_snapshots"));
    // Last session saved in this app run: the overlay's post-run summary and
    // the "review" hotkey open it. Kept across settings reloads.
    let mut last_saved: Option<i64> = None;
    'outer: loop {
        let cfg = settings.core_config(&config_dir);
        let roi = cfg.roi;
        let mut pipe = match Pipeline::from_config(cfg.clone()) {
            Ok(p) => p,
            Err(e) => {
                set_status(
                    &app,
                    &live,
                    format!("Templates failed to load: {e:#}"),
                    false,
                );
                std::thread::sleep(Duration::from_secs(2));
                continue;
            }
        };
        let mut recorder =
            SessionRecorder::new(cfg.session_idle_s, cfg.min_session_s, cfg.dps_window_s);
        let mut source = match open_source(&settings, roi) {
            Ok(s) => s,
            Err(e) => {
                set_status(
                    &app,
                    &live,
                    format!("Capture unavailable: {e:#}. Retrying."),
                    false,
                );
                // Keep handling commands while waiting.
                for _ in 0..20 {
                    if let Ok(Cmd::Reload(s)) = rx.try_recv() {
                        settings = *s;
                        continue 'outer;
                    }
                    std::thread::sleep(Duration::from_millis(100));
                }
                continue;
            }
        };
        let source_name = source.name();
        let mut record_hit = store
            .as_ref()
            .and_then(|s| s.record_hit().ok())
            .unwrap_or(0.0);
        let mut recent: VecDeque<(f64, String, u8)> = VecDeque::new();
        let mut spark: VecDeque<f64> = VecDeque::new();
        let mut last_spark = 0.0f64;
        let mut last_emit = Instant::now();
        let mut peak = 0f64;
        let mut biggest = 0f64;
        let mut fight_start: Option<f64> = None;
        let mut frame_ms_avg = 0.0f64;
        let mut now_ms = 0.0f64;
        let (mut w, mut h) = (0, 0);
        let markers = config_dir.join("activities");
        let act = ActivityWorker::spawn(markers.clone(), cfg.templates_dir.clone());
        let bosses = BossWorker::spawn(&markers);
        let mut boss_looks = Vec::new();
        let mut act_due = false;
        let mut look_due = false;
        let mut vitals = d4dps_core::activity::ActivityDetector::load_dir(&markers)
            .ok()
            .and_then(|mut d| d.take_life_globe())
            .map(Vitals::new);
        let mut vital_events = Vec::new();
        // The Pit or Tower run being logged (floors, tier, walking).
        let mut logged: Option<String> = None;
        let mut activity: Option<String> = None;
        // Last whole-run activity seen and when: menus, the map and loading
        // screens hide the tracker for a while without ending the run.
        let mut seen_overflows = 0u64;
        let mut run: Option<Run> = None;
        let mut last_checkpoint = Instant::now();
        let mut was_active = false;
        let replaying = std::env::var_os("D4DPS_REPLAY").is_some();
        let mut checkpointed = false;
        let mut last_game_check = Instant::now();
        // The run whose "Dungeon cleared" was already handled, so the session
        // is not ended again while the cleared tracker stays on screen.
        let mut cleared_run: Option<String> = None;
        // The inventory (alone or beside the blacksmith, a vendor or the
        // stash) is open: its gold total reads like a damage number.
        let mut panel_open = false;
        let mut activity_votes: std::collections::HashMap<String, u32> = Default::default();
        let mut last_full_req = Instant::now();
        let mut last_look = Instant::now();
        let mut teach: Option<String> = None;
        let mut notice: Option<String> = recovered.then(|| {
            "Recovered a fight that was not saved when the app or Windows last closed.".to_string()
        });
        let activity_roi = settings.activity_roi;

        // End the fight: save its session (if any) and clear the live
        // numbers, so the Live view and overlay stop with it.
        macro_rules! end_fight {
            () => {{
                if let Some(rec) = recorder.finish() {
                    last_saved = save(&mut store, rec.clone(), &mut activity_votes).or(last_saved);
                    record_hit = record_hit.max(rec.summary.biggest_hit as f64);
                }
                pipe.meter.reset_fight();
                pipe.tracker.reset();
                peak = 0.0;
                biggest = 0.0;
                fight_start = None;
                recent.clear();
            }};
        }

        loop {
            // Commands.
            loop {
                match rx.try_recv() {
                    Ok(Cmd::Reload(s)) => {
                        if let Some(rec) = recorder.finish() {
                            let _ = save(&mut store, rec.clone(), &mut activity_votes);
                        }
                        settings = *s;
                        continue 'outer;
                    }
                    Ok(Cmd::EndFight) => end_fight!(),
                    Ok(Cmd::RecordsChanged) => {
                        record_hit = store
                            .as_ref()
                            .and_then(|s| s.record_hit().ok())
                            .unwrap_or(0.0);
                    }
                    Ok(Cmd::TeachActivity(name)) => {
                        teach = Some(name);
                        source.request_full();
                        act_due = true;
                    }
                    Ok(Cmd::Reset) => {
                        let _ = recorder.finish(); // discard
                        pipe.meter.reset_fight();
                        pipe.tracker.reset();
                        peak = 0.0;
                        biggest = 0.0;
                        fight_start = None;
                    }
                    Err(TryRecvError::Empty) => break,
                    Err(TryRecvError::Disconnected) => return,
                }
            }

            // Checkpoint the fight in progress; drop the file once it ended
            // (it was saved or discarded the normal way).
            if last_checkpoint.elapsed() >= CHECKPOINT {
                last_checkpoint = Instant::now();
                match recorder.snapshot() {
                    Some(mut rec) => {
                        rec.summary.label = leading(&activity_votes);
                        checkpointed = write_checkpoint(&checkpoint, &rec).is_ok();
                    }
                    None if checkpointed => {
                        let _ = std::fs::remove_file(&checkpoint);
                        checkpointed = false;
                    }
                    None => {}
                }
            }
            if checkpointed && !recorder.active() {
                let _ = std::fs::remove_file(&checkpoint);
                checkpointed = false;
            }
            // Diablo IV closed or crashed: end the run (and any fight) now.
            if last_game_check.elapsed() >= GAME_CHECK {
                last_game_check = Instant::now();
                if (run.is_some() || recorder.active())
                    && std::env::var_os("D4DPS_REPLAY").is_none()
                    && crate::overlay::game_running() == Some(false)
                {
                    let left = run.take().map(|r| r.name);
                    cleared_run = None;
                    end_fight!();
                    notice = Some(match left {
                        Some(n) => format!("Diablo IV closed. {n} run ended and saved."),
                        None => "Diablo IV closed. Fight saved.".into(),
                    });
                }
            }
            if last_look.elapsed() >= BOSS_LOOK {
                last_look = Instant::now();
                source.request_full();
                look_due = true;
            }
            if last_full_req.elapsed() >= Duration::from_secs(1) {
                last_full_req = Instant::now();
                source.request_full();
                act_due = true;
                // Auto monitor: Diablo IV moved to another screen.
                #[cfg(windows)]
                {
                    let cur = CAPTURE_OUTPUT.load(std::sync::atomic::Ordering::Relaxed);
                    if settings.monitor_auto && cur >= 0 && wanted_output(&settings) as i32 != cur {
                        if let Some(rec) = recorder.finish() {
                            let _ = save(&mut store, rec.clone(), &mut activity_votes);
                        }
                        continue 'outer;
                    }
                }
            }
            let mut events = Vec::new();
            let mut loading = false;
            let mut run_info: Option<(f64, RunInfo)> = None;
            let mut full_frame_seen = false;
            let mut new_overflows = 0u64;
            let mut hold_next: Option<bool> = None;
            let mut cleared_now = false;
            let mut hud_now: Option<bool> = None;
            let mut taught: Option<Result<String, String>> = None;
            let mut snap: Option<(OwnedFrame, Vec<Detection>)> = None;
            // Read the screen only while Diablo IV is in front: anything else
            // (a browser, a video, the desktop after the game closed) can
            // show text that looks like damage numbers.
            let game_front = replaying || crate::overlay::game_in_front();
            let got = source.next(&mut |frame: &OwnedFrame, full: bool| {
                w = frame.width;
                h = frame.height;
                now_ms = frame.t_ms;
                if let Some(v) = &mut vitals {
                    if game_front && !panel_open {
                        let view = frame.view();
                        v.update(&view, &mut vital_events);
                        // The whole HUD is gone and its place is dark.
                        loading = v.dark(&view);
                    } else {
                        v.pause(&mut vital_events);
                    }
                }
                if !game_front {
                    return;
                }
                full_frame_seen = full;
                // Activity detection runs on its own thread (a wide search
                // takes tens of ms); hand it a copy of the full frame.
                if full && look_due {
                    look_due = false;
                    bosses.look(frame);
                }
                if full && act_due && act.idle() {
                    let job = ActJob {
                        frame: frame.clone(),
                        teach: teach.clone(),
                        roi: activity_roi,
                    };
                    if act.tx.try_send(job).is_ok() {
                        act_due = false;
                        teach = None;
                    }
                }
                let t0 = Instant::now();
                pipe.process(&frame.view());
                frame_ms_avg = frame_ms_avg * 0.95 + t0.elapsed().as_secs_f64() * 1000.0 * 0.05;
                events = pipe.events.clone();
                // A "0" read is never a hit.
                events.retain(|e| e.correction || e.delta > 0);
                if settings.hit_snapshots && events.iter().any(|e| !e.correction) {
                    snap = Some((frame.clone(), pipe.detections.clone()));
                }
                new_overflows = pipe.overflows_seen - seen_overflows;
                seen_overflows = pipe.overflows_seen;
            });
            let _ = full_frame_seen;
            while let Ok(r) = act.rx.try_recv() {
                match r {
                    ActResult::Detected(found, cleared, hud) => {
                        panel_open = false;
                        hold_next = Some(found.as_ref().is_some_and(|f| f.1));
                        activity = found.map(|f| f.0);
                        cleared_now = cleared;
                        hud_now = hud;
                    }
                    ActResult::Panel(t) => {
                        if !panel_open {
                            // The panel opened up to one detection pass
                            // (about a second) before it was seen: take back
                            // what was read since then.
                            let since = t - PANEL_LOOKBACK_MS;
                            let dropped = recorder.drop_since(since);
                            pipe.meter.drop_since(since);
                            recent.retain(|(rt, _, _)| *rt < since);
                            if dropped > 0 && !recorder.active() {
                                peak = 0.0;
                                biggest = 0.0;
                                fight_start = None;
                            }
                        }
                        panel_open = true;
                    }
                    ActResult::Globe(r, bright) => {
                        if let Some(v) = &mut vitals {
                            v.found(r, bright);
                        }
                    }
                    ActResult::Died(t) => {
                        if let Some(v) = &mut vitals {
                            v.died(t, &mut vital_events);
                        }
                    }
                    ActResult::Run(t, info) => run_info = Some((t, info)),
                    ActResult::Taught(t) => taught = Some(t),
                }
            }
            if let Some(h) = hold_next {
                let now = Instant::now();
                if h && let Some(name) = activity.clone() {
                    if cleared_now {
                        // Run complete: its session ends now, not after the
                        // looting and glyph upgrades that follow.
                        if cleared_run.as_deref() != Some(name.as_str()) {
                            end_fight!();
                            notice = Some(format!("{name} cleared. Session saved."));
                            cleared_run = Some(name);
                        }
                        run = None;
                    } else {
                        cleared_run = None;
                        match &mut run {
                            // A different run (Pit -> Tower) ends the current
                            // one, but only across a loading screen: inside a
                            // run a one-off misread keeps the run as it is.
                            Some(r) if r.name != name && r.left_hud => {
                                end_fight!();
                                run = Some(Run::new(name, now));
                            }
                            Some(r) => {
                                r.seen = now;
                                r.left_hud = false;
                                r.hud_back = None;
                            }
                            None => run = Some(Run::new(name, now)),
                        }
                    }
                } else if let Some(r) = &mut run {
                    r.missing(hud_now, now);
                    if r.aborted(now) {
                        // Back in town without the tracker: the run was left
                        // or aborted. End its session now.
                        let name = r.name.clone();
                        run = None;
                        cleared_run = None;
                        end_fight!();
                        notice = Some(format!("{name} left. Session saved."));
                    }
                } else if !h {
                    cleared_run = None;
                }
                recorder.hold = run.is_some();
            }
            // Floors, tier and walking are logged for Pit and Tower runs only.
            let to_log = run
                .as_ref()
                .map(|r| r.name.clone())
                .filter(|n| n == "Pit" || n == "Tower");
            if to_log != logged {
                match to_log {
                    Some(_) => recorder.start_run(now_ms),
                    None => recorder.end_run(now_ms),
                }
                logged = to_log;
            }
            if let Some((t, info)) = run_info {
                recorder.run_info(t, &info);
            }
            boss_looks.extend(bosses.rx.try_iter());
            for (t, shows) in boss_looks.drain(..) {
                // A panel covers the tracker.
                if shows || !panel_open {
                    recorder.boss(t, shows);
                }
            }
            pipe.meter.hold = recorder.boss_holds(now_ms);
            if let Some(t) = taught.take() {
                notice = Some(match t {
                    Ok(n) => format!("Saved the HUD marker for {n}"),
                    Err(e) => format!("Could not save the marker: {e}"),
                });
            }
            if recorder.active()
                && let Some(a) = &activity
            {
                *activity_votes.entry(a.clone()).or_default() += 1;
            }
            // After "Dungeon cleared", numbers still floating on screen (and
            // hits on leftovers) must not start a new session or keep the
            // live meter running until the tracker goes away.
            if panel_open {
                events.clear();
            }
            if cleared_run.is_some() {
                events.clear();
                pipe.meter.reset_fight();
            }
            match got {
                Ok(true) => {
                    if let Some((frame, dets)) = snap.take() {
                        snapshots.send(frame, dets, &events);
                    }
                    for e in &events {
                        if !e.correction {
                            recent.push_front((e.t_ms, e.text.clone(), e.class));
                            biggest = biggest.max(e.delta as f64);
                            if fight_start.is_none() {
                                fight_start = Some(e.t_ms);
                            }
                        }
                    }
                    recent.truncate(10);
                    let finished = recorder.push(&events, now_ms, wall_ms());
                    recorder.note_overflow(new_overflows);
                    recorder.loading(now_ms, loading);
                    let globe = vitals.as_ref().is_some_and(|v| v.visible());
                    if globe || !vital_events.is_empty() {
                        recorder.vitals(now_ms, globe, &vital_events);
                        vital_events.clear();
                    }
                    if new_overflows > 0 {
                        notice = Some("The game showed an overflowed number (like -9,223,372,036,854,775,808). It was not counted.".into());
                    }
                    if let Some(rec) = finished {
                        last_saved =
                            save(&mut store, rec.clone(), &mut activity_votes).or(last_saved);
                        record_hit = record_hit.max(rec.summary.biggest_hit as f64);
                    }
                }
                Ok(false) => {
                    // No new frame (static screen): still let idle sessions end.
                    now_ms += 50.0;
                    if let Some(rec) = recorder.push(&[], now_ms, wall_ms()) {
                        last_saved =
                            save(&mut store, rec.clone(), &mut activity_votes).or(last_saved);
                    }
                }
                Err(e) => {
                    set_status(
                        &app,
                        &live,
                        format!("Capture error: {e:#}. Restarting."),
                        false,
                    );
                    std::thread::sleep(Duration::from_millis(500));
                    continue 'outer;
                }
            }

            // The fight ended by itself (idle cutoff; saved or, if too short,
            // dropped): clear the live numbers with it.
            if was_active && !recorder.active() {
                pipe.meter.reset_fight();
                peak = 0.0;
                biggest = 0.0;
                fight_start = None;
                recent.clear();
            }
            was_active = recorder.active();
            if last_emit.elapsed() >= Duration::from_millis(100) {
                last_emit = Instant::now();
                let r = pipe.report(now_ms);
                let in_fight = recorder.active();
                crate::overlay::set_in_fight(in_fight);
                crate::overlay::set_has_summary(last_saved.is_some());
                if !in_fight && fight_start.is_some() && r.fight_hits == 0 {
                    fight_start = None;
                }
                if let Some(s) = fight_start
                    && now_ms - s >= cfg.dps_window_s as f64 * 1000.0
                {
                    peak = peak.max(r.rolling_dps);
                }
                if now_ms - last_spark >= 1000.0 {
                    last_spark = now_ms;
                    spark.push_back(r.rolling_dps);
                    while spark.len() > 60 {
                        spark.pop_front();
                    }
                }
                let taken = recorder.vitals_so_far();
                let state = LiveState {
                    capturing: true,
                    status: if in_fight {
                        "In combat".into()
                    } else if !game_front {
                        "Waiting for Diablo IV".into()
                    } else {
                        "Waiting for damage".into()
                    },
                    source: source_name.clone(),
                    frame_ms: frame_ms_avg,
                    width: w,
                    height: h,
                    rolling_dps: r.rolling_dps,
                    rolling_dps_text: format_short(r.rolling_dps),
                    fight_avg_dps: r.fight_dps,
                    fight_total: r.fight_total.to_string(),
                    fight_total_f: r.fight_total as f64,
                    fight_secs: r.fight_secs,
                    fight_hits: r.fight_hits,
                    biggest_hit: biggest,
                    peak_dps: peak,
                    record_hit: record_hit.max(biggest),
                    in_fight,
                    recent: recent
                        .iter()
                        .map(|(t, s, c)| RecentHit {
                            text: s.clone(),
                            class: *c,
                            ago_s: (now_ms - t) / 1000.0,
                        })
                        .collect(),
                    spark: spark.iter().copied().collect(),
                    last_saved_id: last_saved,
                    // The run's name while one is held, so the label does not
                    // flicker when the tracker is briefly hidden.
                    activity: run
                        .as_ref()
                        .map(|r| r.name.clone())
                        .or_else(|| activity.clone()),
                    floor: recorder.floor(),
                    life_taken: taken.map(|t| t.0),
                    deaths: taken.map_or(0, |t| t.1),
                    notice: notice.take(),
                };
                if let Ok(mut l) = live.lock() {
                    *l = state.clone();
                }
                let _ = app.emit("live", &state);
            }
        }
    }
}

fn save(
    store: &mut Option<Store>,
    mut rec: d4dps_core::session::SessionRecord,
    votes: &mut std::collections::HashMap<String, u32>,
) -> Option<i64> {
    // Label with the activity seen most during the session.
    rec.summary.label = leading(votes);
    votes.clear();
    let id = store
        .as_mut()?
        .save(&rec)
        .map_err(|e| eprintln!("saving session: {e:#}"))
        .ok()?;
    Some(id)
}

fn leading(votes: &std::collections::HashMap<String, u32>) -> String {
    votes
        .iter()
        .max_by_key(|(_, n)| **n)
        .map(|(k, _)| k.clone())
        .unwrap_or_else(|| "Other".into())
}

fn write_checkpoint(path: &Path, rec: &d4dps_core::session::SessionRecord) -> anyhow::Result<()> {
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(rec)?)?;
    std::fs::rename(tmp, path)?;
    Ok(())
}

/// Save a fight left by a crash or shutdown (see `CHECKPOINT`).
fn recover(store: &mut Option<Store>, path: &Path) -> bool {
    let Ok(text) = std::fs::read(path) else {
        return false;
    };
    let rec: Option<d4dps_core::session::SessionRecord> = serde_json::from_slice(&text).ok();
    let saved = match (rec, store.as_mut()) {
        (Some(rec), Some(st)) => st.save(&rec).is_ok(),
        _ => false,
    };
    let _ = std::fs::remove_file(path);
    saved
}

fn set_status(app: &AppHandle, live: &Arc<Mutex<LiveState>>, status: String, capturing: bool) {
    let mut st = live.lock().map(|l| l.clone()).unwrap_or_default();
    st.status = status;
    st.capturing = capturing;
    if let Ok(mut l) = live.lock() {
        *l = st.clone();
    }
    let _ = app.emit("live", &st);
}

struct ActJob {
    frame: OwnedFrame,
    teach: Option<String>,
    roi: [f32; 4],
}

enum ActResult {
    /// (activity name, whole run) or nothing recognized, whether a run-end
    /// marker ("Dungeon cleared") shows, and whether the game HUD shows
    /// (only looked for when no activity is found).
    Detected(Option<(String, bool)>, bool, Option<bool>),
    /// The inventory panel is open in the frame taken at this time (ms,
    /// pipeline clock). Activity is not judged then: the panel covers the
    /// tracker and moves the HUD.
    Panel(f64),
    /// Where the life globe's marker is, and its brightness.
    Globe(RectF, f32),
    /// The death screen shows in the frame taken at this time (ms).
    Died(f64),
    /// Pit or Tower details in the frame taken at this time (ms).
    Run(f64, RunInfo),
    Taught(Result<String, String>),
}

/// Time between looks for the boss line. Bosses can die in seconds.
const BOSS_LOOK: Duration = Duration::from_millis(200);

/// Background thread for the tracker's "Slay the <boss>" line. Separate from
/// `ActivityWorker`, whose searches can take most of a second.
struct BossWorker {
    tx: Option<Sender<OwnedFrame>>,
    /// Frame time (ms) and whether the line showed in it.
    rx: Receiver<(f64, bool)>,
}

impl BossWorker {
    fn spawn(dir: &Path) -> Self {
        // No queue: a frame that comes while it is busy is skipped.
        let (tx, frames) = crossbeam_channel::bounded::<OwnedFrame>(0);
        let (out, rx) = crossbeam_channel::unbounded();
        let watch = d4dps_core::activity::BossWatch::load_dir(dir)
            .ok()
            .flatten();
        let tx = watch.map(|mut watch| {
            std::thread::Builder::new()
                .name("boss".into())
                .spawn(move || {
                    for f in frames {
                        if let Some(shows) = watch.check(&f.view()) {
                            let _ = out.send((f.t_ms, shows));
                        }
                    }
                })
                .expect("spawn boss thread");
            tx
        });
        Self { tx, rx }
    }

    fn look(&self, frame: &OwnedFrame) {
        if let Some(tx) = &self.tx {
            let _ = tx.try_send(frame.clone());
        }
    }
}

/// Background thread for HUD marker search and "Teach this activity".
struct ActivityWorker {
    tx: Sender<ActJob>,
    rx: Receiver<ActResult>,
    busy: Arc<std::sync::atomic::AtomicBool>,
}

impl ActivityWorker {
    fn spawn(dir: PathBuf, templates: Option<String>) -> Self {
        let (tx, jobs) = crossbeam_channel::bounded::<ActJob>(1);
        let (out, rx) = crossbeam_channel::unbounded();
        let busy = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let b = busy.clone();
        std::thread::Builder::new()
            .name("activity".into())
            .spawn(move || {
                use d4dps_core::activity::{ActivityDetector, Anchor, teach};
                let mut det = ActivityDetector::load_dir(&dir).unwrap_or_default();
                let digits = templates
                    .and_then(|t| d4dps_core::glyph::GlyphSet::load_dir(Path::new(&t)).ok());
                for job in jobs {
                    b.store(true, std::sync::atomic::Ordering::Relaxed);
                    let view = job.frame.view();
                    if let Some(name) = job.teach {
                        let r = teach(&view, &name, job.roi, Anchor::Right, &dir)
                            .map(|_| name.clone())
                            .map_err(|e| format!("{e:#}"));
                        if r.is_ok() {
                            det = ActivityDetector::load_dir(&dir).unwrap_or_default();
                        }
                        let _ = out.send(ActResult::Taught(r));
                    }
                    if det.panel_open(&view) {
                        let _ = out.send(ActResult::Panel(view.t_ms));
                        b.store(false, std::sync::atomic::Ordering::Relaxed);
                        continue;
                    }
                    // The death screen hides the HUD, globe included.
                    if let Some(r) = det.life_globe(&view) {
                        let _ = out.send(ActResult::Globe(r, brightness(&view, r)));
                    } else if det.dead(&view) {
                        let _ = out.send(ActResult::Died(view.t_ms));
                    }
                    let found = det
                        .detect_marker(&view)
                        .map(|(m, _)| (m.spec.name.clone(), m.spec.whole_run));
                    // Only worth the search while a run's tracker shows.
                    let cleared = found.as_ref().is_some_and(|f| f.1) && det.run_ended(&view);
                    let hud = if found.is_none() {
                        det.hud_visible(&view)
                    } else {
                        Some(true)
                    };
                    if let Some(d) = &digits
                        && !cleared
                        && found
                            .as_ref()
                            .is_some_and(|f| f.0 == "Pit" || f.0 == "Tower")
                    {
                        let _ = out.send(ActResult::Run(view.t_ms, det.run_info(&view, d)));
                    }
                    let _ = out.send(ActResult::Detected(found, cleared, hud));
                    b.store(false, std::sync::atomic::Ordering::Relaxed);
                }
            })
            .expect("spawn activity thread");
        Self { tx, rx, busy }
    }

    fn idle(&self) -> bool {
        !self.busy.load(std::sync::atomic::Ordering::Relaxed) && self.tx.is_empty()
    }
}

type SnapJob = (u64, OwnedFrame, Vec<Detection>, Vec<DamageEvent>);

/// Writes "Save hit snapshots" files on its own thread, so PNG encoding
/// never slows the meter. Frames are dropped while it is busy, and it stops
/// after `MAX` frames per app run to bound disk use.
struct SnapshotWriter {
    tx: crossbeam_channel::Sender<SnapJob>,
    n: std::cell::Cell<u64>,
}

impl SnapshotWriter {
    const MAX: u64 = 400;

    fn spawn(dir: PathBuf) -> Self {
        let (tx, rx) = crossbeam_channel::bounded::<SnapJob>(4);
        std::thread::Builder::new()
            .name("hit-snapshots".into())
            .spawn(move || {
                for (n, frame, dets, events) in rx {
                    if let Err(e) =
                        d4dps_core::snapshot::write(&dir, n, wall_ms(), &frame, &dets, &events)
                    {
                        eprintln!("hit snapshot: {e:#}");
                    }
                }
            })
            .ok();
        Self {
            tx,
            n: std::cell::Cell::new(0),
        }
    }

    fn send(&self, frame: OwnedFrame, dets: Vec<Detection>, events: &[DamageEvent]) {
        let n = self.n.get();
        if n >= Self::MAX || !events.iter().any(|e| !e.correction) {
            return;
        }
        if self.tx.try_send((n, frame, dets, events.to_vec())).is_ok() {
            self.n.set(n + 1);
        }
    }
}
