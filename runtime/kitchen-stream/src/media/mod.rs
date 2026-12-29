//! Video as data, with no drawing: what a device needs to send video and a viewer to receive it.
//!
//! - [`mp4_source`] (feature `mp4`): an MP4's H.264 video as a stream of access units (Annex-B,
//!   parameter sets before every keyframe), no decoding or re-encoding.
//! - [`jpegxs`] (feature `jpegxs`): JPEG XS, every frame on its own.
//! - [`vulkan_video`] (feature `vulkan`, not in a browser): what each GPU can encode and decode
//!   through Vulkan Video.
//!
//! Drawing video, and decoding it to show it, is `kitchen-views`' (`video`, `frame_view`).
//! Moved from dsp-kitchen `dspk-stream` (device/{video_source, jpegxs, vulkan_video}.rs,
//! 2026-12-10).

#[cfg(feature = "jpegxs")]
pub mod jpegxs;
#[cfg(feature = "mp4")]
pub mod mp4_source;
#[cfg(all(feature = "vulkan", not(target_family = "wasm")))]
pub mod vulkan_video;

#[cfg(feature = "mp4")]
pub use mp4_source::{AnnexBFrame, Mp4AnnexBSource, VideoStreamMeta, avcc_to_annex_b};

/// What can go wrong reading video.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The file could not be read.
    #[error("{0}")]
    Io(String),
    /// The file is not what was expected (no video track, a box missing).
    #[error("{0}")]
    Invalid(String),
}

pub type Result<T> = std::result::Result<T, Error>;
