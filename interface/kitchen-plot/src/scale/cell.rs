//! A grid's cells: where each is drawn, the range the grid covers, the y range a cell shows.

use super::range::Range2;
use crate::model::{ChartGrid, Layer};

/// Gap between the cells of a grid (logical px).
pub const CELL_GAP: f32 = 6.;

/// A rectangle in pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn contains(&self, (px, py): (f32, f32)) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

/// The cells of `grid` in an image of `w × h` px, `gap` px apart.
pub fn cell_rects(grid: &ChartGrid, w: f32, h: f32, gap: f32) -> Vec<Rect> {
    let (cols, rows) = (grid.cols.max(1), grid.rows());
    let (cw, ch) = ((w - gap * (cols - 1) as f32) / cols as f32, (h - gap * (rows - 1) as f32) / rows as f32);
    (0..grid.cells.len())
        .map(|i| Rect { x: (i % cols) as f32 * (cw + gap), y: (i / cols) as f32 * (ch + gap), w: cw, h: ch })
        .collect()
}

/// How a grid is viewed: its full range, and the y range of a cell for a visible range.
pub trait GridView {
    fn full(&self) -> Range2;
    fn cell_y(&self, i: usize, view: &Range2) -> (f32, f32);
}

impl GridView for ChartGrid {
    /// Everything the data covers.
    fn full(&self) -> Range2 {
        let mut r = Range2 { x: (f32::INFINITY, f32::NEG_INFINITY), y: (f32::INFINITY, f32::NEG_INFINITY) };
        for c in &self.cells {
            r.x = (r.x.0.min(c.x.0), r.x.1.max(c.x.1));
            r.y = (r.y.0.min(c.y.0), r.y.1.max(c.y.1));
        }
        if !(r.x.0 < r.x.1) {
            r.x = (0.0, 1.0);
        }
        if !(r.y.0 < r.y.1) {
            r.y = (0.0, 1.0);
        }
        r
    }

    /// The y range cell `i` shows in `view`: its own fit (from 0 to the tallest visible bar),
    /// or the view's.
    fn cell_y(&self, i: usize, view: &Range2) -> (f32, f32) {
        let c = &self.cells[i];
        if !c.y_fit {
            return view.y;
        }
        let top = c
            .layers
            .iter()
            .filter_map(|l| match l {
                Layer::Bars(b) => Some(b.top_within(view.x)),
                _ => None,
            })
            .fold(0.0f32, f32::max);
        (0.0, (top * 1.1).max(1.0))
    }
}
