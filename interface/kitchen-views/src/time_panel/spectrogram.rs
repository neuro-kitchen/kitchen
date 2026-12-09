//! Power over frequency and time, on the palette's heat map (dB when asked).

use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use kitchen_time::TimeRange;

use super::lane::{LaneFrame, LaneRequest, blank, column_of};

/// Power in columns over a time range: `columns × bins`, column by column, bin 0 the lowest
/// frequency.
#[derive(Debug, Clone, PartialEq)]
pub struct Spectrum {
    pub time: TimeRange,
    pub columns: usize,
    pub bins: usize,
    pub values: Vec<f32>,
    pub complete: bool,
}

/// What a spectrogram lane reads (an app computes it: on the GPU, from a stored result).
pub trait SpectrogramSource: Send + Sync {
    fn span(&self) -> TimeRange;
    /// The frequencies of the lowest and highest bin (Hz).
    fn frequencies(&self) -> (f32, f32);
    /// About `columns` columns over `range`; `None` when it cannot answer or was cancelled.
    fn spectrum(&self, range: TimeRange, columns: usize, cancel: &AtomicBool) -> Option<Spectrum>;
}

#[derive(Clone)]
pub struct SpectrogramLane {
    pub source: Arc<dyn SpectrogramSource>,
    /// 10·log10 of the power.
    pub db: bool,
    /// The values at the ends of the colour map (`None`: the 2nd and 98th percentile seen).
    pub range: Option<(f32, f32)>,
}

impl SpectrogramLane {
    pub fn new(source: Arc<dyn SpectrogramSource>) -> Self {
        Self { source, db: true, range: None }
    }
}

pub fn draw(lane: &SpectrogramLane, req: &LaneRequest, cancel: &AtomicBool) -> Option<LaneFrame> {
    let mut frame = blank(req);
    let Some(seen) = lane.source.span().intersect(&req.range) else {
        return Some(LaneFrame { frame, scale: 0.0, complete: true });
    };
    let (x0, x1) = (
        column_of(seen.start, req.range, req.width).max(0.0) as usize,
        (column_of(seen.end, req.range, req.width) as usize).min(req.width as usize),
    );
    if x1 <= x0 {
        return Some(LaneFrame { frame, scale: 0.0, complete: true });
    }
    let s = lane.source.spectrum(seen, x1 - x0, cancel)?;
    if s.columns == 0 || s.bins == 0 || s.values.len() < s.columns * s.bins {
        return Some(LaneFrame { frame, scale: 0.0, complete: s.complete });
    }
    let v: Vec<f32> =
        if lane.db { s.values.iter().map(|&p| 10.0 * p.max(1e-20).log10()).collect() } else { s.values.clone() };
    let (lo, hi) = lane.range.unwrap_or_else(|| {
        let mut sorted: Vec<f32> = v.iter().copied().filter(|x| x.is_finite()).collect();
        sorted.sort_by(f32::total_cmp);
        let q = |p: f32| sorted.get(((sorted.len().max(1) - 1) as f32 * p) as usize).copied().unwrap_or(0.0);
        (q(0.02), q(0.98))
    });
    let span = (hi - lo).max(f32::MIN_POSITIVE);
    let mut canvas = frame.canvas();
    let h = canvas.height;
    for x in x0..x1 {
        let col = ((x - x0) * s.columns / (x1 - x0)).min(s.columns - 1);
        for y in 0..h {
            let bin = ((h - 1 - y) * s.bins / h).min(s.bins - 1);
            let value = v[col * s.bins + bin];
            if value.is_finite() {
                canvas.set(x, y, req.palette.heat((value - lo) / span));
            }
        }
    }
    Some(LaneFrame { frame, scale: 0.0, complete: s.complete })
}
