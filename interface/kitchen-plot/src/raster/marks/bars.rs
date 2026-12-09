//! Histogram bars from 0 to their count, a hair apart.

use super::Cell;
use crate::model::layer::Bars;
use crate::raster::Canvas;

pub fn paint(canvas: &mut Canvas, b: &Bars, cell: &Cell) {
    let (c, r) = (cell.palette.ink(b.ink), cell.t.rect);
    let floor = cell.t.py(0.0).clamp(r.y, r.y + r.h);
    for (k, &n) in b.counts.iter().enumerate() {
        let (a, z) = b.bin(k);
        let (a, z) = (cell.t.px(a).max(r.x), cell.t.px(z).min(r.x + r.w));
        if z <= a || !(n > 0.0) {
            continue;
        }
        let top = cell.t.py(n).max(r.y);
        canvas.rect(a, top, (z - 0.4 * cell.scale).max(a + 0.5), floor, c, 0.9);
    }
}
