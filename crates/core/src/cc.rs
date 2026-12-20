//! Connected components (8-connectivity) over the class mask. Components are
//! formed per class id, so touching numbers of different colors stay apart.

use crate::mask::{Mask, WEAK};

#[derive(Clone, Debug)]
pub struct Component {
    pub class: u8,
    pub x0: u32,
    pub y0: u32,
    pub x1: u32, // inclusive
    pub y1: u32, // inclusive
    pub area: u32,
    /// Range into `Components::pixels`.
    pub px_start: usize,
    pub px_end: usize,
}

impl Component {
    pub fn w(&self) -> u32 {
        self.x1 - self.x0 + 1
    }
    pub fn h(&self) -> u32 {
        self.y1 - self.y0 + 1
    }
    pub fn cy(&self) -> f32 {
        (self.y0 + self.y1) as f32 * 0.5
    }
}

#[derive(Default)]
pub struct Components {
    pub comps: Vec<Component>,
    pub pixels: Vec<(u32, u32)>,
    visited: Vec<bool>,
    stack: Vec<(u32, u32)>,
    /// Per-pixel stamp used when re-splitting an oversized blob.
    stamp: Vec<u32>,
    stamp_id: u32,
    blob: Vec<(u32, u32)>,
}

impl Components {
    pub fn label(&mut self, mask: &Mask, min_area: u32, max_h: u32) {
        let (w, h) = (mask.w, mask.h);
        self.comps.clear();
        self.pixels.clear();
        self.visited.clear();
        self.visited.resize(w * h, false);
        for y in 0..h {
            let row = y * w;
            for x in 0..w {
                let c = mask.data[row + x];
                // Seeds are strong pixels only.
                if c == 0 || c & WEAK != 0 || self.visited[row + x] {
                    continue;
                }
                let start = self.pixels.len();
                let (mut x0, mut y0, mut x1, mut y1) = (x as u32, y as u32, x as u32, y as u32);
                self.visited[row + x] = true;
                self.stack.push((x as u32, y as u32));
                while let Some((px, py)) = self.stack.pop() {
                    self.pixels.push((px, py));
                    x0 = x0.min(px);
                    x1 = x1.max(px);
                    y0 = y0.min(py);
                    y1 = y1.max(py);
                    let (px, py) = (px as i64, py as i64);
                    for dy in -1i64..=1 {
                        for dx in -1i64..=1 {
                            let (nx, ny) = (px + dx, py + dy);
                            if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                                continue;
                            }
                            let i = ny as usize * w + nx as usize;
                            if !self.visited[i] && mask.data[i] & !WEAK == c {
                                self.visited[i] = true;
                                self.stack.push((nx as u32, ny as u32));
                            }
                        }
                    }
                }
                let area = (self.pixels.len() - start) as u32;
                let bh = y1 - y0 + 1;
                if bh > max_h && bh <= max_h * 3 {
                    // Overlapping numbers often touch through a few weak or
                    // diagonal pixels. Re-split the blob on strong pixels
                    // with 4-connectivity and keep the pieces that fit.
                    self.blob.clear();
                    self.blob.extend_from_slice(&self.pixels[start..]);
                    self.pixels.truncate(start);
                    self.split_blob(mask, c, min_area, max_h);
                    continue;
                }
                if area < min_area || bh > max_h {
                    self.pixels.truncate(start);
                    continue;
                }
                self.comps.push(Component {
                    class: c,
                    x0,
                    y0,
                    x1,
                    y1,
                    area,
                    px_start: start,
                    px_end: self.pixels.len(),
                });
            }
        }
    }

    fn split_blob(&mut self, mask: &Mask, c: u8, min_area: u32, max_h: u32) {
        let w = mask.w;
        if self.stamp.len() != mask.data.len() {
            self.stamp = vec![0; mask.data.len()];
            self.stamp_id = 0;
        }
        self.stamp_id = self.stamp_id.wrapping_add(2);
        if self.stamp_id < 2 {
            self.stamp.iter_mut().for_each(|v| *v = 0);
            self.stamp_id = 2;
        }
        let member = self.stamp_id; // strong pixel of this blob, unvisited
        let done = self.stamp_id + 1;
        for &(x, y) in &self.blob {
            let i = y as usize * w + x as usize;
            if mask.data[i] == c {
                self.stamp[i] = member;
            }
        }
        for bi in 0..self.blob.len() {
            let (sx, sy) = self.blob[bi];
            let si = sy as usize * w + sx as usize;
            if self.stamp[si] != member {
                continue;
            }
            let start = self.pixels.len();
            let (mut x0, mut y0, mut x1, mut y1) = (sx, sy, sx, sy);
            self.stamp[si] = done;
            self.stack.push((sx, sy));
            while let Some((px, py)) = self.stack.pop() {
                self.pixels.push((px, py));
                x0 = x0.min(px);
                x1 = x1.max(px);
                y0 = y0.min(py);
                y1 = y1.max(py);
                let n = [
                    (px.wrapping_sub(1), py),
                    (px + 1, py),
                    (px, py.wrapping_sub(1)),
                    (px, py + 1),
                ];
                for (nx, ny) in n {
                    if nx as usize >= w || ny as usize >= mask.h {
                        continue;
                    }
                    let i = ny as usize * w + nx as usize;
                    if self.stamp[i] == member {
                        self.stamp[i] = done;
                        self.stack.push((nx, ny));
                    }
                }
            }
            let area = (self.pixels.len() - start) as u32;
            if area < min_area || (y1 - y0 + 1) > max_h {
                self.pixels.truncate(start);
                continue;
            }
            self.comps.push(Component {
                class: c,
                x0,
                y0,
                x1,
                y1,
                area,
                px_start: start,
                px_end: self.pixels.len(),
            });
        }
    }

    /// Split components that are two glyphs stacked on top of each other
    /// (overlapping damage numbers that touch). A component is split when it
    /// is 1.5 to 2.4 times as tall as a nearby glyph and its top or bottom
    /// lines up with that glyph's line. Each half keeps its largest piece.
    pub fn split_stacked(&mut self, min_h: f32) {
        let n = self.comps.len();
        let mut remove = Vec::new();
        for ci in 0..n {
            let c = self.comps[ci].clone();
            let ch = c.h() as f32;
            if ch < min_h * 1.5 {
                continue;
            }
            let (mut top, mut bot) = (None::<u32>, None::<u32>);
            for (j, o) in self.comps[..n].iter().enumerate() {
                let oh = o.h() as f32;
                if j == ci || oh < min_h || ch < oh * 1.5 || ch > oh * 2.4 {
                    continue;
                }
                let dx = if o.x1 < c.x0 {
                    c.x0 - o.x1
                } else {
                    o.x0.saturating_sub(c.x1)
                };
                if dx as f32 > oh * 1.5 {
                    continue;
                }
                let tol = (oh * 0.2) as i64;
                if (o.y0 as i64 - c.y0 as i64).abs() <= tol {
                    top = Some(top.map_or(o.h(), |t: u32| t.max(o.h())));
                }
                if (o.y1 as i64 - c.y1 as i64).abs() <= tol {
                    bot = Some(bot.map_or(o.h(), |b: u32| b.max(o.h())));
                }
            }
            let (ht, hb) = match (top, bot) {
                (Some(t), Some(b)) => (t, b),
                (Some(t), None) => (t, t),
                (None, Some(b)) => (b, b),
                _ => continue,
            };
            let pix: Vec<(u32, u32)> = self.pixels[c.px_start..c.px_end].to_vec();
            let t_end = c.y0 + ht.min(c.h()) - 1; // last row of the upper glyph
            let b_start = c.y1 + 1 - hb.min(c.h()); // first row of the lower glyph
            // Column extent of each glyph from rows that only it occupies.
            let span = |sel: &dyn Fn(u32) -> bool| {
                let (mut a, mut b) = (u32::MAX, 0u32);
                for &(x, y) in &pix {
                    if sel(y) {
                        a = a.min(x);
                        b = b.max(x);
                    }
                }
                (a, b)
            };
            let (ta, tb) = span(&|y| y < b_start);
            let (ba, bb) = span(&|y| y > t_end);
            let (tc, bc) = ((ta + tb) as f32 * 0.5, (ba + bb) as f32 * 0.5);
            let mut upper = Vec::new();
            let mut lower = Vec::new();
            for &(x, y) in &pix {
                if y < b_start {
                    upper.push((x, y));
                } else if y > t_end {
                    lower.push((x, y));
                } else {
                    // Shared rows: give the pixel to the glyph whose columns hold it.
                    let in_t = x >= ta && x <= tb;
                    let in_b = x >= ba && x <= bb;
                    let to_upper = match (in_t, in_b) {
                        (true, false) => true,
                        (false, true) => false,
                        _ => (x as f32 - tc).abs() <= (x as f32 - bc).abs(),
                    };
                    if to_upper {
                        upper.push((x, y));
                    } else {
                        lower.push((x, y));
                    }
                }
            }
            let mut made = 0;
            for (part, wy0, wy1) in [(upper, c.y0, t_end), (lower, b_start, c.y1)] {
                if let Some(nc) = self.largest_piece(&part, &c, wy0, wy1)
                    && nc.h() as f32 >= min_h
                {
                    self.comps.push(nc);
                    made += 1;
                }
            }
            if made > 0 {
                remove.push(ci);
            }
        }
        for ci in remove.into_iter().rev() {
            self.comps.swap_remove(ci);
        }
    }

    fn largest_piece(
        &mut self,
        pix: &[(u32, u32)],
        c: &Component,
        wy0: u32,
        wy1: u32,
    ) -> Option<Component> {
        let w = c.w() as usize;
        let h = (wy1 - wy0 + 1) as usize;
        let mut grid = vec![0u8; w * h]; // 1 = pixel, 2 = visited
        for &(x, y) in pix {
            if y >= wy0 && y <= wy1 {
                grid[(y - wy0) as usize * w + (x - c.x0) as usize] = 1;
            }
        }
        let mut best: Vec<(u32, u32)> = Vec::new();
        let mut cur = Vec::new();
        let mut stack = Vec::new();
        for i in 0..grid.len() {
            if grid[i] != 1 {
                continue;
            }
            cur.clear();
            grid[i] = 2;
            stack.push(i);
            while let Some(k) = stack.pop() {
                let (kx, ky) = (k % w, k / w);
                cur.push((c.x0 + kx as u32, wy0 + ky as u32));
                for dy in -1i64..=1 {
                    for dx in -1i64..=1 {
                        let (nx, ny) = (kx as i64 + dx, ky as i64 + dy);
                        if nx < 0 || ny < 0 || nx >= w as i64 || ny >= h as i64 {
                            continue;
                        }
                        let j = ny as usize * w + nx as usize;
                        if grid[j] == 1 {
                            grid[j] = 2;
                            stack.push(j);
                        }
                    }
                }
            }
            if cur.len() > best.len() {
                std::mem::swap(&mut best, &mut cur);
            }
        }
        if best.is_empty() {
            return None;
        }
        let start = self.pixels.len();
        let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
        for &(x, y) in &best {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x);
            y1 = y1.max(y);
        }
        self.pixels.extend_from_slice(&best);
        Some(Component {
            class: c.class,
            x0,
            y0,
            x1,
            y1,
            area: best.len() as u32,
            px_start: start,
            px_end: self.pixels.len(),
        })
    }
}
