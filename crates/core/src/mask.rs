//! Color masking. A 32x32x32 lookup table (5 bits per channel) maps a pixel to
//! a color-class id (0 = background, 1.. = class index + 1). The LUT is 32 KiB,
//! so it stays in L1/L2 and the per-pixel cost is a shift, an or, and a load.

use crate::config::Config;
use crate::frame::Frame;
use rayon::prelude::*;

/// Flag bit for weak (hysteresis) pixels in the mask.
pub const WEAK: u8 = 0x80;

pub struct ColorLut {
    lut: Vec<u8>,
}

fn rgb_to_hsv(r: f32, g: f32, b: f32) -> (f32, f32, f32) {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * (((g - b) / d).rem_euclid(6.0))
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max == 0.0 { 0.0 } else { d / max };
    (h, s, max)
}

impl ColorLut {
    pub fn new(cfg: &Config) -> Self {
        let mut lut = vec![0u8; 32 * 32 * 32];
        for r in 0..32u32 {
            for g in 0..32u32 {
                for b in 0..32u32 {
                    // bin centre
                    let f = |c: u32| ((c << 3) | 4) as f32 / 255.0;
                    let (h, s, v) = rgb_to_hsv(f(r), f(g), f(b));
                    // Strong match: class id. Weak match (anti-aliased thin
                    // strokes, slightly darker or greyer): class id | WEAK.
                    // Components start only on strong pixels but grow
                    // through weak ones, so serifs and thin arcs stay attached.
                    let strong = cfg
                        .colors
                        .iter()
                        .position(|c| c.count && c.matches(h, s, v));
                    let id = match strong {
                        Some(i) => (i + 1) as u8,
                        None => cfg
                            .colors
                            .iter()
                            .position(|c| c.count && c.weak().matches(h, s, v))
                            .map(|i| (i + 1) as u8 | WEAK)
                            .unwrap_or(0),
                    };
                    lut[((r << 10) | (g << 5) | b) as usize] = id;
                }
            }
        }
        Self { lut }
    }

    #[inline(always)]
    pub fn classify_bgra(&self, b: u8, g: u8, r: u8) -> u8 {
        let idx = ((r as usize >> 3) << 10) | ((g as usize >> 3) << 5) | (b as usize >> 3);
        // SAFETY: idx < 32768 by construction.
        unsafe { *self.lut.get_unchecked(idx) }
    }
}

/// Class mask for the ROI. `data[y * w + x]` is the class id.
pub struct Mask {
    pub w: usize,
    pub h: usize,
    pub data: Vec<u8>,
}

impl Default for Mask {
    fn default() -> Self {
        Self::new()
    }
}

impl Mask {
    pub fn new() -> Self {
        Self {
            w: 0,
            h: 0,
            data: Vec::new(),
        }
    }
}

/// Fill `mask` with class ids for the ROI (x0, y0, w, h) of `frame`.
/// Rows are processed in parallel; the buffer is reused between frames.
pub fn build_mask(frame: &Frame, roi: (u32, u32, u32, u32), lut: &ColorLut, mask: &mut Mask) {
    let (x0, y0, w, h) = (
        roi.0 as usize,
        roi.1 as usize,
        roi.2 as usize,
        roi.3 as usize,
    );
    mask.w = w;
    mask.h = h;
    mask.data.resize(w * h, 0);
    let stride = frame.stride;
    let data = frame.data;
    mask.data
        .par_chunks_mut(w)
        .enumerate()
        .for_each(|(ry, out)| {
            let row = &data[(y0 + ry) * stride + x0 * 4..(y0 + ry) * stride + (x0 + w) * 4];
            for (o, px) in out.iter_mut().zip(row.as_chunks::<4>().0) {
                *o = lut.classify_bgra(px[0], px[1], px[2]);
            }
        });
}
