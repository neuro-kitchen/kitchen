//! Event times as ticks, one row per instance (a sorting's units), in its colour; with a
//! selection, the selected rows stand out and the rest fade.

use std::sync::Arc;

use kitchen_plot::Ink;
use kitchen_plot::raster::Frame;
use kitchen_scene::{EntityId, InstanceKey};

use super::lane::{LaneRequest, blank, column_of};

/// One row: its name, colour, instance and ascending event times (reference seconds).
#[derive(Debug, Clone, PartialEq)]
pub struct RasterRow {
    pub name: String,
    pub ink: Ink,
    pub instance: Option<InstanceKey>,
    pub times: Vec<f64>,
}

/// The rows, and the entity their instances belong to (what a click selects).
#[derive(Debug, Clone)]
pub struct RasterLane {
    pub rows: Arc<Vec<RasterRow>>,
    pub entity: Option<EntityId>,
    /// A tick's width (logical px) and the share of its row it fills.
    pub tick_w: f32,
    pub tick_h: f32,
}

impl RasterLane {
    pub fn new(rows: Vec<RasterRow>, entity: Option<EntityId>) -> Self {
        Self { rows: Arc::new(rows), entity, tick_w: 1.0, tick_h: 0.8 }
    }

    /// The row at fraction `fy` of the lane (from the top).
    pub fn row_at(&self, fy: f32) -> Option<&RasterRow> {
        let n = self.rows.len();
        (n > 0).then(|| &self.rows[((fy.clamp(0.0, 0.999)) * n as f32) as usize])
    }
}

pub fn draw(lane: &RasterLane, req: &LaneRequest) -> Frame {
    let mut frame = blank(req);
    let n = lane.rows.len();
    if n == 0 {
        return frame;
    }
    let selected = lane.entity.map(|e| req.selection.instances_of(e)).unwrap_or_default();
    let mut canvas = frame.canvas();
    let row_h = canvas.height as f32 / n as f32;
    let tick_h = (row_h * lane.tick_h.clamp(0.1, 1.0)).max(1.0);
    let tick_w = (req.scale.max(1.0) * lane.tick_w.clamp(0.5, 16.0)).max(1.0);
    for (i, row) in lane.rows.iter().enumerate() {
        let on = selected.is_empty() || row.instance.is_some_and(|k| selected.contains(&k));
        let alpha = if on { 1.0 } else { 0.25 };
        let color = req.palette.ink(row.ink);
        let top = i as f32 * row_h + (row_h - tick_h) * 0.5;
        let (a, b) =
            (row.times.partition_point(|&t| t < req.range.start), row.times.partition_point(|&t| t <= req.range.end));
        for &t in &row.times[a..b] {
            let x = column_of(t, req.range, req.width);
            canvas.rect(x, top, x + tick_w, top + tick_h, color, alpha);
        }
    }
    frame
}
