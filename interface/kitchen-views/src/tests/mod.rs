//! The crate's tests of what needs no window: one binary (the library's), a file per area.

mod blueprint;
mod events;
mod masks;
mod trace;
mod video;
#[cfg(feature = "h264")]
mod video_live;
