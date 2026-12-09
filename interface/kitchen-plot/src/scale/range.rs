//! The visible range of a chart.

/// x and y ranges in the data's units (y is ignored by cells that fit it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Range2 {
    pub x: (f32, f32),
    pub y: (f32, f32),
}

impl Range2 {
    pub fn new(x: (f32, f32), y: (f32, f32)) -> Self {
        Self { x, y }
    }

    /// The point at fractions `(fx, fy)` of the range (`fy` from the top, as on screen).
    pub fn at(&self, (fx, fy): (f32, f32)) -> (f32, f32) {
        (self.x.0 + fx * (self.x.1 - self.x.0), self.y.1 - fy * (self.y.1 - self.y.0))
    }

    /// A key for caching what was drawn for this range.
    pub fn bits(&self) -> [u32; 4] {
        [self.x.0.to_bits(), self.x.1.to_bits(), self.y.0.to_bits(), self.y.1.to_bits()]
    }
}
