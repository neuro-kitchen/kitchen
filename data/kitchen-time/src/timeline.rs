//! Timelines and ranges on them.
//!
//! Times are `f64`: seconds on a [`TimelineKind::Seconds`] timeline, whole numbers (frame or
//! trial numbers, exact up to 2^53) on a [`TimelineKind::Sequence`] one.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// What a timeline counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum TimelineKind {
    /// Seconds of a clock.
    Seconds,
    /// Steps: frame numbers, trial numbers.
    Sequence,
}

/// A named axis that data is placed on.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Timeline {
    pub name: String,
    pub kind: TimelineKind,
}

impl Timeline {
    /// The name of a workspace's reference timeline.
    pub const REFERENCE: &'static str = "time";

    /// The reference timeline: seconds, named [`Self::REFERENCE`].
    pub fn reference() -> Self {
        Self::seconds(Self::REFERENCE)
    }

    pub fn seconds(name: impl Into<String>) -> Self {
        Self { name: name.into(), kind: TimelineKind::Seconds }
    }

    pub fn sequence(name: impl Into<String>) -> Self {
        Self { name: name.into(), kind: TimelineKind::Sequence }
    }
}

/// A closed interval `[start, end]` on a timeline. Either end may be infinite (everything up to
/// the cursor is `[-∞, cursor]`).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TimeRange {
    pub start: f64,
    pub end: f64,
}

impl TimeRange {
    /// The range between two times, in either order.
    pub fn new(a: f64, b: f64) -> Self {
        if a <= b { Self { start: a, end: b } } else { Self { start: b, end: a } }
    }

    /// Everything.
    pub fn all() -> Self {
        Self { start: f64::NEG_INFINITY, end: f64::INFINITY }
    }

    /// One moment.
    pub fn at(t: f64) -> Self {
        Self { start: t, end: t }
    }

    pub fn len(&self) -> f64 {
        self.end - self.start
    }

    pub fn contains(&self, t: f64) -> bool {
        self.start <= t && t <= self.end
    }

    /// The part both ranges cover, if any.
    pub fn intersect(&self, other: &TimeRange) -> Option<TimeRange> {
        let (start, end) = (self.start.max(other.start), self.end.min(other.end));
        (start <= end).then_some(TimeRange { start, end })
    }

    /// The range moved by `dt`.
    pub fn shifted(&self, dt: f64) -> TimeRange {
        TimeRange { start: self.start + dt, end: self.end + dt }
    }

    /// `t` moved into the range.
    pub fn clamp(&self, t: f64) -> f64 {
        t.max(self.start).min(self.end)
    }
}
