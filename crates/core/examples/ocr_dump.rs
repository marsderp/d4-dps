//! Print every number the OCR reads in one screenshot (no tracking).
//! Usage: ocr_dump <templates dir> <image> [white]
use d4dps_core::OwnedFrame;
use d4dps_core::config::Config;
use d4dps_core::pipeline::Pipeline;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let mut cfg = Config::default();
    cfg.templates_dir = Some(a[1].clone());
    if a.get(3).is_some_and(|x| x == "white") {
        for c in cfg.colors.iter_mut() {
            c.count = true;
        }
    }
    if a.iter().any(|x| x == "plain") {
        cfg.require_suffix = false;
    }
    if a.iter().any(|x| x == "loose") {
        cfg.max_glyph_dist = 10.0;
    }
    let mut p = Pipeline::from_config(cfg).unwrap();
    let f = OwnedFrame::from_rgba_image(&image::open(&a[2]).unwrap().to_rgba8(), 0.0);
    p.process(&f.view());
    for d in &p.detections {
        println!(
            "{:>14} value={} class={} at ({:.0},{:.0})-({:.0},{:.0}) score={:.2}",
            d.text, d.value, d.class, d.x0, d.y0, d.x1, d.y1, d.score
        );
    }
}
