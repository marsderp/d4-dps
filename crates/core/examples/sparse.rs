use d4dps_core::synth::Scene;
use d4dps_core::{Config, Pipeline};
fn main() {
    let mut s = Scene::new(1920, 1080, 60.0, 3);
    s.hit_interval_ms = 700.0;
    s.hit_jitter_ms = 50.0;
    let mut p = Pipeline::from_config(Config::default()).unwrap();
    for _ in 0..900 {
        let f = s.next_frame();
        p.process(&f.view());
        for e in &p.events {
            println!("{:.0} {} {} corr={}", e.t_ms, e.text, e.delta, e.correction);
        }
        if f.t_ms > 4000.0 && f.t_ms < 5000.0 {
            for d in &p.detections {
                print!(
                    "[{:.0} {} {:.0},{:.0} h{:.0}] ",
                    f.t_ms,
                    d.text,
                    d.cx(),
                    d.cy(),
                    d.h()
                );
            }
        }
    }
    println!("\n{:?}", s.truth_log);
}
