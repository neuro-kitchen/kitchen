//! A track timeline: what happened over a run, one row per source, under a time axis (a live
//! session's devices and its runs, marks, revisions and epochs; a video beside a recording).
//!
//! - **Model** ([`Tracks`]): groups (a device, the session) of lanes (its streams), each lane a
//!   list of [`Mark`]s (a run as a segment, a revision as a diamond, a note as a flag, an epoch
//!   as a labelled span, frames as ticks). A folded group draws all its lanes on its one row.
//! - **View** ([`TrackTimeline`]): a header that collapses the whole timeline to one line, the
//!   clock it reads in, the axis, the rows; the window being shown as a bracket, now as a head.
//!   Clicks come back as [`TracksEvent`]s; the app owns the data and what happens next.

mod model;
mod view;

pub use model::{Folds, Mark, MarkShape, Row, TrackGroup, TrackLane, Tracks, axis_ticks, frac, rows};
pub use view::{TRACK_LABEL_W, TRACK_ROW_H, TrackTimeline, TracksEvent};
