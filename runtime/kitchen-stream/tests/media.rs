//! The MP4 source against ffmpeg, bit for bit, on the real fixture (`datasets/videos/
//! media.0-45s.mp4`, MPEG-4 Part 2, 400×450, 119 fps): its H.264 access units against ffmpeg's
//! `h264_mp4toannexb`, NAL unit by NAL unit; its pass-through of other codecs against ffmpeg's
//! stream copy. Skipped (said on stderr) without the fixture or ffmpeg.

use std::path::{Path, PathBuf};
use std::process::Command;

use kitchen_stream::media::Mp4AnnexBSource;

const FIXTURE: &str = "datasets/videos/media.0-45s.mp4";

/// The fixture, from the first ancestor of this crate that has it (a checkout or a worktree).
fn fixture() -> Option<PathBuf> {
    Path::new(env!("CARGO_MANIFEST_DIR")).ancestors().map(|a| a.join(FIXTURE)).find(|p| p.is_file())
}

fn ffmpeg(args: &[&str]) -> bool {
    Command::new("ffmpeg").args(["-y", "-v", "error"]).args(args).status().is_ok_and(|s| s.success())
}

fn ready() -> Option<PathBuf> {
    let found = fixture();
    let has_ffmpeg = Command::new("ffmpeg").arg("-version").output().is_ok_and(|o| o.status.success());
    match found {
        Some(p) if has_ffmpeg => Some(p),
        _ => {
            eprintln!("SKIPPED: needs {FIXTURE} above this crate and ffmpeg on PATH");
            None
        }
    }
}

/// NAL units of an Annex-B stream, without start codes or trailing zero bytes.
fn nal_units(stream: &[u8]) -> Vec<&[u8]> {
    let mut starts = Vec::new();
    let mut i = 0;
    while i + 3 <= stream.len() {
        if stream[i..i + 3] == [0, 0, 1] {
            starts.push(i + 3);
            i += 3;
        } else {
            i += 1;
        }
    }
    let mut units = Vec::new();
    for (k, &s) in starts.iter().enumerate() {
        let end = starts.get(k + 1).map_or(stream.len(), |&n| n - 3);
        let mut unit = &stream[s..end];
        while let [rest @ .., 0] = unit {
            unit = rest;
        }
        units.push(unit);
    }
    units
}

fn nal_type(unit: &[u8]) -> u8 {
    unit[0] & 0x1f
}

fn frames(path: &Path) -> Vec<kitchen_stream::media::AnnexBFrame> {
    let mut source = Mp4AnnexBSource::open("test", path, false).expect("opens");
    let mut out = Vec::new();
    while let Some(f) = source.next_frame().expect("reads") {
        out.push(f);
    }
    out
}

fn frame_count(path: &Path) -> usize {
    let out = Command::new("ffprobe")
        .args(["-v", "error", "-count_packets", "-select_streams", "v:0", "-show_entries"])
        .args(["stream=nb_read_packets", "-of", "csv=p=0"])
        .arg(path)
        .output()
        .expect("ffprobe");
    String::from_utf8_lossy(&out.stdout).trim().parse().expect("a count")
}

#[test]
fn h264_access_units_match_ffmpeg_bit_for_bit() {
    let Some(src) = ready() else { return };
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"));
    let (mp4, reference) = (dir.join("h264.mp4"), dir.join("h264.annexb"));
    let src = src.to_str().unwrap();
    let encoded = ["libx264", "libopenh264"].iter().any(|codec| {
        ffmpeg(&[
            "-i",
            src,
            "-t",
            "2",
            "-an",
            "-c:v",
            codec,
            "-g",
            "30",
            "-bf",
            "0",
            "-pix_fmt",
            "yuv420p",
            mp4.to_str().unwrap(),
        ])
    });
    assert!(encoded, "ffmpeg could not encode H.264 (libx264 or libopenh264)");
    assert!(ffmpeg(&[
        "-i",
        mp4.to_str().unwrap(),
        "-c",
        "copy",
        "-bsf:v",
        "h264_mp4toannexb",
        "-f",
        "h264",
        reference.to_str().unwrap()
    ]));

    let ours = frames(&mp4);
    assert_eq!(ours.len(), frame_count(&mp4), "every access unit");
    assert!(ours.windows(2).all(|w| w[1].pts_ns > w[0].pts_ns), "timestamps only increase");
    assert!(ours[0].keyframe && ours.iter().filter(|f| f.keyframe).count() >= 2, "IDRs every 30 frames");

    let theirs = std::fs::read(&reference).unwrap();
    let joined: Vec<u8> = ours.iter().flat_map(|f| f.bytes.iter().copied()).collect();
    let (a, b) = (nal_units(&joined), nal_units(&theirs));
    let params = |u: &&[u8]| matches!(nal_type(u), 7 | 8);
    // Slices and SEI: the same units, in the same order, every bit
    let (sa, sb): (Vec<&[u8]>, Vec<&[u8]>) =
        (a.iter().filter(|u| !params(u)).copied().collect(), b.iter().filter(|u| !params(u)).copied().collect());
    assert_eq!(sa.len(), sb.len(), "as many NAL units");
    for (k, (x, y)) in sa.iter().zip(&sb).enumerate() {
        assert!(x == y, "NAL unit {k} (type {}) differs", nal_type(x));
    }
    // Parameter sets: the same ones, and before every keyframe of ours
    let (pa, pb): (Vec<&[u8]>, Vec<&[u8]>) =
        (a.iter().filter(|u| params(u)).copied().collect(), b.iter().filter(|u| params(u)).copied().collect());
    assert!(pa.iter().all(|p| pb.contains(p)), "SPS/PPS as ffmpeg has them");
    for f in ours.iter().filter(|f| f.keyframe) {
        let units = nal_units(&f.bytes);
        assert_eq!(units.iter().take(2).map(|u| nal_type(u)).collect::<Vec<_>>(), [7, 8], "SPS, PPS first");
    }
}

#[test]
fn other_codecs_pass_through_bit_for_bit() {
    let Some(src) = ready() else { return };
    let reference = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("mpeg4.m4v");
    assert!(ffmpeg(&["-i", src.to_str().unwrap(), "-an", "-c", "copy", "-f", "m4v", reference.to_str().unwrap()]));
    let ours = frames(&src);
    assert_eq!(ours.len(), frame_count(&src), "every frame");
    assert_eq!(ours.len(), 5355, "the fixture's frame count");
    let joined: Vec<u8> = ours.iter().flat_map(|f| f.bytes.iter().copied()).collect();
    let theirs = std::fs::read(&reference).unwrap();
    // ffmpeg puts the stream's header (its decoder configuration) first; the rest is the samples
    assert!(theirs.ends_with(&joined), "the samples as stored, every byte");
    assert!(theirs.len() - joined.len() < 1024, "only a header before them ({} bytes)", theirs.len() - joined.len());
}
