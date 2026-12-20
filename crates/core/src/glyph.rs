//! Fixed-font glyph recognition by template matching.
//! Each glyph is resampled to a GW x GH occupancy grid plus its aspect ratio;
//! the nearest template by mean absolute difference wins.

use anyhow::{Context, Result};
use std::path::Path;

pub const GW: usize = 10;
pub const GH: usize = 14;

pub const GLYPH_CHARS: &[char] = &[
    '0', '1', '2', '3', '4', '5', '6', '7', '8', '9', 'k', 'K', 'M', 'B', 'T', 'Q',
];

/// Template file name for a glyph. Windows file names ignore case, so the
/// lowercase k is stored as `k_lower.png`.
pub fn template_file(ch: char) -> String {
    if ch.is_ascii_lowercase() {
        format!("{ch}_lower.png")
    } else {
        format!("{ch}.png")
    }
}

/// The template file for `ch` and its existing `@n` variants.
pub fn template_paths(dir: &Path, ch: char) -> Vec<std::path::PathBuf> {
    let main = template_file(ch);
    let stem = main.trim_end_matches(".png").to_string();
    let mut out = Vec::new();
    if dir.join(&main).exists() {
        out.push(dir.join(&main));
    }
    for n in 1..10 {
        let p = dir.join(format!("{stem}@{n}.png"));
        if p.exists() {
            out.push(p);
        }
    }
    out
}

/// First free variant path for `ch` (the plain name if unused).
pub fn next_template_path(dir: &Path, ch: char) -> Option<std::path::PathBuf> {
    let main = template_file(ch);
    if !dir.join(&main).exists() {
        return Some(dir.join(main));
    }
    let stem = main.trim_end_matches(".png").to_string();
    (1..10)
        .map(|n| dir.join(format!("{stem}@{n}.png")))
        .find(|p| !p.exists())
}

#[derive(Clone)]
pub struct Template {
    pub ch: char,
    pub grid: [f32; GW * GH],
    pub aspect: f32, // w / h
}

/// Resample a binary bitmap (row-major, w*h) to the normalized grid by area averaging.
pub fn normalize(bits: &[bool], w: usize, h: usize) -> [f32; GW * GH] {
    let mut grid = [0f32; GW * GH];
    let mut cnt = [0f32; GW * GH];
    for y in 0..h {
        let gy = (y * GH / h).min(GH - 1);
        for x in 0..w {
            let gx = (x * GW / w).min(GW - 1);
            let i = gy * GW + gx;
            cnt[i] += 1.0;
            if bits[y * w + x] {
                grid[i] += 1.0;
            }
        }
    }
    // Upsample case (glyph smaller than grid): cells without samples copy nearest.
    for gy in 0..GH {
        for gx in 0..GW {
            let i = gy * GW + gx;
            if cnt[i] == 0.0 {
                let sx = gx * w / GW;
                let sy = gy * h / GH;
                grid[i] = if bits[sy.min(h - 1) * w + sx.min(w - 1)] {
                    1.0
                } else {
                    0.0
                };
            } else {
                grid[i] /= cnt[i];
            }
        }
    }
    grid
}

pub struct GlyphSet {
    pub templates: Vec<Template>,
}

impl GlyphSet {
    pub fn from_bitmaps(items: Vec<(char, Vec<bool>, usize, usize)>) -> Self {
        let templates = items
            .into_iter()
            .map(|(ch, bits, w, h)| {
                let (bits, w, h) = crop(&bits, w, h);
                Template {
                    ch,
                    grid: normalize(&bits, w, h),
                    aspect: w as f32 / h as f32,
                }
            })
            .collect();
        Self { templates }
    }

    /// Load `<dir>/<ch>.png` for each glyph char. Foreground = luminance > 127 with alpha > 127.
    /// Missing files are skipped (e.g. no Q.png until you see one in game).
    /// Load `<char>.png` (lowercase letters: `<char>_lower.png`) plus any
    /// variants `<same stem>@<n>.png`, for example `8@1.png` cut from a
    /// different capture. Each variant is matched like its own template.
    pub fn load_dir(dir: &Path) -> Result<Self> {
        let mut items = Vec::new();
        let mut chars = 0;
        for &ch in GLYPH_CHARS {
            let mut found = false;
            for p in template_paths(dir, ch) {
                let img = image::open(&p)
                    .with_context(|| format!("loading {}", p.display()))?
                    .to_rgba8();
                let (w, h) = (img.width() as usize, img.height() as usize);
                let bits: Vec<bool> = img
                    .pixels()
                    .map(|p| p[3] > 127 && (p[0] as u32 + p[1] as u32 + p[2] as u32) > 3 * 127)
                    .collect();
                let (bits, w, h) = crop(&bits, w, h);
                items.push((ch, bits, w, h));
                found = true;
            }
            chars += found as usize;
        }
        anyhow::ensure!(
            chars >= 10,
            "need at least 0-9 templates in {}",
            dir.display()
        );
        Ok(Self::from_bitmaps(items))
    }

    /// Returns (char, distance in 0..1).
    pub fn classify(&self, grid: &[f32; GW * GH], aspect: f32) -> (char, f32) {
        let mut best = (' ', f32::MAX);
        for t in &self.templates {
            let mut d = 0f32;
            for i in 0..GW * GH {
                d += (grid[i] - t.grid[i]).abs();
            }
            d /= (GW * GH) as f32;
            // Aspect penalty separates '1' from wide glyphs whose grids stretch alike.
            d += 0.5 * (aspect - t.aspect).abs().min(1.0);
            if d < best.1 {
                best = (t.ch, d);
            }
        }
        best
    }
}

/// Crop a bitmap to its foreground bounding box.
pub fn crop(bits: &[bool], w: usize, h: usize) -> (Vec<bool>, usize, usize) {
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for y in 0..h {
        for x in 0..w {
            if bits[y * w + x] {
                x0 = x0.min(x);
                x1 = x1.max(x);
                y0 = y0.min(y);
                y1 = y1.max(y);
            }
        }
    }
    if x0 > x1 {
        return (bits.to_vec(), w, h);
    }
    let (cw, ch) = (x1 - x0 + 1, y1 - y0 + 1);
    let mut out = vec![false; cw * ch];
    for y in 0..ch {
        for x in 0..cw {
            out[y * cw + x] = bits[(y + y0) * w + x + x0];
        }
    }
    (out, cw, ch)
}
