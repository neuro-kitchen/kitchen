//! One 8-bit pixel, laid out as B, G, R, A: the order GPUI uploads, so a frame reaches the
//! screen without a conversion.

use bytemuck::{Pod, Zeroable};

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Pod, Zeroable)]
pub struct Pixel {
    pub b: u8,
    pub g: u8,
    pub r: u8,
    pub a: u8,
}

impl Pixel {
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self { b, g, r, a: 255 }
    }

    /// `0xRRGGBB` as a pixel.
    pub const fn hex(c: u32) -> Self {
        Self::rgb((c >> 16) as u8, (c >> 8) as u8, c as u8)
    }

    /// `self` moved toward `other` by `t` (0–1).
    pub fn mix(self, other: Pixel, t: f32) -> Pixel {
        let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t.clamp(0.0, 1.0)) as u8;
        Pixel::rgb(m(self.r, other.r), m(self.g, other.g), m(self.b, other.b))
    }
}
