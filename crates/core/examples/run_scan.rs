//! Print damage taken, deaths, floor, tier and boss fight for a video, or the
//! readings for screenshots: run_scan <markers_dir> <templates_dir> <video|images...>
use d4dps_core::OwnedFrame;
use d4dps_core::activity::{ActivityDetector, BossWatch, RunInfo};
use d4dps_core::glyph::GlyphSet;
use d4dps_core::source::open_path;
use d4dps_core::vitals::{Vitals, brightness};
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let digits = GlyphSet::load_dir(Path::new(&a[2])).unwrap();
    let load = || ActivityDetector::load_dir(Path::new(&a[1])).unwrap();
    let watch = || {
        BossWatch::load_dir(Path::new(&a[1]))
            .unwrap()
            .expect("boss marker")
    };
    if a[3..].iter().all(|p| p.ends_with(".png")) {
        for p in &a[3..] {
            let f = OwnedFrame::from_rgba_image(&image::open(p).unwrap().to_rgba8(), 0.0);
            let det = load();
            let info = det.run_info(&f.view(), &digits);
            let boss = watch().check(&f.view());
            let globe = det.life_globe(&f.view());
            let read = globe.and_then(|r| d4dps_core::vitals::read_at(&f.view(), r));
            let scores: Vec<String> = det
                .markers
                .iter()
                .filter(|m| m.spec.readout.is_some())
                .map(|m| {
                    let v = f.view();
                    let s = m.score(&v);
                    match m.locate(&v) {
                        Some(r) => format!("{}={s:.2}/{:.2}", m.spec.name, m.weaker_half(&v, r)),
                        None => format!("{}={s:.2}", m.spec.name),
                    }
                })
                .collect();
            println!(
                "{p}: {info:?} boss: {boss:?} {read:?} [{}]",
                scores.join(" ")
            );
        }
        return;
    }
    let det = load();
    let mut watch = watch();
    let (mut next_look, mut boss) = (0.0, None);
    let mut vitals = Vitals::new(load().take_life_globe().expect("life globe marker"));
    let mut src = open_path(Path::new(&a[3]), None).unwrap();
    let (mut events, mut last, mut next, mut seen) = (Vec::new(), RunInfo::default(), 0.0, false);
    while let Some(f) = src.next_frame().unwrap() {
        let v = f.view();
        if f.t_ms >= next {
            next += 1000.0;
            if let Some(r) = det.life_globe(&v) {
                vitals.found(r, brightness(&v, r));
            } else if det.dead(&v) {
                vitals.died(f.t_ms, &mut events);
            }
            let info = det.run_info(&v, &digits);
            if info != last {
                println!("{:7.2}s {info:?}", f.t_ms / 1000.0);
                last = info;
            }
        }
        if f.t_ms >= next_look {
            next_look += 200.0;
            let b = watch.check(&v);
            if b != boss {
                println!("{:7.2}s boss line {b:?}", f.t_ms / 1000.0);
                boss = b;
            }
        }
        vitals.update(&v, &mut events);
        if vitals.visible() != seen {
            seen = vitals.visible();
            println!(
                "{:7.2}s globe {}",
                f.t_ms / 1000.0,
                if seen { "shown" } else { "hidden" }
            );
        }
        for e in events.drain(..) {
            println!("{:7.2}s {e:?}", f.t_ms / 1000.0);
        }
    }
}
