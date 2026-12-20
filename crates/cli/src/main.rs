//! Command-line front end: replay, synthetic benchmark, calibration and
//! (on Windows) live capture with a console readout.

use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use d4dps_core::source::{FrameSource, Synthetic, open_path};
use d4dps_core::synth::Scene;
use d4dps_core::{Config, Pipeline, format_short};
use std::io::Write;
use std::path::PathBuf;
use std::time::Instant;

#[derive(Parser)]
#[command(name = "d4dps", about = "Screen-only Diablo IV DPS meter")]
struct Cli {
    /// Calibration file (JSON). Defaults are used if missing.
    #[arg(long, global = true, default_value = "d4dps.json")]
    config: PathBuf,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Run the pipeline on a video file or a folder of frames.
    Replay {
        path: PathBuf,
        /// Frame rate for timestamps (folders default to 60; videos use their own).
        #[arg(long)]
        fps: Option<f64>,
        /// Write every damage event as JSON lines.
        #[arg(long)]
        events: Option<PathBuf>,
    },
    /// Generate a synthetic fight and check accuracy and per-frame time.
    Bench {
        #[arg(long, default_value_t = 2560)]
        width: u32,
        #[arg(long, default_value_t = 1440)]
        height: u32,
        #[arg(long, default_value_t = 1200)]
        frames: u64,
        #[arg(long, default_value_t = 1)]
        seed: u64,
        /// Stress test: a hit every 140 ms with values from 500K to 5Q (heavy overlap).
        #[arg(long)]
        stress: bool,
    },
    /// Write a synthetic fight as PNG frames (for testing replay).
    Synth {
        out: PathBuf,
        #[arg(long, default_value_t = 1920)]
        width: u32,
        #[arg(long, default_value_t = 1080)]
        height: u32,
        #[arg(long, default_value_t = 180)]
        frames: u64,
    },
    /// Estimate glyph size from a screenshot and save the color mask for checking.
    Calibrate {
        screenshot: PathBuf,
        /// Game UI scale setting, e.g. 1.0 or 1.25.
        #[arg(long)]
        ui_scale: Option<f32>,
        /// Save the suggested values into the config file.
        #[arg(long)]
        write: bool,
    },
    /// Crop digit-like glyphs from screenshots so you can label them as templates.
    ExtractGlyphs {
        #[arg(required = true)]
        screenshots: Vec<PathBuf>,
        #[arg(long, default_value = "glyphs")]
        out: PathBuf,
    },
    /// Save templates from one labeled number in a screenshot.
    LabelGlyphs {
        screenshot: PathBuf,
        /// Box around the number: x,y,w,h in pixels.
        #[arg(long)]
        r#box: String,
        /// The number as shown, e.g. 2,556k
        #[arg(long)]
        text: String,
        #[arg(long, default_value = "templates")]
        out: PathBuf,
        #[arg(long)]
        overwrite: bool,
        /// Keep existing templates and add these as extra variants (`8@1.png`).
        #[arg(long)]
        variant: bool,
    },
    /// Write the default config (and the synthetic font as template examples).
    InitConfig,
    /// Live capture of the primary monitor (Windows only).
    Live {
        /// Monitor index (0 = primary).
        #[arg(long, default_value_t = 0)]
        monitor: u32,
    },
}

fn run_source(
    mut pipe: Pipeline,
    src: &mut dyn FrameSource,
    events: Option<PathBuf>,
) -> Result<Pipeline> {
    let mut log = events.map(std::fs::File::create).transpose()?;
    let mut n = 0u64;
    let mut busy = 0f64;
    let mut worst = 0f64;
    let mut last_t = 0.0;
    while let Some(f) = src.next_frame()? {
        let t0 = Instant::now();
        pipe.process(&f.view());
        let dt = t0.elapsed().as_secs_f64() * 1000.0;
        busy += dt;
        worst = worst.max(dt);
        n += 1;
        last_t = f.t_ms;
        if let Some(log) = log.as_mut() {
            for e in &pipe.events {
                writeln!(
                    log,
                    r#"{{"t_ms":{:.1},"delta":{},"text":"{}","class":{},"correction":{}}}"#,
                    e.t_ms, e.delta, e.text, e.class, e.correction
                )?;
            }
        }
        if n.is_multiple_of(60) {
            let r = pipe.report(f.t_ms);
            eprint!(
                "\rt={:>7.1}s  DPS: {:>9}  fight {:>9} in {:>5.1}s  hits {:>5}   ",
                f.t_ms / 1000.0,
                format_short(r.rolling_dps),
                format_short(r.fight_total as f64),
                r.fight_secs,
                r.fight_hits
            );
        }
    }
    let r = pipe.report(last_t);
    eprintln!();
    println!("frames:        {n}");
    println!(
        "avg frame ms:  {:.2}  (worst {:.2}, budget 16.67 at 60 fps)",
        busy / n.max(1) as f64,
        worst
    );
    println!("fight DPS:     {}", format_short(r.fight_dps));
    println!(
        "fight total:   {} ({})",
        format_short(r.fight_total as f64),
        r.fight_total
    );
    println!(
        "session total: {} ({})",
        format_short(r.session_total as f64),
        r.session_total
    );
    println!("hits:          {}", r.fight_hits);
    println!("biggest hit:   {}", format_short(r.biggest_hit as f64));
    Ok(pipe)
}

fn main() -> Result<()> {
    let cli = Cli::parse();
    let cfg = Config::load_or_default(Some(&cli.config))?;
    match cli.cmd {
        Cmd::Replay { path, fps, events } => {
            let mut src = open_path(&path, fps)?;
            run_source(Pipeline::from_config(cfg)?, src.as_mut(), events)?;
        }
        Cmd::Bench {
            width,
            height,
            frames,
            seed,
            stress,
        } => {
            let mut cfg = cfg;
            cfg.templates_dir = None; // synthetic font
            let mut scene = Scene::new(width, height, 60.0, seed);
            if !stress {
                // Single-target dummy: ~4 hits/s within two orders of magnitude.
                scene.hit_interval_ms = 250.0;
                scene.hit_jitter_ms = 80.0;
                scene.value_range = (2e11, 2e13);
            }
            let mut src = Synthetic { scene, frames };
            println!("synthetic {width}x{height}, {frames} frames");
            run_source(Pipeline::from_config(cfg)?, &mut src, None)?;
            let s = &src.scene;
            println!(
                "truth total:   {} ({}) over {} hits",
                format_short(s.truth_total as f64),
                s.truth_total,
                s.truth_hits
            );
        }
        Cmd::Synth {
            out,
            width,
            height,
            frames,
        } => {
            std::fs::create_dir_all(&out)?;
            let mut scene = Scene::new(width, height, 60.0, 7);
            for i in 0..frames {
                scene
                    .next_frame()
                    .to_rgba_image()
                    .save(out.join(format!("frame_{i:05}.png")))?;
            }
            std::fs::write(
                out.join("truth.json"),
                format!(
                    r#"{{"total":{},"hits":{}}}"#,
                    scene.truth_total, scene.truth_hits
                ),
            )?;
            println!(
                "wrote {frames} frames to {}; truth total {} over {} hits",
                out.display(),
                scene.truth_total,
                scene.truth_hits
            );
        }
        Cmd::Calibrate {
            screenshot,
            ui_scale,
            write,
        } => {
            let mut cfg = cfg;
            if let Some(s) = ui_scale {
                cfg.ui_scale = s;
            }
            let img = image::open(&screenshot)
                .with_context(|| format!("opening {}", screenshot.display()))?
                .to_rgba8();
            let f = d4dps_core::OwnedFrame::from_rgba_image(&img, 0.0);
            let r = d4dps_core::calibrate::estimate(&f.view(), &cfg);
            let mask_path = screenshot.with_extension("mask.png");
            d4dps_core::calibrate::save_mask_png(&f.view(), &cfg, &mask_path)?;
            println!("screen {}x{}, ui_scale {}", f.width, f.height, cfg.ui_scale);
            println!("digit-like components: {}", r.candidates);
            match (r.median_glyph_h, r.suggested_ref) {
                (Some(h), Some(s)) => {
                    println!(
                        "median digit height: {h:.0}px -> glyph_height_ref {:?} (current {:?})",
                        s, cfg.glyph_height_ref
                    );
                    if write {
                        cfg.glyph_height_ref = s;
                        cfg.save(&cli.config)?;
                        println!("saved {}", cli.config.display());
                    }
                }
                _ => println!(
                    "no damage-like text found; check the color ranges and ROI in the mask image"
                ),
            }
            println!("mask image: {}", mask_path.display());
        }
        Cmd::ExtractGlyphs { screenshots, out } => {
            let mut n = 0;
            for p in &screenshots {
                let img = image::open(p)
                    .with_context(|| format!("opening {}", p.display()))?
                    .to_rgba8();
                let f = d4dps_core::OwnedFrame::from_rgba_image(&img, 0.0);
                n += d4dps_core::calibrate::extract_glyphs(&f.view(), &cfg, &out, n)?;
            }
            println!(
                "wrote {n} glyph crops to {}. Keep one clean crop per character, rename to 0.png..9.png, K/M/B/T/Q.png, and set templates_dir.",
                out.display()
            );
        }
        Cmd::LabelGlyphs {
            screenshot,
            r#box,
            text,
            out,
            overwrite,
            variant,
        } => {
            let img = image::open(&screenshot)
                .with_context(|| format!("opening {}", screenshot.display()))?
                .to_rgba8();
            let f = d4dps_core::OwnedFrame::from_rgba_image(&img, 0.0);
            let b: Vec<u32> = r#box
                .split(',')
                .map(|v| v.trim().parse())
                .collect::<Result<_, _>>()
                .context("--box x,y,w,h")?;
            anyhow::ensure!(b.len() == 4, "--box needs x,y,w,h");
            let w = d4dps_core::calibrate::label_glyphs(
                &f.view(),
                &cfg,
                (b[0], b[1], b[2], b[3]),
                &text,
                &out,
                overwrite,
                variant,
            )?;
            println!("{text}: wrote [{w}] to {}", out.display());
        }
        Cmd::InitConfig => {
            Config::default().save(&cli.config)?;
            d4dps_core::synth::write_builtin_templates(std::path::Path::new("templates-example"))?;
            println!("wrote {} and templates-example/", cli.config.display());
        }
        Cmd::Live { monitor } => live(cfg, monitor)?,
    }
    Ok(())
}

#[cfg(windows)]
fn live(cfg: Config, monitor: u32) -> Result<()> {
    use d4dps_core::capture_win::DesktopDuplication;
    let roi_frac = cfg.roi;
    let mut pipe = Pipeline::from_config(cfg)?;
    let mut cap = DesktopDuplication::new(monitor, Some(roi_frac))?;
    let start = Instant::now();
    let mut last_print = 0.0;
    loop {
        let Some(frame) = cap.next_frame(100)? else {
            continue;
        };
        pipe.process(&frame.view());
        let now = start.elapsed().as_secs_f64() * 1000.0;
        if now - last_print > 250.0 {
            last_print = now;
            let r = pipe.report(frame.t_ms);
            eprint!(
                "\rDPS: {:>9}  fight {:>9} {:>5.1}s  hits {:>5}  frame {:.1}ms   ",
                format_short(r.rolling_dps),
                format_short(r.fight_total as f64),
                r.fight_secs,
                r.fight_hits,
                pipe.times.total_us() as f64 / 1000.0
            );
        }
    }
}

#[cfg(not(windows))]
fn live(_cfg: Config, _monitor: u32) -> Result<()> {
    anyhow::bail!(
        "live capture needs Windows (DXGI Desktop Duplication). Use `replay` or `bench` here."
    )
}
