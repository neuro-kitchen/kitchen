//! Line segments (whiskers, error bars, medians, raster ticks).

use super::{Cell, line};
use crate::model::layer::Rules;
use crate::raster::Canvas;

pub fn paint(canvas: &mut Canvas, r: &Rules, cell: &Cell) {
    let c = cell.palette.ink(r.ink);
    for [a, b] in &r.segments {
        line::segment(canvas, cell.t.to_px(*a), cell.t.to_px(*b), c, r.alpha, r.width * cell.scale);
    }
}
