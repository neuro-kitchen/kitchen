//! Points as small squares, blended so dense clouds show their density.

use super::Cell;
use crate::model::layer::Points;
use crate::raster::Canvas;

pub fn paint(canvas: &mut Canvas, p: &Points, cell: &Cell) {
    let c = cell.palette.ink(p.ink);
    let r = p.radius * cell.scale;
    for &point in &p.points {
        let (x, y) = cell.t.to_px(point);
        if cell.t.inside((x, y)) {
            canvas.square(x, y, r, c, p.alpha);
        }
    }
}
