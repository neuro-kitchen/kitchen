//! A video's thumbnails: every frame (or every k-th, for long videos) small, in memory, from one
//! pass of the system's `ffmpeg`, so a view has a picture for any moment at once while the frame
//! itself is decoded. A thumbnail is always the frame at or **before** the one asked for, never a
//! later one, and views say it is a preview.

use std::io::Read as _;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use crate::video::{VideoError, VideoResult};

/// Memory for one video's thumbnails.
pub const THUMB_BYTES: usize = 192 << 20;
/// The narrowest thumbnail; below it every k-th frame is kept instead.
pub const MIN_WIDTH: u32 = 64;
/// The widest thumbnail (a preview, not the frame).
pub const MAX_WIDTH: u32 = 320;

/// Thumbnail size and spacing for `frames` frames of `width` × `height` within `budget` bytes:
/// `(width, height, every)` — every `every`-th frame is kept.
pub fn plan(width: u32, height: u32, frames: usize, budget: usize) -> (u32, u32, usize) {
    let aspect = f64::from(height.max(1)) / f64::from(width.max(1));
    let per = budget as f64 / frames.max(1) as f64;
    // width² · aspect · 4 bytes = per
    let fit = (per / (4.0 * aspect)).sqrt();
    let w = (fit.floor() as u32).clamp(MIN_WIDTH, MAX_WIDTH.min(width.max(2))) & !1;
    let h = ((f64::from(w) * aspect).round() as u32).max(2) & !1;
    let bytes = (w * h * 4) as usize;
    let every = (frames * bytes).div_ceil(budget.max(1)).max(1);
    (w, h, every)
}

/// Thumbnails, BGRA, filled in as `ffmpeg` writes them.
pub struct Thumbs {
    pub width: u32,
    pub height: u32,
    /// Every `every`-th frame (0, every, 2·every…).
    pub every: usize,
    frames: usize,
    data: Mutex<Vec<u8>>,
    done: AtomicBool,
}

impl Thumbs {
    /// Thumbnail of frame `index` or the nearest kept before it: its frame index and BGRA bytes.
    /// `None` until that one is made.
    pub fn at(&self, index: usize) -> Option<(usize, Vec<u8>)> {
        let slot = index.min(self.frames.saturating_sub(1)) / self.every;
        let size = (self.width * self.height * 4) as usize;
        let data = self.data.lock().unwrap_or_else(|e| e.into_inner());
        let bytes = data.get(slot * size..(slot + 1) * size)?;
        Some((slot * self.every, bytes.to_vec()))
    }

    /// Every thumbnail is made.
    pub fn is_done(&self) -> bool {
        self.done.load(Ordering::Relaxed)
    }

    /// Thumbnails of the video at `path` (`frames` frames of `width` × `height`), made in the
    /// background: returned at once, filled in as `ffmpeg` decodes. `cancel` stops it.
    pub fn start(
        path: &Path,
        width: u32,
        height: u32,
        frames: usize,
        cancel: Arc<AtomicBool>,
    ) -> VideoResult<Arc<Self>> {
        let (w, h, every) = plan(width, height, frames, THUMB_BYTES);
        let mut cmd = Command::new("ffmpeg");
        cmd.args(["-v", "error", "-nostdin", "-i"]).arg(path);
        let scale = format!("scale={w}:{h}:flags=area");
        let filter = if every > 1 { format!("select='not(mod(n\\,{every}))',{scale}") } else { scale };
        cmd.args(["-map", "0:v:0", "-an", "-vf", &filter, "-fps_mode", "passthrough"]);
        cmd.args(["-f", "rawvideo", "-pix_fmt", "bgra", "pipe:1"]);
        let mut child =
            cmd.stdout(Stdio::piped()).stderr(Stdio::null()).spawn().map_err(|e| VideoError::io(path, e))?;
        let mut out = child.stdout.take().ok_or_else(|| VideoError::Decode("thumbnails: no pipe".into()))?;
        let thumbs = Arc::new(Self {
            width: w,
            height: h,
            every,
            frames,
            data: Mutex::new(Vec::with_capacity(frames.div_ceil(every) * (w * h * 4) as usize)),
            done: AtomicBool::new(false),
        });
        let filling = thumbs.clone();
        std::thread::spawn(move || {
            let size = (w * h * 4) as usize;
            let mut buf = vec![0u8; size];
            while !cancel.load(Ordering::Relaxed) && out.read_exact(&mut buf).is_ok() {
                filling.data.lock().unwrap_or_else(|e| e.into_inner()).extend_from_slice(&buf);
            }
            let _ = child.kill();
            let _ = child.wait();
            filling.done.store(true, Ordering::Relaxed);
        });
        Ok(thumbs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn thumbnails_fit_their_budget() {
        // 45 s at 119 fps, 400 × 450: every frame, about 90 px wide
        let (w, h, every) = plan(400, 450, 5355, THUMB_BYTES);
        assert_eq!(every, 1);
        assert!((MIN_WIDTH..=MAX_WIDTH).contains(&w) && w % 2 == 0 && h % 2 == 0);
        assert!(5355 * (w * h * 4) as usize <= THUMB_BYTES);
        // An hour at 119 fps, 1080p: the narrowest, every k-th frame
        let frames = 3600 * 119;
        let (w, h, every) = plan(1920, 1080, frames, THUMB_BYTES);
        assert_eq!(w, MIN_WIDTH);
        assert!(every > 1 && frames.div_ceil(every) * (w * h * 4) as usize <= THUMB_BYTES + (w * h * 4) as usize);
    }
}
