//! Anti-aliased polylines: one vertical span per pixel column between consecutive points, in
//! either direction (curves go back on themselves: contours, trajectories, violins).

use super::Cell;
use crate::model::layer::Lines;
use crate::raster::{Canvas, Pixel};

/// A line through `points` (pixels) `width` px wide.
pub fn polyline(canvas: &mut Canvas, points: &[(f32, f32)], c: Pixel, alpha: f32, width: f32) {
    for w in points.windows(2) {
        segment(canvas, w[0], w[1], c, alpha, width);
    }
}

/// One segment from `a` to `b` (pixels).
pub fn segment(canvas: &mut Canvas, a: (f32, f32), b: (f32, f32), c: Pixel, alpha: f32, width: f32) {
    if !(a.0.is_finite() && a.1.is_finite() && b.0.is_finite() && b.1.is_finite()) {
        return;
    }
    let ((x0, y0), (x1, y1)) = if a.0 <= b.0 { (a, b) } else { (b, a) };
    let (xa, xb) = (x0.round() as i64, x1.round() as i64);
    let last = (canvas.width as i64 - 1).min(xb);
    for x in xa.max(0)..=last {
        let (f, f2) = if xb > xa {
            ((x - xa) as f32 / (xb - xa) as f32, ((x + 1 - xa) as f32 / (xb - xa) as f32).min(1.0))
        } else {
            (0.0, 1.0)
        };
        let (ya, yb) = (y0 + (y1 - y0) * f, y0 + (y1 - y0) * f2);
        let (top, bottom) = (ya.min(yb) - width * 0.5, ya.max(yb) + width * 0.5);
        canvas.span_aa_alpha(x as usize, top, bottom, c, alpha);
    }
}

pub fn paint(canvas: &mut Canvas, l: &Lines, cell: &Cell) {
    let (c, r) = (cell.palette.ink(l.ink), cell.t.rect);
    let (lo, hi) = (r.y, r.y + r.h);
    for line in &l.lines {
        let pts: Vec<(f32, f32)> = line
            .iter()
            .map(|&p| cell.t.to_px(p))
            .map(|(x, y)| (x.clamp(r.x - r.w, r.x + 2.0 * r.w), y.clamp(lo, hi)))
            .collect();
        // Clipped to the cell column by column
        let clipped: Vec<(f32, f32)> = pts.into_iter().map(|(x, y)| (x.clamp(r.x, r.x + r.w), y)).collect();
        polyline(canvas, &clipped, c, l.alpha, l.width * cell.scale);
    }
}
