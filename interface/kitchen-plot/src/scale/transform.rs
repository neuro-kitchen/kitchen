//! One cell's mapping between data and pixels.

use super::cell::Rect;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transform {
    pub rect: Rect,
    pub x: (f32, f32),
    pub y: (f32, f32),
}

impl Transform {
    pub fn new(rect: Rect, x: (f32, f32), y: (f32, f32)) -> Self {
        Self { rect, x, y }
    }

    /// The pixel column of data `x`.
    pub fn px(&self, x: f32) -> f32 {
        self.rect.x + (x - self.x.0) / (self.x.1 - self.x.0).max(1e-12) * self.rect.w
    }

    /// The pixel row of data `y` (rows grow down).
    pub fn py(&self, y: f32) -> f32 {
        self.rect.y + self.rect.h - (y - self.y.0) / (self.y.1 - self.y.0).max(1e-12) * self.rect.h
    }

    pub fn to_px(&self, (x, y): (f32, f32)) -> (f32, f32) {
        (self.px(x), self.py(y))
    }

    /// The data point under pixel `(px, py)`.
    pub fn to_data(&self, (px, py): (f32, f32)) -> (f32, f32) {
        let fx = (px - self.rect.x) / self.rect.w.max(1e-6);
        let fy = (self.rect.y + self.rect.h - py) / self.rect.h.max(1e-6);
        (self.x.0 + fx * (self.x.1 - self.x.0), self.y.0 + fy * (self.y.1 - self.y.0))
    }

    /// Data units per pixel on each axis.
    pub fn per_px(&self) -> (f32, f32) {
        ((self.x.1 - self.x.0) / self.rect.w.max(1e-6), (self.y.1 - self.y.0) / self.rect.h.max(1e-6))
    }

    /// Whether pixel `(x, y)` is in the cell, with a pixel to spare.
    pub fn inside(&self, (x, y): (f32, f32)) -> bool {
        let r = &self.rect;
        x >= r.x - 1.0 && x <= r.x + r.w + 1.0 && y >= r.y - 1.0 && y <= r.y + r.h + 1.0
    }
}
