//! Views the neuro-kitchen apps share, and what views share between them.
//!
//! - [`container`]: the dock every workspace's views live in (tabs dragged into splits, the
//!   "Add view or container" dialog). Moved from kitchen-shell, which re-exports it.
//! - [`clock`]: one time cursor per workspace that every view follows and any view moves;
//!   playback, frame steps, and the playback keys (`[playback]`).
//! - [`sync`]: clocks aligned by sync pulses (drift and offset fitted, lost pulses tolerated);
//!   kitchen-time's `alignment`, re-exported.
//! - [`video`]: video frames by index with their timestamps (image sequences, MP4 with H.264 in
//!   Rust, anything else through ffmpeg as a process), dropped frames found, a frame cache.
//! - [`video_view`]: the video at the clock's moment, an app's overlays over it, frame and times
//!   under it, the playback keys over it.
//! - [`selection`]: one selection per workspace every view follows and any view changes.
//! - [`time_panel`]: lanes over one time axis (traces, rasters, spectrograms, editable events),
//!   the clock's cursor across them, its visible window what they show.
//! - [`plot_view`]: a kitchen-plot chart bound to the clock and the selection.
//! - [`frame_view`]: a video or image stack with keypoints, ROIs and masks over it.
//! - [`blueprint`]: the views of a workspace as data, saved and opened again.
//!
//! A view moves here when a second app needs it, not before: lucem's image planes stay in lucem,
//! behind the same clock and selection.

// GPUI's derive macros name `gpui`; through the kit, that is gpui-kit
extern crate gpui_kit as gpui;

pub mod blueprint;
pub mod clock;
pub mod container;
pub mod frame_view;
/// The last seconds of a live signal for drawing (min/max blocks).
pub mod live_ring;
pub mod plot_view;
pub mod selection;
pub mod tab_menu;
pub mod time_panel;
pub mod video;
pub mod video_view;

#[cfg(test)]
mod tests;

pub use kitchen_time::alignment as sync;

pub use blueprint::{Blueprint, ViewKind, ViewSpec};
pub use clock::{Clock, ClockEvent};
pub use container::{AddViewDialog, Arrangement, DialogEvent, ViewOption};
pub use frame_view::FrameView;
pub use plot_view::{PlotEvent, PlotView};
pub use selection::{SelectionChanged, SelectionModel};
pub use sync::Alignment;
pub use tab_menu::{KindGroup, close_button, kind_menu};
pub use time_panel::{TimePanel, TimePanelEvent};
#[cfg(feature = "h264")]
pub use video_view::LiveVideoView;
pub use video_view::{Quality, VideoView};
