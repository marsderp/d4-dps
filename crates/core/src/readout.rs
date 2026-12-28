//! Small HUD numbers next to a text marker ("Pit Depth 2", "(Tier 100)").
//! The HUD uses the same typeface as damage numbers, so the damage glyph
//! templates read it.

use crate::activity::RectF;
use crate::frame::Frame;
use crate::glyph::{GlyphSet, crop, normalize};

/// Largest template distance to accept a digit.
const MAX_DIST: f32 = 0.24;

/// The whole number that starts right after the text at `r` (pixels), or
/// `None` when what follows is not a clean run of digits.
pub fn number_after(frame: &Frame, r: RectF, glyphs: &GlyphSet) -> Option<u32> {
    let (fw, fh) = (frame.width as i32, frame.height as i32);
    let line = r.3; // marker height, a bit more than a line of text
    let x0 = ((r.0 + r.2) as i32).clamp(0, fw);
    let x1 = ((r.0 + r.2 + 3.2 * line) as i32).clamp(0, fw);
    let y0 = ((r.1 - 0.1 * line) as i32).clamp(0, fh);
    let y1 = ((r.1 + 1.1 * line) as i32).clamp(0, fh);
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    if w < 8 || h < 8 {
        return None;
    }
    // Text brightness, from the marker's own letters.
    let mut text = Vec::new();
    for y in y0..y1 {
        for x in (r.0.max(0.0) as i32)..x0 {
            text.push(luma(frame, x, y));
        }
    }
    text.sort_unstable();
    let bright = *text.get(text.len().saturating_mul(97) / 100)? as f32;
    let dark = text[text.len() / 4] as f32;
    if bright - dark < 40.0 {
        return None;
    }
    let cut = (dark + 0.55 * (bright - dark)) as u8;
    let bits: Vec<bool> = (0..h * w)
        .map(|i| luma(frame, x0 + (i % w) as i32, y0 + (i / w) as i32) > cut)
        .collect();
    // Glyphs are separated by empty columns.
    let col = |x: usize| (0..h).any(|y| bits[y * w + x]);
    let (mut value, mut n, mut last_end) = (0u32, 0, None::<usize>);
    let mut digit_h = 0usize;
    let mut x = 0;
    while x < w {
        if !col(x) {
            x += 1;
            continue;
        }
        let s = x;
        while x < w && col(x) {
            x += 1;
        }
        let cell: Vec<bool> = (0..h)
            .flat_map(|y| (s..x).map(move |c| (y, c)))
            .map(|(y, c)| bits[y * w + c])
            .collect();
        let (g, gw, gh) = crop(&cell, x - s, h);
        if gh * 3 < h {
            // A speck (a spark behind the text) is not a glyph.
            continue;
        }
        if let Some(e) = last_end
            && (s - e) as f32 > 0.5 * digit_h as f32
        {
            break; // a space: the number is over
        }
        let (ch, d) = glyphs.classify(&normalize(&g, gw, gh), gw as f32 / gh as f32);
        let taller = digit_h > 0 && gh as f32 > 1.15 * digit_h as f32;
        let Some(v) = ch.to_digit(10).filter(|_| d <= MAX_DIST && !taller) else {
            break; // ")" or the map key badge
        };
        value = value * 10 + v;
        n += 1;
        digit_h = digit_h.max(gh);
        last_end = Some(x);
        if n > 4 {
            return None;
        }
    }
    (n > 0).then_some(value)
}

fn luma(f: &Frame, x: i32, y: i32) -> u8 {
    let i = y as usize * f.stride + x as usize * 4;
    let p = &f.data[i..i + 3];
    ((29 * p[0] as u32 + 150 * p[1] as u32 + 77 * p[2] as u32) >> 8) as u8
}
