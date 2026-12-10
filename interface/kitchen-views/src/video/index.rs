//! A video's packet index: for every frame its presentation time, whether it is a keyframe, and
//! where its bytes are. Built once with `ffprobe` (any container) and kept beside the app's other
//! remade files, so opening is instant the next time. It is what makes seeking exact and cheap
//! (decode from the keyframe before, never from a guessed time) and what a server sends a page
//! before the frames' bytes (`video_index`, then byte ranges).
//!
//! Fidelity: frames are numbered in presentation order by their own timestamps, never from the
//! nominal frame rate (a file labelled 60 fps may average less; variable rates and gaps are kept).

use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Serialize};

use crate::video::{VideoError, VideoResult};

/// Index format version: a cached index of another version is rebuilt.
pub const INDEX_VERSION: u32 = 1;

/// One packet (one coded frame), in decode order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Packet {
    /// Presentation time, seconds on the video's clock.
    pub pts: f64,
    /// Byte offset in the file (`None`: the container does not say).
    pub pos: Option<u64>,
    /// Bytes.
    pub size: u32,
    /// A keyframe: decoding can start here.
    pub key: bool,
}

/// A video's packets and frames.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VideoIndex {
    pub version: u32,
    /// The codec as ffprobe names it (`h264`, `hevc`, `mpeg4`, `av1`, …).
    pub codec: String,
    pub width: u32,
    pub height: u32,
    /// Packets in decode order.
    pub packets: Vec<Packet>,
    /// Frame `i` (presentation order) is packet `frames[i]`.
    pub frames: Vec<u32>,
    /// The file it was built from: size and modification time (seconds), to know it is current.
    pub source_bytes: u64,
    pub source_modified: u64,
}

impl VideoIndex {
    /// The index of the video at `path`: read from `cache` when it is there and current, else
    /// built with `ffprobe` (and written to `cache` when given).
    pub fn load_or_build(path: &Path, cache: Option<&Path>) -> VideoResult<Self> {
        let (bytes, modified) = stamp(path)?;
        let cached = cache.map(|dir| dir.join(cache_name(path)));
        if let Some(file) = &cached
            && let Ok(text) = std::fs::read(file)
            && let Ok(index) = serde_json::from_slice::<VideoIndex>(&text)
            && index.version == INDEX_VERSION
            && (index.source_bytes, index.source_modified) == (bytes, modified)
        {
            return Ok(index);
        }
        let index = Self::build(path)?;
        if let Some(file) = &cached {
            // A cache that cannot be written is only slower next time
            if let Some(dir) = file.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Ok(text) = serde_json::to_vec(&index) {
                let _ = std::fs::write(file, text);
            }
        }
        Ok(index)
    }

    /// Builds the index with `ffprobe`.
    pub fn build(path: &Path) -> VideoResult<Self> {
        let (source_bytes, source_modified) = stamp(path)?;
        let stream = ffprobe(path, &["-show_entries", "stream=codec_name,width,height", "-of", "compact=p=0"])?;
        let field = |name: &str| field_of(stream.lines().next().unwrap_or(""), name);
        let codec = field("codec_name").unwrap_or_default().to_string();
        let width = field("width").and_then(|v| v.parse().ok()).ok_or_else(|| unsupported(path, "no video stream"))?;
        let height =
            field("height").and_then(|v| v.parse().ok()).ok_or_else(|| unsupported(path, "no video stream"))?;
        let text = ffprobe(path, &["-show_entries", "packet=pts_time,pos,size,flags", "-of", "compact=p=0"])?;
        let packets: Vec<Packet> = text.lines().filter_map(parse_packet).collect();
        if packets.is_empty() {
            return Err(unsupported(path, "no packets with times (a raw stream without timestamps)"));
        }
        let mut frames: Vec<u32> = (0..packets.len() as u32).collect();
        frames.sort_by(|&a, &b| packets[a as usize].pts.total_cmp(&packets[b as usize].pts));
        Ok(Self { version: INDEX_VERSION, codec, width, height, packets, frames, source_bytes, source_modified })
    }

    pub fn len(&self) -> usize {
        self.frames.len()
    }

    pub fn is_empty(&self) -> bool {
        self.frames.is_empty()
    }

    /// Frame `i`'s packet.
    pub fn packet(&self, frame: usize) -> Option<&Packet> {
        self.frames.get(frame).map(|&p| &self.packets[p as usize])
    }

    /// Presentation times, in frame order.
    pub fn times(&self) -> Vec<f64> {
        self.frames.iter().map(|&p| self.packets[p as usize].pts).collect()
    }

    /// The keyframe decoding must start from to show `frame`: the last keyframe in decode order
    /// at or before its packet (a frame index).
    pub fn key_before(&self, frame: usize) -> Option<usize> {
        let p = *self.frames.get(frame)? as usize;
        let key = (0..=p).rev().find(|&q| self.packets[q].key)?;
        self.frames.iter().position(|&f| f as usize == key)
    }

    /// Whether decoding forward from frame `from` reaches `to` without passing a keyframe (then
    /// going on is cheaper than starting again).
    pub fn same_run(&self, from: usize, to: usize) -> bool {
        if to < from {
            return false;
        }
        match (self.frames.get(from), self.frames.get(to)) {
            (Some(&a), Some(&b)) => !self.packets[a as usize + 1..=b as usize].iter().any(|p| p.key),
            _ => false,
        }
    }

    /// Packets (decode order) a decoder needs to show frames `range`: from the keyframe before the
    /// first to the last packet of the range. What a server sends for those frames.
    pub fn packets_for(&self, range: std::ops::Range<usize>) -> Option<std::ops::Range<usize>> {
        let first = self.frames[self.key_before(range.start)?] as usize;
        let last = self.frames.get(range.start..range.end.min(self.len()))?.iter().copied().max()? as usize;
        Some(first..last + 1)
    }

    /// Keyframes, as frame indices.
    pub fn keyframes(&self) -> Vec<usize> {
        self.frames.iter().enumerate().filter(|(_, p)| self.packets[**p as usize].key).map(|(i, _)| i).collect()
    }
}

/// `<file name>.<size>.video-index.json`: one per video in a cache folder.
fn cache_name(path: &Path) -> PathBuf {
    let name = path.file_name().map_or_else(|| "video".into(), |n| n.to_string_lossy().into_owned());
    PathBuf::from(format!("{name}.video-index.json"))
}

pub(crate) fn stamp(path: &Path) -> VideoResult<(u64, u64)> {
    let meta = std::fs::metadata(path).map_err(|e| VideoError::io(path, e))?;
    let modified =
        meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_secs());
    Ok((meta.len(), modified))
}

/// `key=value|key=value` → the value of `name`.
fn field_of<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    line.split('|').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == name).map(|(_, v)| v))
}

fn parse_packet(line: &str) -> Option<Packet> {
    let pts = field_of(line, "pts_time")?.parse().ok()?;
    let pos = field_of(line, "pos").and_then(|v| v.parse().ok());
    let size = field_of(line, "size").and_then(|v| v.parse().ok()).unwrap_or(0);
    let key = field_of(line, "flags").is_some_and(|f| f.starts_with('K'));
    Some(Packet { pts, pos, size, key })
}

fn ffprobe(path: &Path, entries: &[&str]) -> VideoResult<String> {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-select_streams", "v:0"])
        .args(entries)
        .arg(path)
        .output()
        .map_err(|e| VideoError::io(path, format!("ffprobe: {e}")))?;
    if !out.status.success() {
        return Err(unsupported(
            path,
            &format!("ffprobe cannot read it: {}", String::from_utf8_lossy(&out.stderr).trim()),
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn unsupported(path: &Path, hint: &str) -> VideoError {
    VideoError::Unsupported { path: path.to_path_buf(), hint: hint.to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn index(packets: &[(f64, bool)]) -> VideoIndex {
        let packets: Vec<Packet> = packets.iter().map(|&(pts, key)| Packet { pts, pos: None, size: 1, key }).collect();
        let mut frames: Vec<u32> = (0..packets.len() as u32).collect();
        frames.sort_by(|&a, &b| packets[a as usize].pts.total_cmp(&packets[b as usize].pts));
        VideoIndex {
            version: INDEX_VERSION,
            codec: "test".into(),
            width: 1,
            height: 1,
            packets,
            frames,
            source_bytes: 0,
            source_modified: 0,
        }
    }

    #[test]
    fn packets_parse_as_ffprobe_writes_them() {
        let p = parse_packet("pts_time=0.008403|pos=23717|size=21916|flags=K__").unwrap();
        assert_eq!(p, Packet { pts: 0.008403, pos: Some(23717), size: 21916, key: true });
        assert_eq!(parse_packet("pts_time=N/A|pos=1|size=2|flags=___"), None);
        assert_eq!(parse_packet("pts_time=1.5|pos=N/A|size=2|flags=___").unwrap().pos, None);
    }

    #[test]
    fn seeks_start_at_the_keyframe_before() {
        // Keyframes at frames 0 and 3
        let v = index(&[(0.0, true), (0.1, false), (0.2, false), (0.3, true), (0.4, false)]);
        assert_eq!(v.key_before(2), Some(0));
        assert_eq!(v.key_before(3), Some(3));
        assert_eq!(v.key_before(4), Some(3));
        assert!(v.same_run(0, 2) && !v.same_run(2, 4) && !v.same_run(3, 1));
        assert_eq!(v.packets_for(4..5), Some(3..5));
        assert_eq!(v.keyframes(), [0, 3]);
    }

    #[test]
    fn frames_are_in_presentation_order() {
        // Decode order I P B B (B-frames shown before the P)
        let v = index(&[(0.0, true), (0.3, false), (0.1, false), (0.2, false)]);
        assert_eq!(v.times(), [0.0, 0.1, 0.2, 0.3]);
        assert_eq!(v.frames, [0, 2, 3, 1]);
        // Showing frame 1 (packet 2) needs packets 0..=2
        assert_eq!(v.packets_for(1..2), Some(0..3));
        // Frames 1..3 are packets 2 and 3, and both need the P (packet 1) decoded first
        assert_eq!(v.packets_for(1..3), Some(0..4));
    }
}
