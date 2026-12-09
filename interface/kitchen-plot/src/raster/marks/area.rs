//! A band between two curves, filled.

use super::{Cell, polygon};
use crate::model::layer::Area;
use crate::raster::Canvas;

pub fn paint(canvas: &mut Canvas, a: &Area, cell: &Cell) {
    let outline: Vec<(f32, f32)> = a.outline().into_iter().map(|p| cell.t.to_px(p)).collect();
    polygon::fill(canvas, &outline, cell.palette.ink(a.ink), a.alpha);
}
