//! Live capture with DXGI Desktop Duplication (Windows 8+).
//!
//! Only the ROI is copied from the GPU to a CPU-readable staging texture
//! (`CopySubresourceRegion`), so readback stays small at high resolutions.
//! Frames are produced only when the desktop changes; `next_frame` returns
//! `None` on timeout. Works with borderless windowed games. Exclusive
//! fullscreen may lose access (DXGI_ERROR_ACCESS_LOST); we then recreate the
//! duplication.

use crate::frame::OwnedFrame;
use anyhow::{Context, Result, bail};
use std::time::Instant;
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct3D::D3D_DRIVER_TYPE_UNKNOWN;
use windows::Win32::Graphics::Direct3D11::{
    D3D11_BOX, D3D11_CPU_ACCESS_READ, D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_MAP_READ,
    D3D11_MAPPED_SUBRESOURCE, D3D11_SDK_VERSION, D3D11_TEXTURE2D_DESC, D3D11_USAGE_STAGING,
    D3D11CreateDevice, ID3D11Device, ID3D11DeviceContext, ID3D11Texture2D,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_SAMPLE_DESC};
use windows::Win32::Graphics::Dxgi::{
    CreateDXGIFactory1, DXGI_ERROR_ACCESS_LOST, DXGI_ERROR_WAIT_TIMEOUT, DXGI_OUTDUPL_FRAME_INFO,
    IDXGIAdapter1, IDXGIFactory1, IDXGIOutput1, IDXGIOutputDuplication, IDXGIResource,
};
use windows::core::Interface;

pub struct DesktopDuplication {
    device: ID3D11Device,
    ctx: ID3D11DeviceContext,
    output: IDXGIOutput1,
    dupl: IDXGIOutputDuplication,
    staging: Option<ID3D11Texture2D>,
    staging_full: Option<ID3D11Texture2D>,
    /// Copy the whole screen on the next frame (activity detection).
    full_next: bool,
    /// Whether the last frame returned was a full copy.
    pub last_was_full: bool,
    /// Full output size.
    pub width: u32,
    pub height: u32,
    roi_frac: Option<[f32; 4]>,
    /// ROI in pixels (x, y, w, h).
    roi: (u32, u32, u32, u32),
    start: Instant,
    /// Reused output buffer: a full-size frame where only the ROI is filled.
    frame: OwnedFrame,
}

/// One monitor as DXGI enumerates it. `index` is what
/// `DesktopDuplication::new` takes; `display` is the Windows display number
/// from the device name (`\\.\DISPLAY2` -> 2), which is what people see.
#[derive(Clone, Debug)]
pub struct OutputInfo {
    pub index: u32,
    pub display: u32,
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    /// The primary monitor sits at the desktop origin.
    pub primary: bool,
}

/// All monitors attached to the desktop, in capture-index order.
pub fn list_outputs() -> Vec<OutputInfo> {
    let mut out = Vec::new();
    unsafe {
        let Ok(factory) = CreateDXGIFactory1::<IDXGIFactory1>() else {
            return out;
        };
        let mut n = 0u32;
        let mut a = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(a) {
            let mut o = 0u32;
            while let Ok(output) = adapter.EnumOutputs(o) {
                if let Ok(d) = output.GetDesc() {
                    let r = d.DesktopCoordinates;
                    let len = d.DeviceName.iter().position(|&c| c == 0).unwrap_or(32);
                    let name = String::from_utf16_lossy(&d.DeviceName[..len]);
                    let digits: String = name
                        .chars()
                        .rev()
                        .take_while(|c| c.is_ascii_digit())
                        .collect::<Vec<_>>()
                        .into_iter()
                        .rev()
                        .collect();
                    out.push(OutputInfo {
                        index: n,
                        display: digits.parse().unwrap_or(n + 1),
                        x: r.left,
                        y: r.top,
                        width: (r.right - r.left) as u32,
                        height: (r.bottom - r.top) as u32,
                        primary: r.left == 0 && r.top == 0,
                    });
                }
                n += 1;
                o += 1;
            }
            a += 1;
        }
    }
    out
}

/// The capture index of the monitor that holds the point (x, y).
pub fn output_at(x: i32, y: i32) -> Option<u32> {
    list_outputs()
        .into_iter()
        .find(|o| x >= o.x && y >= o.y && x < o.x + o.width as i32 && y < o.y + o.height as i32)
        .map(|o| o.index)
}

fn find_output(index: u32) -> Result<(IDXGIAdapter1, IDXGIOutput1)> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().context("CreateDXGIFactory1")?;
        let mut n = 0u32;
        let mut a = 0u32;
        while let Ok(adapter) = factory.EnumAdapters1(a) {
            let mut o = 0u32;
            while let Ok(output) = adapter.EnumOutputs(o) {
                if n == index {
                    return Ok((adapter, output.cast::<IDXGIOutput1>()?));
                }
                n += 1;
                o += 1;
            }
            a += 1;
        }
    }
    bail!("monitor {index} not found")
}

impl DesktopDuplication {
    /// `roi_frac`: x, y, w, h as fractions of the output; `None` = whole screen.
    pub fn new(monitor: u32, roi_frac: Option<[f32; 4]>) -> Result<Self> {
        let (adapter, output) = find_output(monitor)?;
        let mut device = None;
        let mut ctx = None;
        unsafe {
            D3D11CreateDevice(
                &adapter,
                D3D_DRIVER_TYPE_UNKNOWN,
                HMODULE::default(),
                D3D11_CREATE_DEVICE_BGRA_SUPPORT,
                None,
                D3D11_SDK_VERSION,
                Some(&mut device),
                None,
                Some(&mut ctx),
            )
            .context("D3D11CreateDevice")?;
        }
        let device = device.context("no D3D11 device")?;
        let ctx = ctx.context("no D3D11 context")?;
        let dupl = unsafe { output.DuplicateOutput(&device) }
            .context("DuplicateOutput (another app may hold it, or the session is locked)")?;
        let desc = unsafe { output.GetDesc() }?;
        let r = desc.DesktopCoordinates;
        let (width, height) = ((r.right - r.left) as u32, (r.bottom - r.top) as u32);
        let mut s = Self {
            device,
            ctx,
            output,
            dupl,
            staging: None,
            staging_full: None,
            full_next: false,
            last_was_full: false,
            width,
            height,
            roi_frac,
            roi: (0, 0, width, height),
            start: Instant::now(),
            frame: OwnedFrame::new(width, height, 0.0),
        };
        s.set_roi(roi_frac);
        Ok(s)
    }

    pub fn set_roi(&mut self, roi_frac: Option<[f32; 4]>) {
        self.roi_frac = roi_frac;
        self.roi = match roi_frac {
            Some(f) => {
                let x = (f[0] * self.width as f32) as u32;
                let y = (f[1] * self.height as f32) as u32;
                let w = ((f[2] * self.width as f32) as u32).min(self.width - x);
                let h = ((f[3] * self.height as f32) as u32).min(self.height - y);
                (x, y, w.max(1), h.max(1))
            }
            None => (0, 0, self.width, self.height),
        };
        self.staging = None;
    }

    /// Ask for one full-screen copy on the next frame (about once a second
    /// for activity detection; the ROI path stays small otherwise).
    pub fn request_full(&mut self) {
        self.full_next = true;
    }

    fn staging(&mut self, full: bool) -> Result<ID3D11Texture2D> {
        let slot = if full {
            &self.staging_full
        } else {
            &self.staging
        };
        if let Some(t) = slot {
            return Ok(t.clone());
        }
        let (w, h) = if full {
            (self.width, self.height)
        } else {
            (self.roi.2, self.roi.3)
        };
        let desc = D3D11_TEXTURE2D_DESC {
            Width: w,
            Height: h,
            MipLevels: 1,
            ArraySize: 1,
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC {
                Count: 1,
                Quality: 0,
            },
            Usage: D3D11_USAGE_STAGING,
            BindFlags: 0,
            CPUAccessFlags: D3D11_CPU_ACCESS_READ.0 as u32,
            MiscFlags: 0,
        };
        let mut tex = None;
        unsafe { self.device.CreateTexture2D(&desc, None, Some(&mut tex)) }
            .context("CreateTexture2D staging")?;
        let tex = tex.context("no staging texture")?;
        if full {
            self.staging_full = Some(tex.clone());
        } else {
            self.staging = Some(tex.clone());
        }
        Ok(tex)
    }

    fn recreate(&mut self) -> Result<()> {
        self.dupl = unsafe { self.output.DuplicateOutput(&self.device) }
            .context("DuplicateOutput after access lost")?;
        Ok(())
    }

    /// Wait up to `timeout_ms` for a new desktop image. The returned frame is
    /// full-size with only the ROI filled; pass the same ROI to the pipeline.
    pub fn next_frame(&mut self, timeout_ms: u32) -> Result<Option<&OwnedFrame>> {
        let mut info = DXGI_OUTDUPL_FRAME_INFO::default();
        let mut res: Option<IDXGIResource> = None;
        if let Err(e) = unsafe { self.dupl.AcquireNextFrame(timeout_ms, &mut info, &mut res) } {
            if e.code() == DXGI_ERROR_WAIT_TIMEOUT {
                return Ok(None);
            }
            if e.code() == DXGI_ERROR_ACCESS_LOST {
                self.recreate()?;
                return Ok(None);
            }
            return Err(e).context("AcquireNextFrame");
        }
        let full = std::mem::take(&mut self.full_next);
        let result = (|| -> Result<()> {
            let tex: ID3D11Texture2D = res.context("no desktop resource")?.cast()?;
            let staging = self.staging(full)?;
            let (x, y, w, h) = if full {
                (0, 0, self.width, self.height)
            } else {
                self.roi
            };
            let bx = D3D11_BOX {
                left: x,
                top: y,
                front: 0,
                right: x + w,
                bottom: y + h,
                back: 1,
            };
            unsafe {
                self.ctx
                    .CopySubresourceRegion(&staging, 0, 0, 0, 0, &tex, 0, Some(&bx));
                let mut mapped = D3D11_MAPPED_SUBRESOURCE::default();
                self.ctx
                    .Map(&staging, 0, D3D11_MAP_READ, 0, Some(&mut mapped))
                    .context("Map staging")?;
                let src = std::slice::from_raw_parts(
                    mapped.pData as *const u8,
                    mapped.RowPitch as usize * h as usize,
                );
                let stride = self.frame.stride;
                for row in 0..h as usize {
                    let s = &src[row * mapped.RowPitch as usize
                        ..row * mapped.RowPitch as usize + w as usize * 4];
                    let d0 = (y as usize + row) * stride + x as usize * 4;
                    self.frame.data[d0..d0 + w as usize * 4].copy_from_slice(s);
                }
                self.ctx.Unmap(&staging, 0);
            }
            Ok(())
        })();
        unsafe {
            let _ = self.dupl.ReleaseFrame();
        }
        result?;
        self.last_was_full = full;
        self.frame.t_ms = self.start.elapsed().as_secs_f64() * 1000.0;
        Ok(Some(&self.frame))
    }

    /// Like [`next_frame`](Self::next_frame), plus whether the frame covers
    /// the whole screen (after [`request_full`](Self::request_full)).
    pub fn next_frame_full(&mut self, timeout_ms: u32) -> Result<Option<(&OwnedFrame, bool)>> {
        if self.next_frame(timeout_ms)?.is_none() {
            return Ok(None);
        }
        Ok(Some((&self.frame, self.last_was_full)))
    }
}
