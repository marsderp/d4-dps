//! Build the default activity markers from reference screenshots.
//! Usage: make_markers <shots_dir> <out_dir> [readouts]
//! With `readouts`, only the readout markers are made (the others are kept).
use d4dps_core::OwnedFrame;
use d4dps_core::activity::{
    ActivityDetector, Anchor, MarkerSpec, Readout, roi_from_px, teach_with,
};
use std::path::Path;

fn load(p: &Path) -> OwnedFrame {
    OwnedFrame::from_rgba_image(&image::open(p).unwrap().to_rgba8(), 0.0)
}

fn main() {
    let a: Vec<String> = std::env::args().collect();
    let (shots, out) = (Path::new(&a[1]), Path::new(&a[2]));
    readouts(shots, out);
    if a.get(3).is_some_and(|x| x == "readouts") {
        return;
    }
    // (name, screenshot, roi, search, whole_run): screen heights from the right edge.
    #[allow(clippy::type_complexity)]
    let specs: &[(&str, &str, [f32; 4], [f32; 2], bool)] = &[
        // Tracker line under the run's title once the boss is down
        // ("Dungeon cleared" plus the green tick). Ends the run's session.
        (
            "Dungeon cleared",
            "pit_cleared.png",
            [0.0174, 0.339, 0.156, 0.022],
            [0.029, 0.09],
            false,
        ),
        // Tracker title with its icon; the block moves down when a difficulty line shows.
        (
            "Pit",
            "pit.png",
            [0.0119, 0.253, 0.1027, 0.030],
            [0.029, 0.09],
            true,
        ),
        (
            "Tower",
            "tower.png",
            [0.0119, 0.253, 0.1314, 0.030],
            [0.029, 0.09],
            true,
        ),
        (
            "Echoing Hatred",
            "eh.png",
            [0.0096, 0.308, 0.1768, 0.030],
            [0.029, 0.09],
            true,
        ),
        // "Nightmare Dungeon" line with its icon under the dungeon's name
        // (the name changes per dungeon, this line does not).
        (
            "Nightmare Dungeon",
            "nmd2.png",
            [0.0139, 0.3715, 0.1875, 0.0195],
            [0.029, 0.09],
            true,
        ),
        // "Helltide:" and the hourglass left of the minimap (the timer after
        // it changes, so it is left out). No end marker: the session ends
        // when this is gone.
        (
            "Helltide",
            "helltide.png",
            [0.3681, 0.04375, 0.075, 0.0167],
            [0.029, 0.09],
            true,
        ),
        // Zone name, top right (fixed text, fixed spot).
        (
            "Training Grounds",
            "dummy.png",
            [0.1027, 0.006, 0.1696, 0.026],
            [0.014, 0.004],
            false,
        ),
    ];
    for (name, shot, roi, _search, whole_run) in specs {
        let f = load(&shots.join(shot));
        teach_with(
            &f.view(),
            MarkerSpec {
                name: name.to_string(),
                roi: *roi,
                anchor: Anchor::Right,
                // Midway between the lowest true and highest false score
                // seen on the reference shots and their variants.
                threshold: match *name {
                    "Pit" => 0.66,
                    "Tower" => 0.66,
                    "Echoing Hatred" => 0.58,
                    "Nightmare Dungeon" => 0.6,
                    "Helltide" => 0.66,
                    "Dungeon cleared" => 0.66,
                    _ => 0.68,
                },
                region: [0.5, 0.0, 0.5, 0.6],
                scales: [0.6, 1.6],
                whole_run: *whole_run,
                ends_run: *name == "Dungeon cleared",
                hud: false,
                panel: false,
                readout: None,
            },
            out,
        )
        .unwrap();
    }
    // The hooded statue right of the skill bar: shows whenever the game HUD
    // does (towns and runs alike), gone on loading screens and fades.
    let f = load(&shots.join("hud.png"));
    teach_with(
        &f.view(),
        MarkerSpec {
            name: "HUD".into(),
            roi: [0.1771, 0.8819, 0.0729, 0.0660],
            anchor: Anchor::Center,
            threshold: 0.6,
            region: [0.25, 0.65, 0.5, 0.35],
            scales: [0.6, 1.6],
            whole_run: false,
            ends_run: false,
            hud: true,
            panel: false,
            readout: None,
        },
        out,
    )
    .unwrap();
    // The inventory's "Stats & Materials" button: shows with the inventory,
    // and so with the blacksmith, vendors and stash, whose gold total reads
    // like a damage number.
    let f = load(&shots.join("blacksmith.png"));
    teach_with(
        &f.view(),
        MarkerSpec {
            name: "Inventory".into(),
            roi: [0.4590, 0.2243, 0.1556, 0.0431],
            anchor: Anchor::Right,
            threshold: 0.6,
            region: [0.5, 0.05, 0.5, 0.4],
            scales: [0.6, 1.6],
            whole_run: false,
            ends_run: false,
            hud: false,
            panel: true,
            readout: None,
        },
        out,
    )
    .unwrap();
    let det = ActivityDetector::load_dir(out).unwrap();
    for shot in [
        "pit.png",
        "tower.png",
        "tower_start.png",
        "eh.png",
        "dummy.png",
        "boss.png",
        "multi.png",
        "elite.png",
        "nmd.png",
        "pit_cleared.png",
        "pit_cleared2.png",
        "pit_run150.png",
        "hud.png",
        "nohud_fade.png",
        "nohud_black.png",
        "nohud_loading.png",
        "nmd2.png",
        "nmd2_cleared.png",
        "helltide.png",
        "blacksmith.png",
    ] {
        let full = load(&shots.join(shot));
        for (tag, f) in variants(&full) {
            let t0 = std::time::Instant::now();
            let found = det.detect_full(&f.view()).map(|x| x.0.to_string());
            let ms = t0.elapsed().as_secs_f32() * 1000.0;
            let scores: Vec<String> = det
                .markers
                .iter()
                .map(|m| format!("{}={:.2}", m.spec.name, m.score(&f.view())))
                .collect();
            let cleared = det.run_ended(&f.view());
            let hud = det.hud_visible(&f.view());
            let panel = det.panel_open(&f.view());
            println!(
                "{shot:16} {tag:10} -> {:?} cleared={cleared} hud={hud:?} panel={panel} {ms:.0}ms  [{}]",
                found,
                scores.join(" ")
            );
        }
    }
}

/// The shot as taken, scaled to 2560x1080 (same 21:9), and its right part
/// cropped to 16:9 then scaled to 1920x1080 (a 16:9 screen with the same
/// right-anchored HUD).
fn variants(f: &OwnedFrame) -> Vec<(&'static str, OwnedFrame)> {
    let img = f.to_rgba_image();
    let (w, h) = (img.width(), img.height());
    let s21 = image::imageops::resize(&img, 2560, 1080, image::imageops::FilterType::Triangle);
    let w169 = h * 16 / 9;
    let crop = image::imageops::crop_imm(&img, w - w169, 0, w169, h).to_image();
    let s169 = image::imageops::resize(&crop, 1920, 1080, image::imageops::FilterType::Triangle);
    let mut pillar = image::RgbaImage::from_pixel(w, h, image::Rgba([0, 0, 0, 255]));
    image::imageops::overlay(&mut pillar, &crop, ((w - w169) / 2) as i64, 0);
    // HUD drawn 20% smaller and shifted left and down on the same screen.
    let small = image::imageops::resize(
        &img,
        w * 8 / 10,
        h * 8 / 10,
        image::imageops::FilterType::Triangle,
    );
    let mut shifted = image::RgbaImage::from_pixel(w, h, image::Rgba([0, 0, 0, 255]));
    image::imageops::overlay(&mut shifted, &small, (w / 10) as i64, (h / 12) as i64);
    vec![
        ("3440x1440", f.clone()),
        ("shift-0.8x", OwnedFrame::from_rgba_image(&shifted, 0.0)),
        ("hud-16:9", OwnedFrame::from_rgba_image(&pillar, 0.0)),
        ("2560x1080", OwnedFrame::from_rgba_image(&s21, 0.0)),
        ("1920x1080", OwnedFrame::from_rgba_image(&s169, 0.0)),
    ]
}

/// Markers for things to read or time: the life globe, and the floor, tier
/// and boss lines of a Pit or Tower run. Boxes are pixels in the 3440x1440 shot.
fn readouts(shots: &Path, out: &Path) {
    let top_right = [0.5, 0.0, 0.5, 0.08];
    let tracker = [0.6, 0.15, 0.4, 0.65];
    #[allow(clippy::type_complexity)]
    let specs: &[(
        &str,
        &str,
        (f32, f32, f32, f32),
        Anchor,
        Readout,
        [f32; 4],
        f32,
    )] = &[
        // Gargoyle between the life globe and the skill bar.
        (
            "Life globe",
            "hud.png",
            (1376.0, 1275.0, 86.0, 93.0),
            Anchor::Center,
            Readout::LifeGlobe,
            [0.05, 0.65, 0.5, 0.35],
            0.55,
        ),
        // Text left of the floor number.
        (
            "Pit Depth",
            "pit.png",
            (3167.0, 15.0, 108.0, 27.0),
            Anchor::Right,
            Readout::Floor,
            top_right,
            0.7,
        ),
        (
            "Tower Floor",
            "tower.png",
            (3143.0, 15.0, 133.0, 23.0),
            Anchor::Right,
            Readout::Floor,
            top_right,
            0.7,
        ),
        // "(Tier" of "Artificer's Pit (Tier 100)" and "Artificer's Tower (Tier 100)".
        (
            "Tier",
            "tower.png",
            (3268.0, 517.0, 55.0, 27.0),
            Anchor::Right,
            Readout::Tier,
            tracker,
            0.75,
        ),
        // Start of "Slay the Boss" (Pit) and "Slay the Echo of Mephisto":
        // the name after it changes, and moves it, as the line is right
        // aligned.
        (
            "Slay the",
            "pit_boss.png",
            (3229.0, 551.0, 92.0, 27.0),
            Anchor::Right,
            Readout::Boss,
            tracker,
            0.7,
        ),
        // The skull over "YOU HAVE DIED".
        (
            "You have died",
            "death.png",
            (1632.0, 58.0, 176.0, 152.0),
            Anchor::Center,
            Readout::Death,
            [0.3, 0.0, 0.4, 0.35],
            0.6,
        ),
    ];
    for (name, shot, px, anchor, readout, region, threshold) in specs {
        let f = load(&shots.join(shot));
        teach_with(
            &f.view(),
            MarkerSpec {
                name: name.to_string(),
                roi: roi_from_px(*px, *anchor, f.width as f32, f.height as f32),
                anchor: *anchor,
                threshold: *threshold,
                region: *region,
                scales: [0.6, 1.6],
                whole_run: false,
                ends_run: false,
                hud: false,
                panel: false,
                readout: Some(*readout),
            },
            out,
        )
        .unwrap();
    }
}
