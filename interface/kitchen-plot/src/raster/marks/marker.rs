//! A vertical line across the cell in the text colour.

use super::Cell;
use crate::model::layer::Marker;
use crate::raster::Canvas;

pub fn paint(canvas: &mut Canvas, m: &Marker, cell: &Cell) {
    let (x, r) = (cell.t.px(m.x), cell.t.rect);
    if x >= r.x && x < r.x + r.w {
        canvas.vline(x as usize, r.y as usize, (r.y + r.h) as usize, cell.palette.text);
    }
}
