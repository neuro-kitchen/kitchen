//! A grid of charts into an image, for a visible range.

use super::frame::Frame;
use super::marks::{self, Cell};
use super::palette::Palette;
use crate::model::ChartGrid;
use crate::scale::{CELL_GAP, GridView as _, Range2, Transform, cell_rects, ticks};

/// The grid's cells in an image of `w × h` px for `view` (the plot areas only: the axes are
/// text); `scale` physical px per logical px.
pub fn draw(grid: &ChartGrid, view: &Range2, w: u32, h: u32, palette: &Palette, scale: f32) -> Frame {
    let mut frame = Frame::new(w.max(1), h.max(1));
    let mut canvas = frame.canvas();
    canvas.fill(palette.background);
    let rects = cell_rects(grid, w as f32, h as f32, CELL_GAP * scale);
    for (i, (chart, rect)) in grid.cells.iter().zip(rects).enumerate() {
        let t = Transform::new(rect, view.x, grid.cell_y(i, view));
        // Frame (grids only) and grid lines at the ticks
        if grid.cells.len() > 1 {
            canvas.rect(rect.x, rect.y, rect.x + rect.w, rect.y + rect.h, palette.grid, 0.25);
        }
        for v in ticks(view.x, 6) {
            let x = t.px(v);
            if x >= rect.x && x < rect.x + rect.w {
                canvas.vline_alpha(x as usize, rect.y as usize, (rect.y + rect.h) as usize, palette.grid, 0.6);
            }
        }
        for v in ticks(t.y, 4) {
            let y = t.py(v);
            if y >= rect.y && y < rect.y + rect.h {
                canvas.rect(rect.x, y, rect.x + rect.w, y + 1.0, palette.grid, 0.6);
            }
        }
        let cell = Cell { t, scale, palette };
        for layer in &chart.layers {
            marks::paint(&mut canvas, layer, &cell);
        }
    }
    frame
}
