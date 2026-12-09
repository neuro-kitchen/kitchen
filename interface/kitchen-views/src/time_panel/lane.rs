//! A lane of the time panel: what it draws, and a snapshot of it sent to a work thread.

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use kitchen_plot::{Frame, Palette};
use kitchen_scene::Selection;
use kitchen_time::TimeRange;

use super::events::{EventTrack, EventsJob};
use super::raster::RasterLane;
use super::spectrogram::SpectrogramLane;
use super::trace::TraceLane;

/// What a lane shows.
#[derive(Clone)]
pub enum Lane {
    /// Channels of a signal over time (traces, or a heat map of every channel).
    Trace(TraceLane),
    /// Event times, one row per instance.
    Raster(RasterLane),
    /// Power over frequency and time.
    Spectrogram(SpectrogramLane),
    /// Intervals and events the user adds, moves and removes.
    Events(EventTrack),
}

/// One frame of a lane to draw.
#[derive(Clone)]
pub struct LaneRequest {
    pub range: TimeRange,
    /// Physical pixels.
    pub width: u32,
    pub height: u32,
    /// Physical px per logical px.
    pub scale: f32,
    pub palette: Palette,
    pub selection: Arc<Selection>,
    /// The trace lane's amplitude scale of its last frame (kept while the data fits it).
    pub scale_hint: f32,
}

/// What a draw gives back.
pub struct LaneFrame {
    pub frame: Frame,
    /// The amplitude scale used (trace lanes).
    pub scale: f32,
    /// Whether everything was known (a pyramid still building: draw again on progress).
    pub complete: bool,
}

/// A lane's data as the work thread needs it.
pub enum LaneJob {
    Trace(TraceLane),
    Raster(RasterLane),
    Spectrogram(SpectrogramLane),
    Events(EventsJob),
}

impl Lane {
    /// What the work thread draws from (events: the intervals in view, copied).
    pub fn job(&self, range: TimeRange) -> LaneJob {
        match self {
            Lane::Trace(t) => LaneJob::Trace(t.clone()),
            Lane::Raster(r) => LaneJob::Raster(r.clone()),
            Lane::Spectrogram(s) => LaneJob::Spectrogram(s.clone()),
            Lane::Events(e) => LaneJob::Events(e.job(range)),
        }
    }

    /// Rows the lane's label column names (fraction of the lane from the top, name).
    pub fn row_labels(&self) -> Vec<(f32, String)> {
        let at = |i: usize, n: usize| (i as f32 + 0.5) / n.max(1) as f32;
        match self {
            Lane::Trace(t) if t.mode == super::trace::TraceMode::Traces => {
                let n = t.channels.len();
                t.channels.iter().enumerate().map(|(i, &c)| (at(i, n), t.source.channel_name(c))).collect()
            }
            Lane::Raster(r) => {
                let n = r.rows.len();
                r.rows.iter().enumerate().map(|(i, row)| (at(i, n), row.name.clone())).collect()
            }
            _ => Vec::new(),
        }
    }

    /// Its default height (logical px).
    pub fn default_height(&self) -> f32 {
        match self {
            Lane::Trace(t) => (t.channels.len() as f32 * 28.0).clamp(80.0, 420.0),
            Lane::Raster(r) => (r.rows.len() as f32 * 12.0).clamp(48.0, 240.0),
            Lane::Spectrogram(_) => 120.0,
            Lane::Events(_) => 40.0,
        }
    }
}

impl LaneJob {
    /// Draws the lane; `None` when cancelled (a newer frame replaced it).
    pub fn draw(&self, req: &LaneRequest, cancel: &AtomicBool) -> Option<LaneFrame> {
        match self {
            LaneJob::Trace(t) => super::trace::draw(t, req, cancel),
            LaneJob::Raster(r) => Some(LaneFrame { frame: super::raster::draw(r, req), scale: 0.0, complete: true }),
            LaneJob::Spectrogram(s) => super::spectrogram::draw(s, req, cancel),
            LaneJob::Events(e) => Some(LaneFrame { frame: super::events::draw(e, req), scale: 0.0, complete: true }),
        }
    }
}

/// The pixel column of time `t` in `width` columns over `range`.
pub fn column_of(t: f64, range: TimeRange, width: u32) -> f32 {
    ((t - range.start) / (range.end - range.start).max(1e-12) * width as f64) as f32
}

/// A new frame filled with the background.
pub fn blank(req: &LaneRequest) -> Frame {
    let mut f = Frame::new(req.width.max(1), req.height.max(1));
    f.canvas().fill(req.palette.background);
    f
}
