//! Time for the neuro-kitchen views: plain data, nothing drawn, no I/O.
//!
//! A workspace has one reference timeline (seconds) and one clock on it (kitchen-views' `Clock`:
//! a cursor and a visible range). Each source counts time its own way: a [`TimeIndex`] (a rate
//! and a start, or timestamps) says when each of its items was taken on its own clock, and an
//! [`Alignment`] maps that clock onto the reference ([`AlignedIndex`] combines the two). A view
//! states what part of time it shows with a [`TimeBinding`]; [`TimeBinding::query`] turns the
//! clock's state into the [`TimeQuery`] the scene answers. A plot without time is the same plot
//! with [`TimeMode::Static`].
//!
//! - [`timeline`]: [`Timeline`], [`TimeRange`].
//! - [`index`]: [`TimeIndex`].
//! - [`alignment`]: [`Alignment`] and [`alignment::fit`] from sync pulses.
//! - [`aligned`]: [`AlignedIndex`].
//! - [`frames`]: [`FrameTimes`] of a video, dropped frames.
//! - [`binding`]: [`TimeBinding`], [`TimeMode`], [`ClockState`], [`TimeQuery`].
//! - [`wall`]: wall-clock time as files record it (UTC, RFC 3339), also in a browser.

pub mod aligned;
pub mod alignment;
pub mod binding;
pub mod frames;
pub mod index;
pub mod timeline;
pub mod wall;

pub use aligned::AlignedIndex;
pub use alignment::{Alignment, SyncError};
pub use binding::{ClockState, TimeBinding, TimeMode, TimeQuery};
pub use frames::FrameTimes;
pub use index::TimeIndex;
pub use timeline::{TimeRange, Timeline, TimelineKind};
