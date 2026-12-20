//! "Save hit snapshots" (a debug setting): for every frame that adds hits,
//! write what the meter saw, so a wrong read can be traced to the pixels
//! that caused it.
//!
//! Per frame with new hits, in `dir`:
//! - `<n>_hit<k>.png`: the number's box with a margin, at full resolution;
//! - `<n>_frame.png`: the whole frame at half size (for context: town,
//!   menus, gold labels);
//! - one line in `hits.jsonl` with the text, value, color class, box and
//!   file names.

use crate::frame::OwnedFrame;
use crate::ocr::Detection;
use crate::tracker::DamageEvent;
use anyhow::Result;
use serde::Serialize;
use std::io::Write;
use std::path::Path;

#[derive(Serialize)]
struct HitLine<'a> {
    n: u64,
    wall_ms: i64,
    t_ms: f64,
    text: &'a str,
    delta: String,
    class: u8,
    /// Box in frame pixels, when the detection was found.
    bbox: Option<[f32; 4]>,
    crop: Option<String>,
    frame: String,
    width: u32,
    height: u32,
}

/// Write the snapshot of frame number `n`. Only events that add damage are
/// written (corrections are not hits).
pub fn write(
    dir: &Path,
    n: u64,
    wall_ms: i64,
    frame: &OwnedFrame,
    detections: &[Detection],
    events: &[DamageEvent],
) -> Result<()> {
    let hits: Vec<&DamageEvent> = events.iter().filter(|e| !e.correction).collect();
    if hits.is_empty() {
        return Ok(());
    }
    std::fs::create_dir_all(dir)?;
    let img = frame.to_rgba_image();
    let frame_name = format!("{n:06}_frame.png");
    let half = image::imageops::resize(
        &img,
        (frame.width / 2).max(1),
        (frame.height / 2).max(1),
        image::imageops::FilterType::Triangle,
    );
    half.save(dir.join(&frame_name))?;
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(dir.join("hits.jsonl"))?;
    let mut used = vec![false; detections.len()];
    for (k, e) in hits.iter().enumerate() {
        // The detection that produced this hit: same text, first unused.
        let det = detections
            .iter()
            .enumerate()
            .find(|(i, d)| !used[*i] && d.text == e.text);
        let (bbox, crop) = match det {
            Some((i, d)) => {
                used[i] = true;
                let name = format!("{n:06}_hit{k}.png");
                let (x, y, w, h) = crop_rect(d, frame.width, frame.height);
                image::imageops::crop_imm(&img, x, y, w, h)
                    .to_image()
                    .save(dir.join(&name))?;
                (Some([d.x0, d.y0, d.x1, d.y1]), Some(name))
            }
            None => (None, None),
        };
        let line = HitLine {
            n,
            wall_ms,
            t_ms: e.t_ms,
            text: &e.text,
            delta: e.delta.to_string(),
            class: e.class,
            bbox,
            crop,
            frame: frame_name.clone(),
            width: frame.width,
            height: frame.height,
        };
        writeln!(log, "{}", serde_json::to_string(&line)?)?;
    }
    Ok(())
}

/// The detection's box plus a margin of one text height on every side,
/// clamped to the frame.
fn crop_rect(d: &Detection, fw: u32, fh: u32) -> (u32, u32, u32, u32) {
    let m = (d.y1 - d.y0).max(4.0);
    let x0 = (d.x0 - m).max(0.0) as u32;
    let y0 = (d.y0 - m).max(0.0) as u32;
    let x1 = ((d.x1 + m) as u32).min(fw);
    let y1 = ((d.y1 + m) as u32).min(fh);
    (
        x0,
        y0,
        x1.saturating_sub(x0).max(1),
        y1.saturating_sub(y0).max(1),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn det(text: &str, x0: f32) -> Detection {
        Detection {
            text: text.into(),
            value: 1,
            class: 0,
            x0,
            y0: 10.0,
            x1: x0 + 30.0,
            y1: 30.0,
            score: 0.0,
        }
    }

    #[test]
    fn writes_crops_and_log() {
        let dir = std::env::temp_dir().join(format!("d4dps-snap-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let frame = OwnedFrame::new(200, 100, 0.0);
        let events = vec![
            DamageEvent {
                t_ms: 1.0,
                delta: 5,
                class: 0,
                text: "5M".into(),
                correction: false,
            },
            DamageEvent {
                t_ms: 1.0,
                delta: -1,
                class: 0,
                text: "4M".into(),
                correction: true,
            },
        ];
        write(&dir, 3, 0, &frame, &[det("5M", 190.0)], &events).unwrap();
        assert!(dir.join("000003_frame.png").exists());
        assert!(dir.join("000003_hit0.png").exists());
        let log = std::fs::read_to_string(dir.join("hits.jsonl")).unwrap();
        assert_eq!(log.lines().count(), 1);
        assert!(log.contains("\"text\":\"5M\""));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
