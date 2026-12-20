use d4dps_core::synth::{Scene, draw_text};
use d4dps_core::{Config, OwnedFrame, Pipeline};

fn single(text: &str, h: usize, rgb: [u8; 3]) -> Vec<String> {
    let mut f = OwnedFrame::new(1920, 1080, 0.0);
    for px in f.data.as_chunks_mut::<4>().0 {
        px[0] = 30;
        px[1] = 28;
        px[2] = 25;
    }
    draw_text(&mut f, text, 900, 400, h, rgb, 1.0);
    let mut p = Pipeline::from_config(Config::default()).unwrap();
    p.process(&f.view());
    p.detections.iter().map(|d| d.text.clone()).collect()
}

#[test]
fn reads_single_numbers() {
    for (t, h) in [
        ("1.2M", 26),
        ("12.3B", 34),
        ("7.9Q", 26),
        ("999T", 14),
        ("4.5K", 40),
    ] {
        assert_eq!(
            single(t, h, [193, 176, 101]),
            vec![t.to_string()],
            "normal {t} h={h}"
        );
        assert_eq!(
            single(t, h, [255, 190, 60]),
            vec![t.to_string()],
            "crit {t} h={h}"
        );
    }
}

#[test]
fn sparse_fight_counts_every_hit() {
    let mut s = Scene::new(1920, 1080, 60.0, 3);
    s.hit_interval_ms = 700.0;
    s.hit_jitter_ms = 50.0;
    let mut p = Pipeline::from_config(Config::default()).unwrap();
    let mut last = 0.0;
    for _ in 0..900 {
        let f = s.next_frame();
        p.process(&f.view());
        last = f.t_ms;
    }
    let r = p.report(last);
    assert_eq!(r.fight_hits, s.truth_hits, "hits");
    assert_eq!(r.fight_total, s.truth_total, "total");
}
