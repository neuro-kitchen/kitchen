//! Video, for research: every frame where it was, at the time it was taken. What matters is not
//! smooth playback but **which frame** is shown at a given moment of the recording, so frames
//! are addressed by index and carry their timestamp ([`FrameTimes`]), dropped frames are found,
//! and the time is mapped onto the reference clock ([`crate::sync::Alignment`]).
//!
//! Sources ([`VideoSource`]), picked by [`open`]:
//! - an image sequence (a folder of PNG, JPEG or TIFF frames: high-speed cameras) — [`sequence`];
//! - MP4 with H.264, decoded in Rust (feature `h264`, OpenH264) — `mp4`;
//! - live H.264 from a device or a stream, decoded as it arrives (feature `h264`) — `live`;
//! - anything else (MPEG-4 Part 2, AVI with MJPEG, Norpix, MKV…) through the system's `ffmpeg`,
//!   run as a separate process: its licence stays outside this crate — [`ffmpeg`], on a packet
//!   index built once ([`index`]).
//!
//! For a response under a millisecond a view also keeps [`thumbs`] (every frame small, in
//! memory) and, for files, a [`proxy`] (every frame a keyframe, one in-process decode each,
//! feature `h264`); the original's exact frame replaces them once the cursor rests.
//!
//! In a browser the page decodes with WebCodecs (the hardware's decoder) and hands frames over;
//! that source lives with the web app's loader.

pub mod cache;
pub mod ffmpeg;
pub mod index;
#[cfg(feature = "h264")]
pub mod live;
#[cfg(feature = "h264")]
pub mod mp4;
#[cfg(feature = "h264")]
pub mod proxy;
pub mod sequence;
pub mod thumbs;
/// Frame times: kitchen-time's `frames`.
pub use kitchen_time::frames as times;

use std::path::{Path, PathBuf};
use std::sync::Arc;

pub use cache::FrameCache;
pub use index::VideoIndex;
pub use times::FrameTimes;

/// One decoded frame: RGBA, 8 bits a channel, rows top to bottom.
#[derive(Clone, Debug, PartialEq)]
pub struct Frame {
    pub index: usize,
    /// On the video's own clock, in seconds.
    pub time: f64,
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

impl Frame {
    /// Bytes it holds (for the cache's budget).
    pub fn bytes(&self) -> usize {
        self.rgba.len()
    }
}

/// What a video is.
#[derive(Clone, Debug, PartialEq)]
pub struct VideoInfo {
    pub path: PathBuf,
    pub width: u32,
    pub height: u32,
    /// Each frame's timestamp, on the video's own clock.
    pub times: FrameTimes,
    /// The format, as people say it (`H.264 in MP4`, `PNG sequence`).
    pub format: String,
}

impl VideoInfo {
    pub fn frames(&self) -> usize {
        self.times.len()
    }
}

/// Why a video could not be read.
#[derive(Clone, Debug, PartialEq)]
pub enum VideoError {
    /// A file could not be opened or read.
    Io { path: PathBuf, message: String },
    /// The file is not a video this build reads; how to read it.
    Unsupported { path: PathBuf, hint: String },
    /// A frame index past the end.
    NoFrame { index: usize, frames: usize },
    /// The decoder failed on a frame.
    Decode(String),
}

impl std::fmt::Display for VideoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            VideoError::Io { path, message } => write!(f, "{}: {message}", path.display()),
            VideoError::Unsupported { path, hint } => write!(f, "{}: {hint}", path.display()),
            VideoError::NoFrame { index, frames } => write!(f, "frame {index} is past the end ({frames} frames)"),
            VideoError::Decode(m) => write!(f, "decoding: {m}"),
        }
    }
}

impl std::error::Error for VideoError {}

impl VideoError {
    pub(crate) fn io(path: &Path, e: impl std::fmt::Display) -> Self {
        Self::Io { path: path.to_path_buf(), message: e.to_string() }
    }
}

pub type VideoResult<T> = Result<T, VideoError>;

/// A video's frames, by index. Decoding is blocking: views call it off the UI thread.
pub trait VideoSource: Send {
    fn info(&self) -> &VideoInfo;

    /// Frame `index`, decoded.
    fn frame(&mut self, index: usize) -> VideoResult<Frame>;
}

/// Opens the video at `path`: a folder of images, an MP4 (decoded in Rust when built with
/// `h264`), or anything `ffmpeg` reads. `rate` is the frame rate of an image sequence without
/// timestamps (ignored for files, which carry theirs).
pub fn open(path: &Path, rate: Option<f64>) -> VideoResult<Box<dyn VideoSource>> {
    open_with(path, rate, None)
}

/// [`open`], the packet index of a video read through ffmpeg kept in `cache` (the app's cache
/// folder, e.g. `.<app>/cache/`) so it is built once.
pub fn open_with(path: &Path, rate: Option<f64>, cache: Option<&Path>) -> VideoResult<Box<dyn VideoSource>> {
    if path.is_dir() {
        return Ok(Box::new(sequence::Sequence::open(path, rate)?));
    }
    let ext = path.extension().and_then(|e| e.to_str()).map(str::to_ascii_lowercase).unwrap_or_default();
    #[cfg(feature = "h264")]
    if matches!(ext.as_str(), "mp4" | "m4v" | "mov") {
        match mp4::Mp4H264::open(path) {
            Ok(v) => return Ok(Box::new(v)),
            // Not H.264 (HEVC, MJPEG in a MOV): ffmpeg below
            Err(VideoError::Unsupported { .. }) => {}
            Err(e) => return Err(e),
        }
    }
    if ffmpeg::available() {
        return Ok(Box::new(ffmpeg::Ffmpeg::open_cached(path, cache)?));
    }
    let hint = if matches!(ext.as_str(), "mp4" | "m4v" | "mov") && !cfg!(feature = "h264") {
        "this build decodes MP4 only through ffmpeg, which was not found: install ffmpeg".to_string()
    } else {
        format!(
            "{} video needs ffmpeg, which was not found: install it (ffmpeg.org), or export the frames as images",
            if ext.is_empty() { "this".into() } else { ext.to_uppercase() }
        )
    };
    Err(VideoError::Unsupported { path: path.to_path_buf(), hint })
}
