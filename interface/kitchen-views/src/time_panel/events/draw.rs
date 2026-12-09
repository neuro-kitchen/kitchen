//! Drawing a track: intervals as bands with edges, events as lines, the selected one bright.

use kitchen_plot::raster::Frame;
use kitchen_time::TimeRange;

use super::track::{EventTrack, Interval};
use crate::time_panel::lane::{LaneRequest, blank, column_of};

/// The intervals in view, copied for the work thread.
pub struct EventsJob {
    pub intervals: Vec<(Interval, bool)>,
}

impl EventTrack {
    pub fn job(&self, range: TimeRange) -> EventsJob {
        EventsJob {
            intervals: self
                .within(range.start, range.end)
                .map(|(i, iv)| (iv.clone(), self.selected == Some(i)))
                .collect(),
        }
    }
}

pub fn draw(job: &EventsJob, req: &LaneRequest) -> Frame {
    let mut frame = blank(req);
    let mut canvas = frame.canvas();
    let h = canvas.height as f32;
    for (iv, selected) in &job.intervals {
        let (a, b) = (column_of(iv.start, req.range, req.width), column_of(iv.end, req.range, req.width));
        let color = if *selected { req.palette.playhead } else { req.palette.marker };
        if b - a >= 1.0 {
            canvas.rect(a, 2.0, b, h - 2.0, color, if *selected { 0.45 } else { 0.25 });
        }
        let w = req.scale.max(1.0) * if *selected { 2.0 } else { 1.0 };
        canvas.rect(a, 0.0, a + w, h, color, 1.0);
        if b - a >= 1.0 {
            canvas.rect(b - w, 0.0, b, h, color, 1.0);
        }
    }
    frame
}
