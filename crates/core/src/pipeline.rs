//! Per-frame pipeline: ROI mask -> components -> glyph OCR -> tracker -> DPS.

use crate::cc::Components;
use crate::config::Config;
use crate::dps::{DpsMeter, DpsReport};
use crate::frame::Frame;
use crate::glyph::GlyphSet;
use crate::mask::{ColorLut, Mask, build_mask};
use crate::ocr::{Detection, OcrParams, OcrScratch, recognize};
use crate::tracker::{DamageEvent, Tracker};
use std::time::Instant;

#[derive(Clone, Copy, Debug, Default)]
pub struct StageTimes {
    pub mask_us: u32,
    pub cc_us: u32,
    pub ocr_us: u32,
    pub track_us: u32,
}

impl StageTimes {
    pub fn total_us(&self) -> u32 {
        self.mask_us + self.cc_us + self.ocr_us + self.track_us
    }
}

pub struct Pipeline {
    pub cfg: Config,
    lut: ColorLut,
    glyphs: GlyphSet,
    mask: Mask,
    comps: Components,
    scratch: OcrScratch,
    pub detections: Vec<Detection>,
    pub tracker: Tracker,
    pub meter: DpsMeter,
    pub events: Vec<DamageEvent>,
    pub times: StageTimes,
    /// Overflow displays ("-9,223,372,036,854,775,808") read so far; they
    /// are never added to any total.
    pub overflows_seen: u64,
}

impl Pipeline {
    pub fn new(cfg: Config, glyphs: GlyphSet) -> Self {
        Self {
            lut: ColorLut::new(&cfg),
            tracker: Tracker::new(cfg.tracker.clone()),
            meter: {
                let mut m = DpsMeter::new(cfg.dps_window_s);
                m.idle_reset_ms = cfg.session_idle_s as f64 * 1000.0;
                m
            },
            cfg,
            glyphs,
            mask: Mask::new(),
            comps: Components::default(),
            scratch: OcrScratch::default(),
            detections: Vec::new(),
            events: Vec::new(),
            times: StageTimes::default(),
            overflows_seen: 0,
        }
    }

    /// Load templates from `cfg.templates_dir`, or fall back to the synthetic font.
    pub fn from_config(cfg: Config) -> anyhow::Result<Self> {
        let glyphs = match &cfg.templates_dir {
            Some(d) => GlyphSet::load_dir(std::path::Path::new(d))?,
            None => crate::synth::builtin_glyphs(),
        };
        Ok(Self::new(cfg, glyphs))
    }

    /// Process one frame. New damage events for this frame are in `self.events`.
    pub fn process(&mut self, frame: &Frame) {
        let roi = self.cfg.roi_px(frame.width, frame.height);
        let (min_h, max_h) = self.cfg.glyph_height_px(frame.height);
        let t0 = Instant::now();
        build_mask(frame, roi, &self.lut, &mut self.mask);
        let t1 = Instant::now();
        let min_area = ((min_h * min_h) * 0.02).max(2.0) as u32;
        self.comps.label(&self.mask, min_area, (max_h * 1.2) as u32);
        self.comps.split_stacked(min_h);
        let t2 = Instant::now();
        let params = OcrParams {
            min_h,
            max_h,
            max_gap_frac: self.cfg.max_gap_frac,
            max_glyph_dist: self.cfg.max_glyph_dist,
            require_suffix: self.cfg.require_suffix,
            min_chars: self.cfg.min_chars,
        };
        recognize(
            &self.comps,
            &self.glyphs,
            &params,
            (roi.0, roi.1),
            &mut self.scratch,
            &mut self.detections,
        );
        let t3 = Instant::now();
        self.events.clear();
        self.tracker
            .update(frame.t_ms, &self.detections, &mut self.events);
        // Overflow sentinels never count; keep how many were seen.
        let before = self.events.len();
        self.events
            .retain(|e| e.class != crate::ocr::OVERFLOW_CLASS);
        self.overflows_seen += (before - self.events.len()) as u64;
        for e in &self.events {
            self.meter.push(e);
        }
        let t4 = Instant::now();
        let us = |a: Instant, b: Instant| (b - a).as_micros() as u32;
        self.times = StageTimes {
            mask_us: us(t0, t1),
            cc_us: us(t1, t2),
            ocr_us: us(t2, t3),
            track_us: us(t3, t4),
        };
    }

    pub fn report(&mut self, now_ms: f64) -> DpsReport {
        self.meter.report(now_ms)
    }

    pub fn mask(&self) -> &Mask {
        &self.mask
    }
    pub fn components(&self) -> &Components {
        &self.comps
    }
}
