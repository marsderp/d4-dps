use d4dps_core::synth::Scene;
use d4dps_core::{Config, Pipeline};
fn main() {
    let seed: u64 = std::env::args()
        .nth(1)
        .map(|s| s.parse().unwrap())
        .unwrap_or(5);
    let mut s = Scene::new(2560, 1440, 60.0, seed);
    s.hit_interval_ms = 250.0;
    s.hit_jitter_ms = 80.0;
    s.value_range = (2e11, 2e13);
    let mut p = Pipeline::from_config(Config::default()).unwrap();
    let mut ev = vec![];
    for _ in 0..1800 {
        let f = s.next_frame();
        p.process(&f.view());
        for e in &p.events {
            ev.push((e.t_ms, e.text.clone(), e.correction));
        }
    }
    // match each seen to nearest truth with same text within 300ms
    let mut used = vec![false; s.truth_log.len()];
    for (t, txt, c) in &ev {
        let m = s
            .truth_log
            .iter()
            .enumerate()
            .position(|(i, (tt, tx))| !used[i] && tx == txt && (tt - t).abs() < 400.0);
        match m {
            Some(i) => used[i] = true,
            None => println!("EXTRA {:.0} {} corr={}", t, txt, c),
        }
    }
    for (i, (t, tx)) in s.truth_log.iter().enumerate() {
        if !used[i] {
            println!("MISSED {:.0} {}", t, tx);
        }
    }
}
