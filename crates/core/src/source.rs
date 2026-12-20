//! Frame sources for replay: a folder of images, a video (decoded by ffmpeg),
//! or the synthetic scene.

use crate::frame::OwnedFrame;
use crate::synth::Scene;
use anyhow::{Context, Result, bail};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

pub trait FrameSource {
    fn next_frame(&mut self) -> Result<Option<OwnedFrame>>;
    /// Nominal frame rate, used for timestamps.
    fn fps(&self) -> f64;
}

/// PNG/JPG/BMP files in name order. Timestamps are index / fps.
pub struct ImageDir {
    files: Vec<PathBuf>,
    idx: usize,
    fps: f64,
}

impl ImageDir {
    pub fn open(dir: &Path, fps: f64) -> Result<Self> {
        let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
            .with_context(|| format!("reading {}", dir.display()))?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                matches!(
                    p.extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.to_ascii_lowercase())
                        .as_deref(),
                    Some("png" | "jpg" | "jpeg" | "bmp")
                )
            })
            .collect();
        files.sort();
        if files.is_empty() {
            bail!("no images in {}", dir.display());
        }
        Ok(Self { files, idx: 0, fps })
    }
}

impl FrameSource for ImageDir {
    fn next_frame(&mut self) -> Result<Option<OwnedFrame>> {
        let Some(p) = self.files.get(self.idx) else {
            return Ok(None);
        };
        let img = image::open(p)
            .with_context(|| format!("decoding {}", p.display()))?
            .to_rgba8();
        let t = self.idx as f64 * 1000.0 / self.fps;
        self.idx += 1;
        Ok(Some(OwnedFrame::from_rgba_image(&img, t)))
    }
    fn fps(&self) -> f64 {
        self.fps
    }
}

/// Any video ffmpeg can read, piped as raw BGRA. Needs `ffmpeg` and `ffprobe` on PATH.
pub struct Video {
    child: Child,
    w: u32,
    h: u32,
    fps: f64,
    idx: u64,
}

impl Video {
    pub fn open(path: &Path, fps_override: Option<f64>) -> Result<Self> {
        let probe = Command::new("ffprobe")
            .args([
                "-v",
                "error",
                "-select_streams",
                "v:0",
                "-show_entries",
                "stream=width,height,r_frame_rate,color_space",
                "-of",
                "default=nw=1",
            ])
            .arg(path)
            .output()
            .context("running ffprobe (is ffmpeg installed and on PATH?)")?;
        let out = String::from_utf8_lossy(&probe.stdout);
        // key=value lines; ffprobe orders them its own way.
        let get = |k: &str| {
            out.lines()
                .find_map(|l| l.strip_prefix(k).and_then(|r| r.strip_prefix('=')))
                .map(|v| v.trim().to_string())
        };
        let (Some(ws), Some(hs)) = (get("width"), get("height")) else {
            bail!(
                "ffprobe could not read {}: {}",
                path.display(),
                String::from_utf8_lossy(&probe.stderr)
            );
        };
        let (w, h): (u32, u32) = (ws.parse()?, hs.parse()?);
        let rate = get("r_frame_rate").unwrap_or_default();
        let space = get("color_space").unwrap_or_default();
        let fps = fps_override.unwrap_or_else(|| {
            let mut r = rate.split('/');
            let n: f64 = r.next().and_then(|s| s.parse().ok()).unwrap_or(60.0);
            let d: f64 = r.next().and_then(|s| s.parse().ok()).unwrap_or(1.0);
            if d > 0.0 { n / d } else { 60.0 }
        });
        // Recorders (OBS, ShadowPlay) often leave HD video untagged, and
        // ffmpeg then decodes it as BT.601, which shifts hues by several
        // degrees (D4's damage yellow moves from ~54 to ~60). HD is BT.709
        // by convention, so use that unless the file says otherwise.
        let untagged = space.is_empty() || space == "unknown";
        let mut vf = Vec::new();
        if untagged && h >= 720 {
            vf = vec![
                "-vf",
                "scale=in_color_matrix=bt709:in_range=tv:out_range=pc",
            ];
        }
        let child = Command::new("ffmpeg")
            .args(["-v", "error", "-i"])
            .arg(path)
            .args(&vf)
            .args(["-f", "rawvideo", "-pix_fmt", "bgra", "-"])
            .stdout(Stdio::piped())
            .stdin(Stdio::null())
            .spawn()
            .context("running ffmpeg")?;
        Ok(Self {
            child,
            w,
            h,
            fps,
            idx: 0,
        })
    }
}

impl FrameSource for Video {
    fn next_frame(&mut self) -> Result<Option<OwnedFrame>> {
        let mut f = OwnedFrame::new(self.w, self.h, self.idx as f64 * 1000.0 / self.fps);
        let out = self.child.stdout.as_mut().expect("piped stdout");
        match out.read_exact(&mut f.data) {
            Ok(()) => {
                self.idx += 1;
                Ok(Some(f))
            }
            Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn fps(&self) -> f64 {
        self.fps
    }
}

impl Drop for Video {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

pub struct Synthetic {
    pub scene: Scene,
    pub frames: u64,
}

impl FrameSource for Synthetic {
    fn next_frame(&mut self) -> Result<Option<OwnedFrame>> {
        if self.scene.frame_no >= self.frames {
            return Ok(None);
        }
        Ok(Some(self.scene.next_frame()))
    }
    fn fps(&self) -> f64 {
        self.scene.fps
    }
}

/// Pick a source from a path: directory -> images, file -> video.
pub fn open_path(path: &Path, fps: Option<f64>) -> Result<Box<dyn FrameSource>> {
    if path.is_dir() {
        Ok(Box::new(ImageDir::open(path, fps.unwrap_or(60.0))?))
    } else {
        Ok(Box::new(Video::open(path, fps)?))
    }
}
