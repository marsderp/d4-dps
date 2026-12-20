/// A BGRA8 frame (the native DXGI desktop format). `stride` is in bytes.
pub struct Frame<'a> {
    pub width: u32,
    pub height: u32,
    pub stride: usize,
    pub data: &'a [u8],
    /// Timestamp in milliseconds.
    pub t_ms: f64,
}

#[derive(Clone)]
pub struct OwnedFrame {
    pub width: u32,
    pub height: u32,
    pub stride: usize,
    pub data: Vec<u8>,
    pub t_ms: f64,
}

impl OwnedFrame {
    pub fn view(&self) -> Frame<'_> {
        Frame {
            width: self.width,
            height: self.height,
            stride: self.stride,
            data: &self.data,
            t_ms: self.t_ms,
        }
    }

    pub fn new(width: u32, height: u32, t_ms: f64) -> Self {
        Self {
            width,
            height,
            stride: width as usize * 4,
            data: vec![0; width as usize * height as usize * 4],
            t_ms,
        }
    }

    pub fn from_rgba_image(img: &image::RgbaImage, t_ms: f64) -> Self {
        let mut data = img.as_raw().clone();
        for px in data.as_chunks_mut::<4>().0 {
            px.swap(0, 2); // RGBA -> BGRA
        }
        Self {
            width: img.width(),
            height: img.height(),
            stride: img.width() as usize * 4,
            data,
            t_ms,
        }
    }

    pub fn to_rgba_image(&self) -> image::RgbaImage {
        let mut out = image::RgbaImage::new(self.width, self.height);
        for y in 0..self.height as usize {
            for x in 0..self.width as usize {
                let i = y * self.stride + x * 4;
                let p = &self.data[i..i + 4];
                out.put_pixel(x as u32, y as u32, image::Rgba([p[2], p[1], p[0], 255]));
            }
        }
        out
    }
}
