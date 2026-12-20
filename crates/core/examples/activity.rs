//! Print the detected activity for each image: activity <markers_dir> <images...>
use d4dps_core::OwnedFrame;
use d4dps_core::activity::ActivityDetector;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let det = ActivityDetector::load_dir(std::path::Path::new(&a[1])).unwrap();
    for p in &a[2..] {
        let f = OwnedFrame::from_rgba_image(&image::open(p).unwrap().to_rgba8(), 0.0);
        let r = det.detect_full(&f.view());
        let all: Vec<String> = det
            .markers
            .iter()
            .map(|m| format!("{}={:.2}", m.spec.name, m.score(&f.view())))
            .collect();
        println!(
            "{p} {:?}  [{}]",
            r.map(|(n, s)| format!("{n} {s:.2}")),
            all.join(" ")
        );
    }
}
