//! Print the activity marker found in each image of a folder (e.g. 1 fps
//! frames of a recorded run), to see where the tracker drops out.
//! Usage: scan_markers <markers dir> <frames dir>
use d4dps_core::activity::ActivityDetector;
use d4dps_core::frame::OwnedFrame;
use std::path::Path;

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let det = ActivityDetector::load_dir(Path::new(&a[1])).unwrap();
    let mut files: Vec<_> = std::fs::read_dir(&a[2])
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    files.sort();
    for p in files {
        let f = OwnedFrame::from_rgba_image(&image::open(&p).unwrap().to_rgba8(), 0.0);
        let v = f.view();
        let m = det.detect(&v);
        let c = det.run_ended(&v);
        println!(
            "{} {:?} cleared={}",
            p.file_name().unwrap().to_string_lossy(),
            m.map(|(n, s)| format!("{n} {s:.2}")),
            c
        );
    }
}
