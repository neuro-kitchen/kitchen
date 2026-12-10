//! A video's proxy (feature `h264`): the same frames re-encoded once as H.264 where **every frame
//! is a keyframe**, so any frame is one decode (a fraction of a millisecond at camera sizes) in
//! the in-process decoder ([`Mp4H264`], OpenH264), never a process start or a decode from the
//! keyframe before. Made by the system's `ffmpeg` (libx264, else OpenH264) beside the app's
//! other remade files (`.<app>/cache/`); the recording is never touched.
//!
//! Fidelity: the proxy is visually lossless (CRF 16), not byte-exact. Views show it while the
//! cursor moves and the original's own frame once it rests, and say which is shown. Frame `i`
//! of the proxy is frame `i` of the original (one output frame per input frame, checked by
//! count); times come from the original's index, never from the proxy.
//!
//! Baseline profile: OpenH264 decodes it, and so does every browser's WebCodecs (the same file
//! is what a server sends a page).

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};

use crate::video::index::stamp;
use crate::video::mp4::Mp4H264;
use crate::video::{VideoError, VideoResult, VideoSource as _};

/// Proxy format version: a proxy of another version is made again.
pub const PROXY_VERSION: u32 = 1;

/// What a proxy was made from, written beside it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Stamp {
    version: u32,
    source_bytes: u64,
    source_modified: u64,
    frames: usize,
}

/// Where the proxy of `source` goes in `cache`.
pub fn path(cache: &Path, source: &Path) -> PathBuf {
    cache.join(format!("{}.intra.mp4", file_name(source)))
}

fn stamp_path(cache: &Path, source: &Path) -> PathBuf {
    cache.join(format!("{}.intra.json", file_name(source)))
}

fn file_name(source: &Path) -> String {
    source.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "video".into())
}

/// The proxy of `source` (with `frames` frames), opened, when one is in `cache` and current.
pub fn open(source: &Path, cache: &Path, frames: usize) -> Option<Mp4H264> {
    let (bytes, modified) = stamp(source).ok()?;
    let text = std::fs::read(stamp_path(cache, source)).ok()?;
    let s: Stamp = serde_json::from_slice(&text).ok()?;
    if s != (Stamp { version: PROXY_VERSION, source_bytes: bytes, source_modified: modified, frames }) {
        return None;
    }
    let proxy = Mp4H264::open(&path(cache, source)).ok()?;
    (proxy.info().frames() == frames).then_some(proxy)
}

/// The H.264 encoder this `ffmpeg` has, best first (libx264 is faster and smaller).
fn encoder() -> Option<&'static str> {
    let out = Command::new("ffmpeg").args(["-hide_banner", "-encoders"]).stderr(Stdio::null()).output().ok()?;
    let list = String::from_utf8_lossy(&out.stdout);
    ["libx264", "libopenh264"].into_iter().find(|e| list.lines().any(|l| l.split_whitespace().nth(1) == Some(*e)))
}

/// Makes the proxy of `source` (with `frames` frames) in `cache` and opens it. Blocking (about
/// a tenth of the video's length): run it off the UI thread. `cancel` stops it.
pub fn make(source: &Path, cache: &Path, frames: usize, cancel: &AtomicBool) -> VideoResult<Mp4H264> {
    let (bytes, modified) = stamp(source)?;
    let encoder = encoder().ok_or_else(|| VideoError::Unsupported {
        path: source.to_path_buf(),
        hint: "this ffmpeg has no H.264 encoder (libx264 or libopenh264) for a proxy".into(),
    })?;
    std::fs::create_dir_all(cache).map_err(|e| VideoError::io(cache, e))?;
    let out = path(cache, source);
    let part = out.with_extension("mp4.part");
    let mut cmd = Command::new("ffmpeg");
    cmd.args(["-v", "error", "-nostdin", "-y", "-i"]).arg(source);
    cmd.args([
        "-map",
        "0:v:0",
        "-an",
        "-sn",
        "-dn",
        "-fps_mode",
        "passthrough",
        "-pix_fmt",
        "yuv420p",
        "-c:v",
        encoder,
    ]);
    if encoder == "libx264" {
        cmd.args(["-preset", "veryfast", "-tune", "fastdecode", "-profile:v", "baseline", "-crf", "16"]);
    } else {
        cmd.args(["-b:v", "40M"]);
    }
    cmd.args(["-g", "1", "-bf", "0", "-f", "mp4"]).arg(&part);
    let mut child = cmd.stdout(Stdio::null()).stderr(Stdio::piped()).spawn().map_err(|e| VideoError::io(source, e))?;
    let status = loop {
        if cancel.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = std::fs::remove_file(&part);
            return Err(VideoError::Decode("proxy cancelled".into()));
        }
        match child.try_wait() {
            Ok(Some(s)) => break s,
            Ok(None) => std::thread::sleep(std::time::Duration::from_millis(20)),
            Err(e) => return Err(VideoError::io(source, e)),
        }
    };
    if !status.success() {
        let mut err = String::new();
        if let Some(mut e) = child.stderr.take() {
            let _ = std::io::Read::read_to_string(&mut e, &mut err);
        }
        let _ = std::fs::remove_file(&part);
        return Err(VideoError::Decode(format!("proxy: {}", err.lines().last().unwrap_or("ffmpeg failed"))));
    }
    std::fs::rename(&part, &out).map_err(|e| VideoError::io(&out, e))?;
    let proxy = Mp4H264::open(&out)?;
    if proxy.info().frames() != frames {
        let _ = std::fs::remove_file(&out);
        return Err(VideoError::Decode(format!(
            "proxy has {} frames, the video {frames}: not used",
            proxy.info().frames()
        )));
    }
    let s = Stamp { version: PROXY_VERSION, source_bytes: bytes, source_modified: modified, frames };
    if let Ok(text) = serde_json::to_vec(&s) {
        let _ = std::fs::write(stamp_path(cache, source), text);
    }
    Ok(proxy)
}
