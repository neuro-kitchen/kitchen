//! Live H.264 ([`crate::video::live`]) on frames encoded here with OpenH264: every frame
//! decodes, in order, at its own time; after a frame is lost nothing is decoded until the next
//! keyframe (no smeared pictures); a full queue drops instead of waiting.

use std::time::{Duration, Instant};

use openh264::encoder::{Encoder, FrameType};
use openh264::formats::{RgbSliceU8, YUVBuffer};

use crate::video::live::{EncodedFrame, LiveVideo, has_idr};

const W: usize = 64;
const H: usize = 48;

/// `n` frames of a square moving across, a keyframe every `gop` frames, at 100 fps.
fn encode(n: usize, gop: usize) -> Vec<EncodedFrame> {
    let mut encoder = Encoder::new().expect("an encoder");
    (0..n)
        .map(|i| {
            let mut rgb = vec![40u8; W * H * 3];
            for y in 8..24 {
                for x in 0..16 {
                    let at = (y * W + (x + i * 2) % W) * 3;
                    rgb[at..at + 3].copy_from_slice(&[230, 200, 30]);
                }
            }
            if i % gop == 0 {
                encoder.force_intra_frame();
            }
            let yuv = YUVBuffer::from_rgb_source(RgbSliceU8::new(&rgb, (W, H)));
            let stream = encoder.encode(&yuv).expect("encoded");
            let keyframe = matches!(stream.frame_type(), FrameType::IDR);
            EncodedFrame { index: i as u64, time: i as f64 / 100.0, keyframe, bytes: stream.to_vec() }
        })
        .collect()
}

/// Waits (a little) until `video` decoded `n` frames.
fn settle(video: &LiveVideo, n: u64) {
    let until = Instant::now() + Duration::from_secs(5);
    while video.stats().decoded < n && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(2));
    }
    // And for anything still queued
    std::thread::sleep(Duration::from_millis(20));
}

#[test]
fn every_frame_decodes_in_order_at_its_time() {
    let frames = encode(30, 10);
    assert!(frames[0].keyframe && has_idr(&frames[0].bytes), "the first frame is a keyframe");
    assert!(!has_idr(&frames[1].bytes), "the second is not");
    let video = LiveVideo::start("test", 64 << 20).expect("started");
    for f in frames {
        video.push(f);
        // Paced, as a device sends: the queue never fills
        std::thread::sleep(Duration::from_millis(1));
    }
    settle(&video, 30);
    let s = video.stats();
    assert_eq!((s.decoded, s.dropped, s.failed, s.waiting), (30, 0, 0, false), "{s:?}");
    assert_eq!(s.newest, Some((29, 0.29)));
    let last = video.latest().expect("a frame");
    assert_eq!((last.index, last.width, last.height), (29, W as u32, H as u32));
    assert_eq!(video.at(0.155).expect("a frame").index, 15, "the frame shown at a time");
    assert_eq!(video.span(), Some((0.0, 0.29)));
}

#[test]
fn after_a_lost_frame_nothing_decodes_until_the_next_keyframe() {
    let frames = encode(30, 10);
    let video = LiveVideo::start("test", 64 << 20).expect("started");
    for f in frames.into_iter().filter(|f| f.index != 13) {
        video.push(f);
        std::thread::sleep(Duration::from_millis(1));
    }
    settle(&video, 23);
    let s = video.stats();
    // 0–12 decoded; 13 lost on the way; 14–19 dropped; 20–29 decoded from the keyframe
    assert_eq!((s.decoded, s.dropped, s.failed), (23, 6, 0), "{s:?}");
    assert!(video.at(0.17).expect("a frame").index == 12, "the last good picture is kept");
}

#[test]
fn a_viewer_that_joins_late_starts_at_a_keyframe() {
    let frames = encode(25, 10);
    let video = LiveVideo::start("test", 64 << 20).expect("started");
    for f in frames.into_iter().skip(4) {
        video.push(f);
        std::thread::sleep(Duration::from_millis(1));
    }
    settle(&video, 15);
    let s = video.stats();
    // 4–9 dropped (no keyframe yet); 10–24 decoded
    assert_eq!((s.decoded, s.dropped), (15, 6), "{s:?}");
}

#[test]
fn a_full_queue_drops_instead_of_waiting() {
    let frames = encode(200, 50);
    let video = LiveVideo::start("test", 64 << 20).expect("started");
    let t = Instant::now();
    for f in frames {
        video.push(f);
    }
    let pushing = t.elapsed();
    assert!(pushing < Duration::from_millis(50), "pushing never waits on decoding: {pushing:?}");
    settle(&video, 1);
    let s = video.stats();
    assert_eq!(s.decoded + s.dropped, 200, "every frame decoded or dropped: {s:?}");
    assert_eq!(s.failed, 0, "nothing decoded wrong: {s:?}");
}
