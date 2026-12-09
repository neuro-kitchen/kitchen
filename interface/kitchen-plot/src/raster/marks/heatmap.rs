//! A grid of values: each pixel of the cell takes its bin's colour (nearest, no smoothing).

use super::Cell;
use crate::model::layer::Heatmap;
use crate::raster::Canvas;

pub fn paint(canvas: &mut Canvas, h: &Heatmap, cell: &Cell) {
    if h.cols == 0 || h.rows == 0 || h.values.len() < h.cols * h.rows {
        return;
    }
    let (lo, hi) = h.value_range();
    let span = (hi - lo).max(f32::MIN_POSITIVE);
    let r = cell.t.rect;
    // Pixels the grid covers, clipped to the cell
    let (x0, x1) = (cell.t.px(h.x.0).max(r.x), cell.t.px(h.x.1).min(r.x + r.w));
    let (y0, y1) = (cell.t.py(h.y.1).max(r.y), cell.t.py(h.y.0).min(r.y + r.h));
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let (xa, xb) = (x0.floor().max(0.0) as usize, (x1.ceil() as usize).min(canvas.width));
    let (ya, yb) = (y0.floor().max(0.0) as usize, (y1.ceil() as usize).min(canvas.height));
    let (bw, bh) = ((h.x.1 - h.x.0) / h.cols as f32, (h.y.1 - h.y.0) / h.rows as f32);
    let table = cell.palette.heat_table();
    for py in ya..yb {
        let (_, dy) = cell.t.to_data((0.0, py as f32 + 0.5));
        let row = ((dy - h.y.0) / bh).floor();
        if row < 0.0 || row >= h.rows as f32 {
            continue;
        }
        for px in xa..xb {
            let (dx, _) = cell.t.to_data((px as f32 + 0.5, 0.0));
            let col = ((dx - h.x.0) / bw).floor();
            if col < 0.0 || col >= h.cols as f32 {
                continue;
            }
            let v = h.values[row as usize * h.cols + col as usize];
            if v.is_finite() {
                canvas.set(px, py, table[(((v - lo) / span).clamp(0.0, 1.0) * 255.0) as usize]);
            }
        }
    }
}
