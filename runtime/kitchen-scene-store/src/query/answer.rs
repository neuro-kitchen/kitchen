//! What the store answers. Times are seconds on the reference timeline.

use std::ops::Range;
use std::sync::Arc;

use kitchen_dataframe::Table;
use kitchen_time::TimeRange;

/// The answer to a [`kitchen_scene::SceneQuery`].
#[derive(Clone, Debug)]
pub enum Answer {
    /// A series at a resolution: `[min, max]` per column and channel.
    Envelope(Envelope),
    /// A series at full resolution (or one sample: latest at a time).
    Samples(Samples),
    /// Rows of a table in the time asked for (events, keypoints, intervals).
    Rows(Rows),
    /// Frames of a video or a stack in the time asked for (a decoder draws them).
    Frames(Frames),
    /// Nothing there: the time asked for is outside the entity, or it is empty.
    Nothing,
}

/// A min/max envelope of `channels` over `columns` columns.
#[derive(Clone, Debug, PartialEq)]
pub struct Envelope {
    pub channels: Vec<usize>,
    pub columns: usize,
    /// The samples it covers, and their reference times.
    pub samples: Range<u64>,
    pub time: TimeRange,
    /// `channels.len() × columns`, row by row; NaN where nothing is known yet.
    pub values: Vec<[f32; 2]>,
    /// Whether every column is known (otherwise a pyramid is still building: ask again).
    pub complete: bool,
}

/// Samples of `channels`, channel-major.
#[derive(Clone, Debug, PartialEq)]
pub struct Samples {
    pub channels: Vec<usize>,
    pub samples: Range<u64>,
    pub time: TimeRange,
    pub values: Vec<f32>,
}

/// Rows of a table, with each row's reference time when it has one.
#[derive(Clone, Debug)]
pub struct Rows {
    pub table: Arc<Table>,
    /// The rows answered, in order.
    pub rows: Vec<usize>,
    /// Each answered row's reference time (empty when the entity is not in time).
    pub times: Vec<f64>,
}

/// Frames of a video or a stack, with their reference times.
#[derive(Clone, Debug, PartialEq)]
pub struct Frames {
    pub frames: Range<usize>,
    pub times: Vec<f64>,
}
