//! Calibration helpers: estimate digit height (UI scale), dump the color
//! mask for visual checking, and extract glyph crops to build templates.

use crate::cc::Components;
use crate::config::Config;
use crate::frame::Frame;
use crate::mask::{ColorLut, Mask, build_mask};
use anyhow::Result;
use std::path::Path;

pub struct CalibrationResult {
    /// Median digit-like component height in px, if any were found.
    pub median_glyph_h: Option<f32>,
    pub candidates: usize,
    /// Suggested `glyph_height_ref` for 1080p at the current ui_scale.
    pub suggested_ref: Option<[f32; 2]>,
}

fn label_loose(frame: &Frame, cfg: &Config) -> (Mask, Components, (u32, u32, u32, u32)) {
    let lut = ColorLut::new(cfg);
    let roi = cfg.roi_px(frame.width, frame.height);
    let mut mask = Mask::new();
    build_mask(frame, roi, &lut, &mut mask);
    let mut comps = Components::default();
    comps.label(&mask, 4, frame.height / 8);
    (mask, comps, roi)
}

/// Digit-like: aspect 0.3..1.0 and at least one neighbor of similar height
/// on the same line within one glyph height.
fn digit_like(comps: &Components) -> Vec<usize> {
    let cs = &comps.comps;
    (0..cs.len())
        .filter(|&i| {
            let c = &cs[i];
            let a = c.w() as f32 / c.h() as f32;
            if !(0.3..=1.0).contains(&a) || c.h() < 6 {
                return false;
            }
            cs.iter().enumerate().any(|(j, d)| {
                j != i
                    && d.class == c.class
                    && (d.h() as f32 / c.h() as f32 - 1.0).abs() < 0.2
                    && (d.cy() - c.cy()).abs() < c.h() as f32 * 0.25
                    && (d.x0 as i64 - c.x1 as i64)
                        .abs()
                        .min((c.x0 as i64 - d.x1 as i64).abs())
                        < c.h() as i64
            })
        })
        .collect()
}

pub fn estimate(frame: &Frame, cfg: &Config) -> CalibrationResult {
    let (_, comps, _) = label_loose(frame, cfg);
    let idx = digit_like(&comps);
    let mut hs: Vec<f32> = idx.iter().map(|&i| comps.comps[i].h() as f32).collect();
    hs.sort_by(|a, b| a.total_cmp(b));
    let median = hs.get(hs.len() / 2).copied();
    let suggested = median.map(|m| {
        let s = cfg.scale(frame.height);
        [(m * 0.55 / s).floor(), (m * 1.8 / s).ceil()]
    });
    CalibrationResult {
        median_glyph_h: median,
        candidates: hs.len(),
        suggested_ref: suggested,
    }
}

/// Save the class mask as a color PNG (black = background).
pub fn save_mask_png(frame: &Frame, cfg: &Config, path: &Path) -> Result<()> {
    let (mask, _, _) = label_loose(frame, cfg);
    const PAL: [[u8; 3]; 6] = [
        [0, 0, 0],
        [255, 255, 255],
        [255, 220, 0],
        [255, 140, 0],
        [200, 80, 255],
        [0, 200, 255],
    ];
    let img = image::RgbImage::from_fn(mask.w as u32, mask.h as u32, |x, y| {
        let c = mask.data[y as usize * mask.w + x as usize] as usize;
        image::Rgb(PAL[c.min(PAL.len() - 1)])
    });
    img.save(path)?;
    Ok(())
}

/// Write each digit-like component as `glyph_<n>.png` (white on black).
/// Rename the files to `0.png`..`9.png`, `K.png`, `M.png`, `B.png`, `T.png`,
/// `Q.png` and point `templates_dir` at the folder.
pub fn extract_glyphs(frame: &Frame, cfg: &Config, dir: &Path, start: usize) -> Result<usize> {
    std::fs::create_dir_all(dir)?;
    let (_, comps, _) = label_loose(frame, cfg);
    let mut n = start;
    for i in digit_like(&comps) {
        let c = &comps.comps[i];
        let mut img = image::GrayImage::new(c.w(), c.h());
        for &(x, y) in &comps.pixels[c.px_start..c.px_end] {
            img.put_pixel(x - c.x0, y - c.y0, image::Luma([255]));
        }
        img.save(dir.join(format!("glyph_{n:04}.png")))?;
        n += 1;
    }
    Ok(n - start)
}

/// Cut labeled glyphs out of a screenshot: `bbox` (x, y, w, h in pixels)
/// holds exactly one damage number whose text is `text`, e.g. "2,556k".
/// Every color class is used, counted or not. Writes one template per
/// character into `dir` unless the file exists and `overwrite` is false.
/// With `variant`, an existing template is kept and the glyph is added as
/// the next `<char>@<n>.png` variant instead.
/// Returns the characters written.
pub fn label_glyphs(
    frame: &Frame,
    cfg: &Config,
    bbox: (u32, u32, u32, u32),
    text: &str,
    dir: &Path,
    overwrite: bool,
    variant: bool,
) -> Result<String> {
    let mut cfg = cfg.clone();
    for c in &mut cfg.colors {
        c.count = true;
    }
    cfg.roi = [
        bbox.0 as f32 / frame.width as f32,
        bbox.1 as f32 / frame.height as f32,
        bbox.2 as f32 / frame.width as f32,
        bbox.3 as f32 / frame.height as f32,
    ];
    let (_, comps, _) = label_loose(frame, &cfg);
    let tall: f32 = comps.comps.iter().map(|c| c.h()).max().unwrap_or(0) as f32;
    let mut glyphs: Vec<&crate::cc::Component> = comps
        .comps
        .iter()
        .filter(|c| c.h() as f32 >= tall * 0.6)
        .collect();
    glyphs.sort_by_key(|c| c.x0);
    let chars: Vec<char> = text.chars().filter(|c| !matches!(c, '.' | ',')).collect();
    anyhow::ensure!(
        glyphs.len() == chars.len(),
        "found {} glyphs in the box but \"{}\" has {} characters (besides . and ,): {:?}",
        glyphs.len(),
        text,
        chars.len(),
        glyphs
            .iter()
            .map(|c| (c.x0, c.x1, c.y0, c.y1))
            .collect::<Vec<_>>()
    );
    std::fs::create_dir_all(dir)?;
    let mut written = String::new();
    for (c, ch) in glyphs.iter().zip(chars) {
        let mut path = dir.join(crate::glyph::template_file(ch));
        if path.exists() && variant {
            match crate::glyph::next_template_path(dir, ch) {
                Some(p) => path = p,
                None => continue,
            }
        } else if path.exists() && !overwrite {
            continue;
        }
        let mut img = image::GrayImage::new(c.w(), c.h());
        for &(x, y) in &comps.pixels[c.px_start..c.px_end] {
            img.put_pixel(x - c.x0, y - c.y0, image::Luma([255]));
        }
        img.save(path)?;
        written.push(ch);
    }
    Ok(written)
}
