//! Intervals and events the user marks (behaviour bouts, artifacts, trial epochs): added with a
//! double-click, moved by their edges, removed with Delete. The track is data; the panel edits
//! it and tells the app ([`super::TimePanelEvent::EventsEdited`]), which saves it.

pub mod draw;
pub mod track;

pub use draw::{EventsJob, draw};
pub use track::{Edge, EventTrack, Interval};
