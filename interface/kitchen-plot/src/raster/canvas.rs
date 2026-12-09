//! Bounds-checked, anti-aliased drawing into a pixel buffer.

use super::pixel::Pixel;

pub struct Canvas<'a> {
    pub pixels: &'a mut [Pixel],
    pub width: usize,
    pub height: usize,
}

impl Canvas<'_> {
    pub fn fill(&mut self, c: Pixel) {
        self.pixels.fill(c);
    }

    pub fn set(&mut self, x: usize, y: usize, c: Pixel) {
        if x < self.width && y < self.height {
            self.pixels[y * self.width + x] = c;
        }
    }

    pub fn blend(&mut self, x: usize, y: usize, c: Pixel, alpha: f32) {
        if x < self.width && y < self.height && alpha > 0.0 {
            let p = &mut self.pixels[y * self.width + x];
            *p = p.mix(c, alpha.min(1.0));
        }
    }

    pub fn vline(&mut self, x: usize, y0: usize, y1: usize, c: Pixel) {
        for y in y0..y1.min(self.height) {
            self.set(x, y, c);
        }
    }

    pub fn vline_alpha(&mut self, x: usize, y0: usize, y1: usize, c: Pixel, alpha: f32) {
        for y in y0..y1.min(self.height) {
            self.blend(x, y, c, alpha);
        }
    }

    /// Fills column `x` between fractional rows `top..bottom`, partial coverage at the ends.
    pub fn span_aa(&mut self, x: usize, top: f32, bottom: f32, c: Pixel) {
        self.span_aa_alpha(x, top, bottom, c, 1.0);
    }

    /// Like [`Self::span_aa`], with an overall opacity.
    pub fn span_aa_alpha(&mut self, x: usize, top: f32, bottom: f32, c: Pixel, alpha: f32) {
        let top = top.max(0.0);
        let bottom = bottom.min(self.height as f32);
        if bottom <= top || x >= self.width {
            return;
        }
        let (first, last) = (top.floor() as usize, (bottom.ceil() as usize).min(self.height));
        for y in first..last {
            let coverage = (bottom.min(y as f32 + 1.0) - top.max(y as f32)).clamp(0.0, 1.0);
            self.blend(x, y, c, coverage * alpha);
        }
    }

    /// Fills an axis-aligned rectangle (clipped), blended with `alpha`.
    pub fn rect(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, c: Pixel, alpha: f32) {
        let xa = x0.max(0.0).floor() as usize;
        let xb = (x1.min(self.width as f32).ceil().max(0.0) as usize).min(self.width);
        for x in xa..xb {
            let cover_x = (x1.min(x as f32 + 1.0) - x0.max(x as f32)).clamp(0.0, 1.0);
            if cover_x > 0.0 {
                self.span_aa_alpha(x, y0, y1, c, alpha * cover_x);
            }
        }
    }

    /// A small square of whole pixels around `(x, y)` (`r` px each way), blended: the fast path
    /// for scatter points, where anti-aliased edges of a 3-px mark do not show.
    pub fn square(&mut self, x: f32, y: f32, r: f32, c: Pixel, alpha: f32) {
        let (x0, x1) = ((x - r).round().max(0.0) as usize, ((x + r).round().max(0.0) as usize).min(self.width));
        let (y0, y1) = ((y - r).round().max(0.0) as usize, ((y + r).round().max(0.0) as usize).min(self.height));
        let a = alpha.clamp(0.0, 1.0);
        for yy in y0..y1.max(y0 + 1).min(self.height) {
            let row = &mut self.pixels[yy * self.width..(yy + 1) * self.width];
            for p in &mut row[x0..x1.max(x0 + 1).min(self.width)] {
                *p = p.mix(c, a);
            }
        }
    }

    /// Fills row `y` from fractional columns `a..b`, partial coverage at the ends.
    pub fn row_span(&mut self, y: usize, a: f32, b: f32, c: Pixel, alpha: f32) {
        let a = a.max(0.0);
        let b = b.min(self.width as f32);
        if b <= a || y >= self.height {
            return;
        }
        for x in a.floor() as usize..(b.ceil() as usize).min(self.width) {
            let coverage = (b.min(x as f32 + 1.0) - a.max(x as f32)).clamp(0.0, 1.0);
            self.blend(x, y, c, coverage * alpha);
        }
    }
}
