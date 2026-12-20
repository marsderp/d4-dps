//! Group components into numbers and recognize them.

use crate::cc::{Component, Components};
use crate::glyph::{GlyphSet, normalize};
use crate::parse::parse_damage;

/// Class id for the game's overflow display: a long integer with no suffix,
/// such as "-9,223,372,036,854,775,808" (i64::MIN). It is tracked so it is
/// read once, then kept out of every total.
pub const OVERFLOW_CLASS: u8 = 0x7f;

#[derive(Clone, Debug)]
pub struct Detection {
    pub text: String,
    pub value: u128,
    pub class: u8,
    /// Bounding box in frame coordinates.
    pub x0: f32,
    pub y0: f32,
    pub x1: f32,
    pub y1: f32,
    /// Mean template distance (lower is better).
    pub score: f32,
}

impl Detection {
    pub fn cx(&self) -> f32 {
        (self.x0 + self.x1) * 0.5
    }
    pub fn cy(&self) -> f32 {
        (self.y0 + self.y1) * 0.5
    }
    pub fn h(&self) -> f32 {
        self.y1 - self.y0
    }
}

pub struct OcrParams {
    pub min_h: f32,
    pub max_h: f32,
    pub max_gap_frac: f32,
    pub max_glyph_dist: f32,
    pub require_suffix: bool,
    pub min_chars: usize,
}

/// Scratch buffers reused across frames.
#[derive(Default)]
pub struct OcrScratch {
    bits: Vec<bool>,
    order: Vec<usize>,
    used: Vec<bool>,
}

fn glyph_bits(c: &Component, comps: &Components, bits: &mut Vec<bool>) {
    let (w, h) = (c.w() as usize, c.h() as usize);
    bits.clear();
    bits.resize(w * h, false);
    for &(x, y) in &comps.pixels[c.px_start..c.px_end] {
        bits[(y - c.y0) as usize * w + (x - c.x0) as usize] = true;
    }
}

pub fn recognize(
    comps: &Components,
    glyphs: &GlyphSet,
    p: &OcrParams,
    offset: (u32, u32),
    scratch: &mut OcrScratch,
    out: &mut Vec<Detection>,
) {
    out.clear();
    let cs = &comps.comps;
    // Tall components are glyph candidates; small ones may be punctuation.
    scratch.order.clear();
    scratch.order.extend((0..cs.len()).filter(|&i| {
        let h = cs[i].h() as f32;
        h >= p.min_h && h <= p.max_h && cs[i].w() as f32 <= h * 1.6
    }));
    scratch.order.sort_by_key(|&i| cs[i].x0);
    scratch.used.clear();
    scratch.used.resize(cs.len(), false);

    let order = scratch.order.clone();
    for (oi, &seed) in order.iter().enumerate() {
        if scratch.used[seed] {
            continue;
        }
        scratch.used[seed] = true;
        let mut group = vec![seed];
        let (mut gx1, gh, gcy, class) = (
            cs[seed].x1,
            cs[seed].h() as f32,
            cs[seed].cy(),
            cs[seed].class,
        );
        for &j in &order[oi + 1..] {
            if scratch.used[j] {
                continue;
            }
            let c = &cs[j];
            if c.x0 as f32 > gx1 as f32 + p.max_gap_frac * gh * 2.0 {
                break; // sorted by x: nothing further can join
            }
            let hr = c.h() as f32 / gh;
            if c.class == class
                && (0.7..=1.35).contains(&hr)
                && (c.cy() - gcy).abs() < 0.3 * gh
                && c.x0 as f32 <= gx1 as f32 + p.max_gap_frac * gh + 1.0
            {
                scratch.used[j] = true;
                group.push(j);
                gx1 = gx1.max(c.x1);
            }
        }
        // Two numbers side by side on one line join into one group. Split
        // where a gap is clearly wider than the rest (glyph spacing is even
        // within one number).
        group.sort_by_key(|&i| cs[i].x0);
        // A gap holding a '.' or ',' is measured without it.
        let gaps: Vec<i64> = group
            .windows(2)
            .map(|w| {
                let (a, b) = (&cs[w[0]], &cs[w[1]]);
                let raw = b.x0 as i64 - a.x1 as i64;
                let dot = cs.iter().find(|c| {
                    c.class == class
                        && (c.h() as f32) < gh * 0.45
                        && (c.w() as f32) <= gh * 0.35
                        && c.x0 + 1 >= a.x1
                        && c.x1 <= b.x0 + 1
                });
                match dot {
                    Some(d) => (raw - d.w() as i64) / 2,
                    None => raw,
                }
            })
            .collect();
        let mut parts: Vec<Vec<usize>> = vec![vec![group[0]]];
        if !gaps.is_empty() {
            let mut sorted = gaps.clone();
            sorted.sort();
            let base = sorted[0].max(1) as f32;
            for (k, &g) in gaps.iter().enumerate() {
                if g as f32 > base * 2.5 && g as f32 > gh * 0.45 {
                    parts.push(Vec::new());
                }
                parts.last_mut().unwrap().push(group[k + 1]);
            }
        }
        for part in parts {
            read_group(cs, comps, glyphs, p, offset, scratch, &part, class, out);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn read_group(
    cs: &[Component],
    comps: &Components,
    glyphs: &GlyphSet,
    p: &OcrParams,
    offset: (u32, u32),
    scratch: &mut OcrScratch,
    group: &[usize],
    class: u8,
    out: &mut Vec<Detection>,
) {
    let gx0 = cs[group[0]].x0;
    let gx1 = group.iter().map(|&i| cs[i].x1).max().unwrap();
    let gy0 = group.iter().map(|&i| cs[i].y0).min().unwrap();
    let gy1 = group.iter().map(|&i| cs[i].y1).max().unwrap();
    let line_h = (gy1 - gy0 + 1) as f32;
    // Punctuation: small blobs of the same class in a gap between two
    // glyphs, near the baseline. Video compression and thin strokes leave
    // specks too, so a blob must sit fully inside a gap, have a minimum
    // size, and each gap keeps only its largest blob; at most one '.'.
    let mut xs: Vec<(u32, u32)> = group.iter().map(|&i| (cs[i].x0, cs[i].x1)).collect();
    xs.sort_unstable();
    let min_dot = (line_h * 0.09).max(1.5);
    let mut cand: Vec<(usize, u32, char, u32)> = Vec::new(); // (gap, x0, ch, area)
    for (k, c) in cs.iter().enumerate() {
        if c.class != class || group.contains(&k) {
            continue;
        }
        let h = c.h() as f32;
        let w = c.w() as f32;
        // Commas in the large crit font reach about 0.4 of the line height.
        if !(h < line_h * 0.45
            && w <= line_h * 0.35
            && w >= min_dot
            && h >= min_dot
            && c.x0 > gx0
            && c.x1 < gx1
            && (c.y1 as f32 - gy1 as f32).abs() <= line_h * 0.3
            // A dot or comma starts in the lower part of the line.
            && c.y0 as f32 >= gy0 as f32 + line_h * 0.55
            && c.area >= 2)
        {
            continue;
        }
        let Some(gap) = xs
            .windows(2)
            .position(|p| c.x0 + 1 >= p[0].1 && c.x1 <= p[1].0 + 1)
        else {
            continue;
        };
        // A comma reaches below the baseline and is taller than wide.
        let below = c.y1 as f32 > gy1 as f32 + line_h * 0.06;
        let ch = if below && h > w * 1.3 { ',' } else { '.' };
        match cand.iter_mut().find(|t| t.0 == gap) {
            Some(t) if t.3 >= c.area => {}
            Some(t) => *t = (gap, c.x0, ch, c.area),
            None => cand.push((gap, c.x0, ch, c.area)),
        }
    }
    if cand.iter().filter(|t| t.2 == '.').count() > 1 {
        let keep = cand
            .iter()
            .filter(|t| t.2 == '.')
            .map(|t| t.3)
            .max()
            .unwrap_or(0);
        let mut kept = false;
        cand.retain(|t| {
            if t.2 != '.' {
                return true;
            }
            let k = !kept && t.3 == keep;
            kept |= k;
            k
        });
    }
    let mut items: Vec<(u32, char, f32)> = cand.iter().map(|t| (t.1, t.2, 0.0)).collect();
    let mut dist_sum = 0f32;
    let mut ok = true;
    for &i in group {
        let c = &cs[i];
        glyph_bits(c, comps, &mut scratch.bits);
        let grid = normalize(&scratch.bits, c.w() as usize, c.h() as usize);
        let (ch, d) = glyphs.classify(&grid, c.w() as f32 / c.h() as f32);
        // Small glyphs (1080p and lower) lose detail to anti-aliasing, so
        // allow a bit more distance below about 24 px.
        let slack = 1.0 + ((24.0 - c.h() as f32) / 24.0).clamp(0.0, 0.5);
        if d > p.max_glyph_dist * slack {
            ok = false;
            break;
        }
        dist_sum += d;
        items.push((c.x0, ch, d));
    }
    if !ok {
        return;
    }
    items.sort_by_key(|t| t.0);
    let text: String = items.iter().map(|t| t.1).collect();
    if text.len() < p.min_chars {
        return;
    }
    let has_suffix = text.ends_with(['k', 'K', 'M', 'B', 'T', 'Q']);
    let digits = text.chars().filter(|c| c.is_ascii_digit()).count();
    // The game's 64-bit overflow ("-9,223,372,036,854,775,808"): 19 digits
    // at the i64 limit, no suffix. With abbreviated numbers on, any 16+
    // digit plain number is that bug (real hits use a suffix by then).
    let at_limit = !has_suffix
        && digits >= 19
        && parse_damage(&text).is_some_and(|v| v >= 9_223_372_036_854_775_000);
    if at_limit || (!has_suffix && p.require_suffix && digits >= 16) {
        // Report it as a sentinel worth 0: read once, never added.
        out.push(Detection {
            text: text.clone(),
            value: 0,
            class: OVERFLOW_CLASS,
            x0: (gx0 + offset.0) as f32,
            y0: (gy0 + offset.1) as f32,
            x1: (gx1 + offset.0) as f32,
            y1: (gy1 + offset.1) as f32,
            score: dist_sum / group.len() as f32,
        });
        return;
    }
    if p.require_suffix && !has_suffix {
        return;
    }
    if let Some(value) = parse_damage(&text) {
        out.push(Detection {
            text,
            value,
            class,
            x0: (gx0 + offset.0) as f32,
            y0: (gy0 + offset.1) as f32,
            x1: (gx1 + offset.0) as f32,
            y1: (gy1 + offset.1) as f32,
            score: dist_sum / group.len() as f32,
        });
    }
}
