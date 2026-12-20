//! Screen-only Diablo IV damage meter core. Reads pixels, never game memory.

pub mod activity;
pub mod calibrate;
pub mod cc;
pub mod config;
pub mod dps;
pub mod frame;
pub mod glyph;
pub mod mask;
pub mod ocr;
pub mod parse;
pub mod pipeline;
pub mod session;
pub mod snapshot;
pub mod source;
pub mod synth;
pub mod tracker;

#[cfg(windows)]
pub mod capture_win;

pub use config::Config;
pub use dps::DpsReport;
pub use frame::{Frame, OwnedFrame};
pub use parse::format_short;
pub use pipeline::Pipeline;
