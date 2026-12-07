//! One painter per layer kind.

pub mod area;
pub mod bars;
pub mod heatmap;
pub mod line;
pub mod marker;
pub mod points;
pub mod polygon;
pub mod rules;

use super::canvas::Canvas;
use super::palette::Palette;
use crate::model::Layer;
use crate::scale::Transform;

/// Where and how a cell is drawn.
pub struct Cell<'a> {
    pub t: Transform,
    /// Physical px per logical px.
    pub scale: f32,
    pub palette: &'a Palette,
}

/// Paints `layer` into its cell.
pub fn paint(canvas: &mut Canvas, layer: &Layer, cell: &Cell) {
    match layer {
        Layer::Lines(l) => line::paint(canvas, l, cell),
        Layer::Points(p) => points::paint(canvas, p, cell),
        Layer::Bars(b) => bars::paint(canvas, b, cell),
        Layer::Marker(m) => marker::paint(canvas, m, cell),
        Layer::Heatmap(h) => heatmap::paint(canvas, h, cell),
        Layer::Area(a) => area::paint(canvas, a, cell),
        Layer::Polygons(p) => polygon::paint(canvas, p, cell),
        Layer::Rules(r) => rules::paint(canvas, r, cell),
    }
}
