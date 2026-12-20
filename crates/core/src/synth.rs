//! Synthetic damage-number font and scene generator for replay tests and
//! benchmarks. The glyph shapes are a plain 5x7 bitmap font, not the game's
//! font; real use needs templates extracted from game screenshots.

use crate::frame::OwnedFrame;
use crate::glyph::GlyphSet;
use crate::parse::parse_damage;

const FONT: &[(char, [&str; 7])] = &[
    (
        '0',
        [
            ".###.", "#...#", "#..##", "#.#.#", "##..#", "#...#", ".###.",
        ],
    ),
    (
        '1',
        [
            "..#..", ".##..", "..#..", "..#..", "..#..", "..#..", ".###.",
        ],
    ),
    (
        '2',
        [
            ".###.", "#...#", "....#", "...#.", "..#..", ".#...", "#####",
        ],
    ),
    (
        '3',
        [
            "####.", "....#", "....#", ".###.", "....#", "....#", "####.",
        ],
    ),
    (
        '4',
        [
            "...#.", "..##.", ".#.#.", "#..#.", "#####", "...#.", "...#.",
        ],
    ),
    (
        '5',
        [
            "#####", "#....", "####.", "....#", "....#", "#...#", ".###.",
        ],
    ),
    (
        '6',
        [
            "..##.", ".#...", "#....", "####.", "#...#", "#...#", ".###.",
        ],
    ),
    (
        '7',
        [
            "#####", "....#", "...#.", "..#..", ".#...", ".#...", ".#...",
        ],
    ),
    (
        '8',
        [
            ".###.", "#...#", "#...#", ".###.", "#...#", "#...#", ".###.",
        ],
    ),
    (
        '9',
        [
            ".###.", "#...#", "#...#", ".####", "....#", "...#.", ".##..",
        ],
    ),
    (
        'K',
        [
            "#...#", "#..#.", "#.#..", "##...", "#.#..", "#..#.", "#...#",
        ],
    ),
    (
        'M',
        [
            "#...#", "##.##", "#.#.#", "#.#.#", "#...#", "#...#", "#...#",
        ],
    ),
    (
        'B',
        [
            "####.", "#...#", "#...#", "####.", "#...#", "#...#", "####.",
        ],
    ),
    (
        'T',
        [
            "#####", "..#..", "..#..", "..#..", "..#..", "..#..", "..#..",
        ],
    ),
    (
        'Q',
        [
            ".###.", "#...#", "#...#", "#...#", "#.#.#", "#..#.", ".##.#",
        ],
    ),
];

fn glyph_rows(ch: char) -> Option<&'static [&'static str; 7]> {
    FONT.iter().find(|(c, _)| *c == ch).map(|(_, r)| r)
}

/// Scaled glyph bitmap of height `h`.
fn render_glyph(ch: char, h: usize) -> (Vec<bool>, usize, usize) {
    let rows = glyph_rows(ch).expect("glyph in font");
    let w = (h * 5 + 3) / 7;
    let mut bits = vec![false; w * h];
    for y in 0..h {
        for x in 0..w {
            let (sx, sy) = (x * 5 / w, y * 7 / h);
            bits[y * w + x] = rows[sy].as_bytes()[sx] == b'#';
        }
    }
    (bits, w, h)
}

pub fn builtin_glyphs() -> GlyphSet {
    GlyphSet::from_bitmaps(
        FONT.iter()
            .map(|(c, _)| {
                let (b, w, h) = render_glyph(*c, 28);
                (*c, b, w, h)
            })
            .collect(),
    )
}

/// Write the built-in font as template PNGs (format reference for real templates).
pub fn write_builtin_templates(dir: &std::path::Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(dir)?;
    for (c, _) in FONT {
        let (b, w, h) = render_glyph(*c, 28);
        let img = image::GrayImage::from_fn(w as u32, h as u32, |x, y| {
            image::Luma([if b[y as usize * w + x as usize] {
                255
            } else {
                0
            }])
        });
        img.save(dir.join(format!("{c}.png")))?;
    }
    Ok(())
}

pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E3779B97F4A7C15) | 1)
    }
    pub fn next_u64(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    pub fn f32(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Draw `text` with a dark outline, top-left at (x, y), glyph height h.
pub fn draw_text(
    f: &mut OwnedFrame,
    text: &str,
    x: i32,
    y: i32,
    h: usize,
    rgb: [u8; 3],
    alpha: f32,
) {
    let spacing = (h / 7).max(2) as i32;
    let outline = (h / 14).max(1) as i32;
    let mut cx = x;
    for ch in text.chars() {
        let (bits, w, gh, oy) = if ch == '.' {
            let s = (h / 6).max(2);
            (vec![true; s * s], s, s, (h - s) as i32)
        } else {
            let (b, w, gh) = render_glyph(ch, h);
            (b, w, gh, 0)
        };
        // Outline pass, then fill pass.
        for pass in 0..2 {
            for gy in 0..gh {
                for gx in 0..w {
                    if !bits[gy * w + gx] {
                        continue;
                    }
                    let r = if pass == 0 { outline } else { 0 };
                    for dy in -r..=r {
                        for dx in -r..=r {
                            let px = cx + gx as i32 + dx;
                            let py = y + oy + gy as i32 + dy;
                            if px < 0 || py < 0 || px >= f.width as i32 || py >= f.height as i32 {
                                continue;
                            }
                            let i = py as usize * f.stride + px as usize * 4;
                            let col = if pass == 0 { [10u8, 8, 6] } else { rgb };
                            for c in 0..3 {
                                let dst = &mut f.data[i + 2 - c];
                                *dst = (*dst as f32 * (1.0 - alpha) + col[c] as f32 * alpha) as u8;
                            }
                        }
                    }
                }
            }
        }
        cx += w as i32 + spacing;
    }
}

fn format_game(v: f64) -> String {
    const UNITS: [(f64, &str); 5] = [(1e15, "Q"), (1e12, "T"), (1e9, "B"), (1e6, "M"), (1e3, "K")];
    for (div, u) in UNITS {
        if v >= div {
            let m = v / div;
            return if m >= 100.0 {
                format!("{:.0}{u}", m)
            } else {
                format!("{:.1}{u}", m)
            };
        }
    }
    format!("{:.0}", v)
}

struct Popup {
    text: String,
    rgb: [u8; 3],
    x: f32,
    y: f32,
    born: f64,
}

/// A scene with a training dummy taking hits. Ground truth is the parsed
/// value of every spawned number.
pub struct Scene {
    pub width: u32,
    pub height: u32,
    pub fps: f64,
    pub hit_interval_ms: f64,
    pub hit_jitter_ms: f64,
    pub value_range: (f64, f64),
    rng: Rng,
    popups: Vec<Popup>,
    next_hit: f64,
    pub frame_no: u64,
    pub truth_total: u128,
    pub truth_hits: u64,
    pub truth_log: Vec<(f64, String)>,
    background: Vec<u8>,
}

impl Scene {
    pub fn new(width: u32, height: u32, fps: f64, seed: u64) -> Self {
        let mut rng = Rng::new(seed);
        let mut background = vec![0u8; width as usize * height as usize * 4];
        for y in 0..height as usize {
            for x in 0..width as usize {
                let i = (y * width as usize + x) * 4;
                let n = (rng.next_u64() & 15) as u8;
                // Dark, desaturated dungeon-ish gradient with noise.
                background[i] = 20 + (x * 30 / width as usize) as u8 + n;
                background[i + 1] = 22 + (y * 25 / height as usize) as u8 + n;
                background[i + 2] = 28 + n;
                background[i + 3] = 255;
            }
        }
        Self {
            width,
            height,
            fps,
            hit_interval_ms: 140.0,
            hit_jitter_ms: 60.0,
            value_range: (5e5, 5e15),
            rng,
            popups: Vec::new(),
            next_hit: 100.0,
            frame_no: 0,
            truth_total: 0,
            truth_hits: 0,
            truth_log: Vec::new(),
            background,
        }
    }

    pub fn next_frame(&mut self) -> OwnedFrame {
        let t = self.frame_no as f64 * 1000.0 / self.fps;
        self.frame_no += 1;
        let scale = self.height as f32 / 1080.0;
        while t >= self.next_hit {
            let (lo, hi) = (self.value_range.0.ln(), self.value_range.1.ln());
            let v = (lo + (hi - lo) * self.rng.f32() as f64).exp();
            let text = format_game(v);
            let crit = self.rng.f32() < 0.35;
            let rgb = if crit {
                [255, 190, 60]
            } else {
                [193, 176, 101]
            };
            let cx = self.width as f32 * 0.5 + (self.rng.f32() - 0.5) * 160.0 * scale;
            let cy = self.height as f32 * 0.42 + (self.rng.f32() - 0.5) * 60.0 * scale;
            self.truth_total += parse_damage(&text).expect("generator emits parseable text");
            self.truth_hits += 1;
            self.truth_log.push((self.next_hit, text.clone()));
            self.popups.push(Popup {
                text,
                rgb,
                x: cx,
                y: cy,
                born: self.next_hit,
            });
            self.next_hit +=
                self.hit_interval_ms + (self.rng.f32() as f64 - 0.5) * 2.0 * self.hit_jitter_ms;
        }
        let mut f = OwnedFrame {
            width: self.width,
            height: self.height,
            stride: self.width as usize * 4,
            data: self.background.clone(),
            t_ms: t,
        };
        // Dummy silhouette.
        let (dx, dy) = ((self.width / 2) as i32, (self.height as f32 * 0.55) as i32);
        for y in (dy - (120.0 * scale) as i32)..(dy + (120.0 * scale) as i32) {
            for x in (dx - (40.0 * scale) as i32)..(dx + (40.0 * scale) as i32) {
                let i = y as usize * f.stride + x as usize * 4;
                f.data[i] = 30;
                f.data[i + 1] = 45;
                f.data[i + 2] = 70;
            }
        }
        self.popups.retain(|p| t - p.born < 1100.0);
        for p in &self.popups {
            let age = (t - p.born) as f32;
            if age < 0.0 {
                continue;
            }
            // Pop-in scale, float up, fade out at the end.
            let pop = if age < 90.0 {
                1.35 - 0.35 * age / 90.0
            } else {
                1.0
            };
            let h = (26.0 * scale * pop) as usize;
            let alpha = if age > 850.0 {
                1.0 - (age - 850.0) / 250.0
            } else {
                1.0
            };
            let y = p.y - age * 0.07 * scale;
            let w_est = p.text.len() as f32 * h as f32 * 0.85;
            draw_text(
                &mut f,
                &p.text,
                (p.x - w_est / 2.0) as i32,
                y as i32,
                h,
                p.rgb,
                alpha.clamp(0.0, 1.0),
            );
        }
        f
    }
}
