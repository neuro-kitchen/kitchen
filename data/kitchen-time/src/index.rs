//! When each item of a source was taken, on the source's own clock: a sample of a recording, a
//! frame of a video, a row of a table. Stored as NWB stores it: a constant rate and the time of
//! the first item, or one timestamp per item.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::ops::Range;

use crate::frames::FrameTimes;
use crate::timeline::TimeRange;

/// Each item's time on its source's clock.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum TimeIndex {
    /// `len` items at `rate` per second, the first at `start` seconds.
    Rate { rate: f64, start: f64, len: usize },
    /// One time per item, increasing.
    Timestamps { times: Vec<f64> },
}

/// A fraction of an item: times computed as `i / rate` land within this of a whole index.
const SNAP: f64 = 1e-9;

impl TimeIndex {
    /// `len` items at a constant rate; none for a rate that is not finite and positive.
    pub fn rate(rate: f64, start: f64, len: usize) -> Option<Self> {
        (rate.is_finite() && rate > 0.0 && start.is_finite()).then_some(Self::Rate { rate, start, len })
    }

    /// One time per item (not finite ones dropped, sorted when they are not).
    pub fn timestamps(mut times: Vec<f64>) -> Self {
        times.retain(|t| t.is_finite());
        times.sort_by(f64::total_cmp);
        Self::Timestamps { times }
    }

    pub fn len(&self) -> usize {
        match self {
            Self::Rate { len, .. } => *len,
            Self::Timestamps { times } => times.len(),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Item `i`'s time.
    pub fn time_of(&self, i: usize) -> Option<f64> {
        match self {
            Self::Rate { rate, start, len } => (i < *len).then(|| start + i as f64 / rate),
            Self::Timestamps { times } => times.get(i).copied(),
        }
    }

    /// The item shown at `t`: the last taken at or before it (the first before the source
    /// starts, the last after it ends); none when empty.
    pub fn index_at(&self, t: f64) -> Option<usize> {
        let n = self.len();
        if n == 0 {
            return None;
        }
        let i = match self {
            Self::Rate { rate, start, .. } => {
                let x = ((t - start) * rate + SNAP).floor();
                if x.is_nan() { 0 } else { x.clamp(0.0, (n - 1) as f64) as usize }
            }
            Self::Timestamps { times } => times.partition_point(|&x| x <= t).saturating_sub(1),
        };
        Some(i)
    }

    /// The items whose time is in `range` (closed), as index bounds.
    pub fn range(&self, range: TimeRange) -> Range<usize> {
        let n = self.len();
        match self {
            Self::Rate { rate, start, .. } => {
                let first = ((range.start - start) * rate - SNAP).ceil();
                let past = ((range.end - start) * rate + SNAP).floor() + 1.0;
                let bound = |x: f64| if x.is_nan() { 0 } else { x.clamp(0.0, n as f64) as usize };
                let (a, b) = (bound(first), bound(past));
                a..b.max(a)
            }
            Self::Timestamps { times } => {
                let a = times.partition_point(|&x| x < range.start);
                let b = times.partition_point(|&x| x <= range.end);
                a..b.max(a)
            }
        }
    }

    /// The first and last items' times.
    pub fn span(&self) -> Option<TimeRange> {
        let n = self.len();
        (n > 0).then(|| TimeRange::new(self.time_of(0).unwrap_or(0.0), self.time_of(n - 1).unwrap_or(0.0)))
    }

    /// Items per second: the rate, or one over the median interval of the timestamps.
    pub fn nominal_rate(&self) -> Option<f64> {
        match self {
            Self::Rate { rate, .. } => Some(*rate),
            Self::Timestamps { times } => FrameTimes::from_times(times.clone()).rate(),
        }
    }
}

impl From<FrameTimes> for TimeIndex {
    fn from(frames: FrameTimes) -> Self {
        Self::Timestamps { times: frames.into_times() }
    }
}
