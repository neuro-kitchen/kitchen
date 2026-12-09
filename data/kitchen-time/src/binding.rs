//! What part of time a view shows. Every plot has a binding; a plot "without time" is bound
//! [`TimeMode::Static`]. The clock's state turns a binding into a [`TimeQuery`] for the scene,
//! and says when the view has to ask again (only when what it depends on moved).

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::timeline::{TimeRange, Timeline};

/// How a view follows the clock.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum TimeMode {
    /// Everything, whatever the clock says (a histogram of a whole session).
    Static,
    /// The latest item at the cursor (a video frame, keypoints now).
    AtCursor,
    /// A window around the cursor, `before` and `after` it in seconds (the last two seconds of
    /// spikes, a trail of keypoints).
    Window { before: f64, after: f64 },
    /// The clock's visible range (traces, a raster).
    Visible,
    /// Everything up to the cursor (a trajectory drawn as it grows).
    Accumulate,
}

/// The view's timeline and how it follows the clock on it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct TimeBinding {
    pub timeline: String,
    pub mode: TimeMode,
}

/// What the clock says now: its cursor and visible range, on the reference timeline.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct ClockState {
    pub cursor: f64,
    pub visible: TimeRange,
}

/// What a view asks the scene for.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "query", rename_all = "snake_case")]
pub enum TimeQuery {
    /// Every item.
    All,
    /// The latest item at or before a time.
    LatestAt { t: f64 },
    /// The items within a range.
    Range { range: TimeRange },
}

impl Default for TimeBinding {
    fn default() -> Self {
        Self::fixed()
    }
}

impl TimeBinding {
    /// Not following time, on the reference timeline.
    pub fn fixed() -> Self {
        Self::on_reference(TimeMode::Static)
    }

    /// A mode on the reference timeline.
    pub fn on_reference(mode: TimeMode) -> Self {
        Self { timeline: Timeline::REFERENCE.into(), mode }
    }

    /// The query for the clock's state.
    pub fn query(&self, clock: &ClockState) -> TimeQuery {
        match self.mode {
            TimeMode::Static => TimeQuery::All,
            TimeMode::AtCursor => TimeQuery::LatestAt { t: clock.cursor },
            TimeMode::Window { before, after } => {
                TimeQuery::Range { range: TimeRange::new(clock.cursor - before.abs(), clock.cursor + after.abs()) }
            }
            TimeMode::Visible => TimeQuery::Range { range: clock.visible },
            TimeMode::Accumulate => {
                TimeQuery::Range { range: TimeRange { start: f64::NEG_INFINITY, end: clock.cursor } }
            }
        }
    }

    /// Whether the view asks again when the clock moves from `before` to `now` (a static view
    /// never does; a visible-range view not on a cursor move alone).
    pub fn needs_update(&self, before: &ClockState, now: &ClockState) -> bool {
        let cursor = before.cursor != now.cursor;
        match self.mode {
            TimeMode::Static => false,
            TimeMode::AtCursor | TimeMode::Window { .. } | TimeMode::Accumulate => cursor,
            TimeMode::Visible => before.visible != now.visible,
        }
    }
}
