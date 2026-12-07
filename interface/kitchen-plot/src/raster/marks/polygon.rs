//! Filled polygons (even-odd scanlines, anti-aliased along each row), coloured by ink or by
//! value, outlined when asked.

use super::{Cell, line};
use crate::model::layer::Polygons;
use crate::raster::{Canvas, Pixel};

/// Fills `poly` (pixels) in `c` with `alpha`.
pub fn fill(canvas: &mut Canvas, poly: &[(f32, f32)], c: Pixel, alpha: f32) {
    if poly.len() < 3 {
        return;
    }
    let (lo, hi) = poly.iter().fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), p| (a.min(p.1), b.max(p.1)));
    if !(lo.is_finite() && hi.is_finite()) {
        return;
    }
    let (first, last) = (lo.floor().max(0.0) as usize, (hi.ceil().max(0.0) as usize).min(canvas.height));
    let mut xs: Vec<f32> = Vec::with_capacity(8);
    for y in first..last {
        let yc = y as f32 + 0.5;
        xs.clear();
        let mut j = poly.len() - 1;
        for i in 0..poly.len() {
            let ((xi, yi), (xj, yj)) = (poly[i], poly[j]);
            if (yi > yc) != (yj > yc) {
                xs.push(xi + (yc - yi) / (yj - yi) * (xj - xi));
            }
            j = i;
        }
        xs.sort_by(f32::total_cmp);
        for pair in xs.chunks_exact(2) {
            canvas.row_span(y, pair[0], pair[1], c, alpha);
        }
    }
}

pub fn paint(canvas: &mut Canvas, p: &Polygons, cell: &Cell) {
    let ink = cell.palette.ink(p.ink);
    let (lo, hi) = p.value_range();
    let span = (hi - lo).max(f32::MIN_POSITIVE);
    for (k, poly) in p.polygons.iter().enumerate() {
        let px: Vec<(f32, f32)> = poly.iter().map(|&q| cell.t.to_px(q)).collect();
        let c = p.values.get(k).map_or(ink, |&v| cell.palette.heat((v - lo) / span));
        fill(canvas, &px, c, p.alpha);
        if p.outline {
            let mut ring = px.clone();
            ring.push(px[0]);
            line::polyline(canvas, &ring, ink, 1.0, cell.scale);
        }
    }
}
