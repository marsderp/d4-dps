use d4dps_core::glyph::normalize;
use d4dps_core::synth::draw_text;
use d4dps_core::{Config, OwnedFrame, Pipeline};
fn main() {
    let text = std::env::args().nth(1).unwrap_or("1.2M".into());
    let h: usize = std::env::args()
        .nth(2)
        .map(|s| s.parse().unwrap())
        .unwrap_or(26);
    let mut f = OwnedFrame::new(1920, 1080, 0.0);
    for px in f.data.as_chunks_mut::<4>().0 {
        px[0] = 30;
        px[1] = 28;
        px[2] = 25;
    }
    draw_text(&mut f, &text, 900, 400, h, [193, 176, 101], 1.0);
    let mut p = Pipeline::from_config(Config::default()).unwrap();
    p.process(&f.view());
    let g = d4dps_core::synth::builtin_glyphs();
    let cs = p.components();
    for c in &cs.comps {
        let mut bits = vec![false; (c.w() * c.h()) as usize];
        for &(x, y) in &cs.pixels[c.px_start..c.px_end] {
            bits[((y - c.y0) * c.w() + (x - c.x0)) as usize] = true;
        }
        let grid = normalize(&bits, c.w() as usize, c.h() as usize);
        println!(
            "comp x{}..{} y{}..{} cls{} area{} -> {:?}",
            c.x0,
            c.x1,
            c.y0,
            c.y1,
            c.class,
            c.area,
            g.classify(&grid, c.w() as f32 / c.h() as f32)
        );
    }
    println!(
        "{:?}",
        p.detections.iter().map(|d| &d.text).collect::<Vec<_>>()
    );
}
