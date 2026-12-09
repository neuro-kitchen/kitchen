//! An image stack as a video source: frames of numbers (a calcium movie, a z-stack, a
//! computed image per time) shown in grey over a display range, at a frame rate or times.

use std::path::PathBuf;
use std::sync::Arc;

use crate::video::{Frame, FrameTimes, VideoError, VideoInfo, VideoResult, VideoSource};

/// The stack's frames: an app reads them (memory, Zarr, a TIFF stack).
pub trait StackFrames: Send {
    fn len(&self) -> usize;
    /// Width and height (px).
    fn size(&self) -> (u32, u32);
    /// Frame `index`'s values, row by row from the top.
    fn read(&mut self, index: usize) -> VideoResult<Vec<f32>>;
}

/// A stack shown between `range` (black → white).
pub struct ImageStack {
    frames: Box<dyn StackFrames>,
    info: VideoInfo,
    range: (f32, f32),
}

impl ImageStack {
    /// `frames` at `times` (one per frame), named `name`, shown over `range`.
    pub fn new(frames: Box<dyn StackFrames>, times: FrameTimes, range: (f32, f32), name: &str) -> Self {
        let (width, height) = frames.size();
        let info = VideoInfo { path: PathBuf::from(name), width, height, times, format: "image stack".into() };
        Self { frames, info, range }
    }

    pub fn set_range(&mut self, range: (f32, f32)) {
        self.range = range;
    }
}

impl VideoSource for ImageStack {
    fn info(&self) -> &VideoInfo {
        &self.info
    }

    fn frame(&mut self, index: usize) -> VideoResult<Frame> {
        let frames = self.frames.len();
        if index >= frames {
            return Err(VideoError::NoFrame { index, frames });
        }
        let values = self.frames.read(index)?;
        let (lo, hi) = self.range;
        let span = (hi - lo).max(f32::MIN_POSITIVE);
        let rgba: Vec<u8> = values
            .iter()
            .flat_map(|&v| {
                let g = (((v - lo) / span).clamp(0.0, 1.0) * 255.0) as u8;
                [g, g, g, 255]
            })
            .collect();
        let time = self.info.times.time(index).unwrap_or(0.0);
        Ok(Frame { index, time, width: self.info.width, height: self.info.height, rgba: Arc::new(rgba) })
    }
}
