//! A rendered image: `width × height` pixels, row-major, BGRA bytes.

use super::canvas::Canvas;
use super::pixel::Pixel;

#[derive(Debug, Clone, PartialEq)]
pub struct Frame {
    pub width: u32,
    pub height: u32,
    data: Vec<u8>,
}

impl Frame {
    /// A transparent black frame.
    pub fn new(width: u32, height: u32) -> Self {
        Self { width, height, data: vec![0; width as usize * height as usize * 4] }
    }

    pub fn pixels(&self) -> &[Pixel] {
        bytemuck::cast_slice(&self.data)
    }

    pub fn pixels_mut(&mut self) -> &mut [Pixel] {
        bytemuck::cast_slice_mut(&mut self.data)
    }

    /// The pixel at `(x, y)`.
    pub fn at(&self, x: u32, y: u32) -> Option<Pixel> {
        (x < self.width && y < self.height).then(|| self.pixels()[(y * self.width + x) as usize])
    }

    /// A canvas drawing into this frame.
    pub fn canvas(&mut self) -> Canvas<'_> {
        let (width, height) = (self.width as usize, self.height as usize);
        Canvas { pixels: self.pixels_mut(), width, height }
    }

    /// The BGRA bytes (what GPUI uploads).
    pub fn into_bgra(self) -> Vec<u8> {
        self.data
    }

    /// RGBA bytes (PNG files).
    pub fn to_rgba(&self) -> Vec<u8> {
        self.pixels().iter().flat_map(|p| [p.r, p.g, p.b, p.a]).collect()
    }
}
