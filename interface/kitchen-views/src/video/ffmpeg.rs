//! Any video `ffmpeg` reads (MPEG-4 Part 2, AVI with MJPEG, MKV, HEVC in MP4, Norpix `.seq`…),
//! through the system's `ffprobe` and `ffmpeg` run as separate processes: their licence (LGPL or
//! GPL) stays with them, outside this crate, as kitchen's isolated-licence rule asks.
//!
//! - The frames and their times come from the packet index ([`VideoIndex`]): every frame at the
//!   time it was stamped, variable rates and gaps kept, keyframes known.
//! - Frames are decoded by an `ffmpeg` reading from a time and writing raw RGBA to a pipe. Going
//!   forward, the same process goes on while that decodes no more frames than starting again
//!   would (from the keyframe before the target, plus a process's start); otherwise another
//!   starts at the target (input seeking: from the keyframe before, decoded up to the frame,
//!   exact to the frame). `-fps_mode passthrough`: one output frame per input frame.

use std::io::Read as _;
use std::path::Path;
use std::process::{Child, ChildStdout, Command, Stdio};
use std::sync::{Arc, OnceLock};

use crate::video::index::VideoIndex;
use crate::video::{Frame, FrameTimes, VideoError, VideoInfo, VideoResult, VideoSource};

/// Frames a new `ffmpeg` costs before its first frame (its start and the seek), in decoded
/// frames: going on is preferred up to this many frames more than a restart decodes.
const RESTART_FRAMES: usize = 8;

/// Whether `ffmpeg` and `ffprobe` are on the `PATH` (asked once).
pub fn available() -> bool {
    static FOUND: OnceLock<bool> = OnceLock::new();
    *FOUND.get_or_init(|| {
        let runs = |p: &str| {
            Command::new(p)
                .arg("-version")
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .status()
                .is_ok_and(|s| s.success())
        };
        runs("ffmpeg") && runs("ffprobe")
    })
}

/// A video decoded by `ffmpeg`.
pub struct Ffmpeg {
    info: VideoInfo,
    index: VideoIndex,
    /// The first frame's presentation time (seeking is from the file's start).
    start: f64,
    reader: Option<Reader>,
}

/// An `ffmpeg` writing frames from `next` on.
struct Reader {
    child: Child,
    out: ChildStdout,
    next: usize,
}

impl Drop for Reader {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Ffmpeg {
    /// Opens `path`, its index built now.
    pub fn open(path: &Path) -> VideoResult<Self> {
        Self::open_cached(path, None)
    }

    /// Opens `path`, its index kept in `cache` (an app's cache folder) between openings.
    pub fn open_cached(path: &Path, cache: Option<&Path>) -> VideoResult<Self> {
        let index = VideoIndex::load_or_build(path, cache)?;
        let times = FrameTimes::from_times(index.times());
        let start = times.time(0).unwrap_or(0.0);
        let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_uppercase();
        let format = format!("{} in {ext} (ffmpeg)", codec_name(&index.codec));
        let info = VideoInfo { path: path.to_path_buf(), width: index.width, height: index.height, times, format };
        Ok(Self { info, index, start, reader: None })
    }

    /// The packet index (keyframes, byte ranges).
    pub fn index(&self) -> &VideoIndex {
        &self.index
    }

    /// Whether the running reader should go on to `index` rather than a new one start.
    fn goes_on(&self, index: usize) -> bool {
        let Some(r) = &self.reader else { return false };
        if r.next > index {
            return false;
        }
        let forward = index - r.next;
        let restart = index - self.index.key_before(index).unwrap_or(index);
        forward <= restart + RESTART_FRAMES
    }

    /// An `ffmpeg` writing raw RGBA frames from frame `index` on.
    fn start_at(&self, index: usize) -> VideoResult<Reader> {
        let t = self.info.times.time(index).ok_or(VideoError::NoFrame { index, frames: self.info.frames() })?;
        // A quarter frame early: the frame stamped at t is the first written
        let quarter = self.info.times.median_interval().unwrap_or(1.0 / 30.0) / 4.0;
        let seek = (t - self.start - quarter).max(0.0);
        let path = &self.info.path;
        let mut child = Command::new("ffmpeg")
            .args(["-v", "error", "-ss", &format!("{seek:.6}"), "-i"])
            .arg(path)
            .args(["-map", "0:v:0", "-fps_mode", "passthrough", "-f", "rawvideo", "-pix_fmt", "rgba", "-"])
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| VideoError::io(path, format!("ffmpeg: {e}")))?;
        let out = child.stdout.take().expect("piped");
        Ok(Reader { child, out, next: index })
    }
}

impl VideoSource for Ffmpeg {
    fn info(&self) -> &VideoInfo {
        &self.info
    }

    fn frame(&mut self, index: usize) -> VideoResult<Frame> {
        if index >= self.info.frames() {
            return Err(VideoError::NoFrame { index, frames: self.info.frames() });
        }
        if !self.goes_on(index) {
            self.reader = Some(self.start_at(index)?);
        }
        let (w, h) = (self.info.width, self.info.height);
        let reader = self.reader.as_mut().expect("started");
        let mut rgba = vec![0u8; w as usize * h as usize * 4];
        while reader.next <= index {
            if let Err(e) = reader.out.read_exact(&mut rgba) {
                self.reader = None;
                return Err(VideoError::Decode(format!("ffmpeg stopped before frame {index}: {e}")));
            }
            reader.next += 1;
        }
        Ok(Frame { index, time: self.info.times.time(index).unwrap_or(0.0), width: w, height: h, rgba: Arc::new(rgba) })
    }
}

/// The codec as people say it.
fn codec_name(codec: &str) -> String {
    match codec {
        "h264" => "H.264".into(),
        "hevc" => "HEVC".into(),
        "mpeg4" => "MPEG-4 Part 2".into(),
        "av1" => "AV1".into(),
        "vp9" => "VP9".into(),
        "mjpeg" => "Motion JPEG".into(),
        "ffv1" => "FFV1".into(),
        other => other.to_uppercase(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codecs_are_named_as_people_say_them() {
        assert_eq!(codec_name("mpeg4"), "MPEG-4 Part 2");
        assert_eq!(codec_name("prores"), "PRORES");
    }
}
