//! The rows of a time-sorted column a chart shows for its binding and the clock.

use std::ops::Range;

use kitchen_time::{ClockState, TimeBinding, TimeQuery, TimeRange};

/// The time range a binding shows now (`None`: all of time).
pub fn range_of(binding: &TimeBinding, clock: &ClockState) -> Option<TimeRange> {
    match binding.query(clock) {
        TimeQuery::All => None,
        TimeQuery::LatestAt { t } => Some(TimeRange::new(f64::NEG_INFINITY, t)),
        TimeQuery::Range { range } => Some(range),
    }
}

/// The rows of ascending `times` within `range` (closed).
pub fn rows_in(times: &[f64], range: TimeRange) -> Range<usize> {
    let a = times.partition_point(|&t| t < range.start);
    let b = times.partition_point(|&t| t <= range.end);
    a..b.max(a)
}

/// The rows of ascending `times` a chart bound by `binding` shows at `clock`: all of them, a
/// window, the visible range, everything up to the cursor, or the one at it.
pub fn visible_rows(times: &[f64], binding: &TimeBinding, clock: &ClockState) -> Range<usize> {
    match binding.query(clock) {
        TimeQuery::All => 0..times.len(),
        TimeQuery::Range { range } => rows_in(times, range),
        TimeQuery::LatestAt { t } => {
            let b = times.partition_point(|&x| x <= t);
            b.saturating_sub(1)..b
        }
    }
}
