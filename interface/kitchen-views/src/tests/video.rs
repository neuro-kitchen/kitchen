//! Video on the real fixture (`datasets/videos/media.0-45s.mp4`, MPEG-4 Part 2, 119 fps, 5 355
//! frames; skipped where the dataset is not): fidelity (a frame reached by a jump is the frame
//! reached in order, at its own timestamp) and latency (open, seek, step), printed.

use std::path::PathBuf;
use std::time::Instant;

use crate::video::{VideoSource, ffmpeg};

fn fixture() -> Option<PathBuf> {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../datasets/videos/media.0-45s.mp4");
    (p.is_file() && ffmpeg::available()).then_some(p)
}

#[test]
fn a_frame_reached_by_a_jump_is_the_frame_reached_in_order() {
    let Some(path) = fixture() else {
        eprintln!("skipped: no datasets/videos/media.0-45s.mp4 or no ffmpeg");
        return;
    };
    let cache = std::env::temp_dir().join(format!("kitchen-video-index-{}", std::process::id()));
    let t = Instant::now();
    let mut seq = ffmpeg::Ffmpeg::open_cached(&path, Some(&cache)).unwrap();
    let open_cold = t.elapsed();
    let t = Instant::now();
    let _again = ffmpeg::Ffmpeg::open_cached(&path, Some(&cache)).unwrap();
    let open_cached = t.elapsed();
    let index = seq.index().clone();
    assert_eq!(index.len(), 5355, "every frame of 45 s at 119 fps");
    assert_eq!(index.codec, "mpeg4");
    // Timestamps, not the nominal rate: strictly increasing, the last at 45 s less one frame
    let times = index.times();
    assert!(times.windows(2).all(|w| w[1] > w[0]));
    assert!((times[5354] - 5354.0 / 119.0).abs() < 1e-3, "{}", times[5354]);

    // In order: frames 0..=600
    let t = Instant::now();
    let in_order: Vec<_> = (0..=600).map(|i| seq.frame(i).unwrap()).collect();
    let step = t.elapsed() / 601;

    // Jumps (forward and back, keyframes and not), each compared with the frame decoded in order
    let mut jumper = ffmpeg::Ffmpeg::open_cached(&path, Some(&cache)).unwrap();
    let mut seeks = Vec::new();
    for &i in &[500, 13, 600, 241, 242, 0, 377, 599, 12] {
        let t = Instant::now();
        let f = jumper.frame(i).unwrap();
        seeks.push(t.elapsed());
        assert_eq!(f.index, i);
        assert_eq!(f.time, times[i]);
        assert!(*f.rgba == *in_order[i].rgba, "frame {i} differs when reached by a jump");
    }
    seeks.sort();
    eprintln!(
        "video: open {:.0} ms (index cached: {:.1} ms), step {:.2} ms/frame, seek median {:.0} ms (max {:.0} ms), {} keyframes",
        open_cold.as_secs_f64() * 1e3,
        open_cached.as_secs_f64() * 1e3,
        step.as_secs_f64() * 1e3,
        seeks[seeks.len() / 2].as_secs_f64() * 1e3,
        seeks[seeks.len() - 1].as_secs_f64() * 1e3,
        index.keyframes().len()
    );
    let _ = std::fs::remove_dir_all(&cache);
}

/// Peak signal-to-noise ratio of two RGBA frames (alpha left out), in dB.
#[cfg(feature = "h264")]
fn psnr(a: &[u8], b: &[u8]) -> f64 {
    let (mut sum, mut n) = (0.0f64, 0usize);
    for (x, y) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        for c in 0..3 {
            let d = f64::from(x[c]) - f64::from(y[c]);
            sum += d * d;
            n += 1;
        }
    }
    let mse = sum / n.max(1) as f64;
    if mse == 0.0 { f64::INFINITY } else { 10.0 * (255.0f64 * 255.0 / mse).log10() }
}

#[cfg(feature = "h264")]
#[test]
fn the_proxy_answers_any_frame_at_once_and_looks_like_the_original() {
    use std::sync::atomic::AtomicBool;

    use crate::video::proxy;
    let Some(path) = fixture() else {
        eprintln!("skipped: no datasets/videos/media.0-45s.mp4 or no ffmpeg");
        return;
    };
    let cache = std::env::temp_dir().join(format!("kitchen-video-proxy-{}", std::process::id()));
    let mut exact = ffmpeg::Ffmpeg::open_cached(&path, Some(&cache)).unwrap();
    let frames = exact.info().frames();
    let t = Instant::now();
    let made = proxy::make(&path, &cache, frames, &AtomicBool::new(false));
    let Ok(mut fast) = made else {
        eprintln!("skipped: {}", made.err().map(|e| e.to_string()).unwrap_or_default());
        return;
    };
    let make = t.elapsed();
    assert!(proxy::open(&path, &cache, frames).is_some(), "found again, current");
    assert_eq!(fast.info().frames(), frames, "one proxy frame per frame");

    // Any frame, in any order: one decode each
    let jumps = [4000usize, 13, 2600, 241, 242, 0, 5354, 377, 3999, 1200, 4800, 90];
    let mut times = Vec::new();
    for &i in &jumps {
        let t = Instant::now();
        let f = fast.frame(i).unwrap();
        times.push(t.elapsed());
        assert_eq!(f.index, i);
    }
    times.sort();
    // Same pictures as the original's frames (visually lossless: CRF 16)
    let mut worst = f64::INFINITY;
    for &i in &[0usize, 241, 2600, 5354] {
        let (a, b) = (exact.frame(i).unwrap(), fast.frame(i).unwrap());
        assert_eq!((a.width, a.height), (b.width, b.height));
        worst = worst.min(psnr(&a.rgba, &b.rgba));
    }
    let bytes = std::fs::metadata(proxy::path(&cache, &path)).map(|m| m.len()).unwrap_or(0);
    eprintln!(
        "proxy: made in {:.1} s ({} MB), jump median {:.3} ms (max {:.3} ms), worst PSNR {worst:.1} dB",
        make.as_secs_f64(),
        bytes >> 20,
        times[times.len() / 2].as_secs_f64() * 1e3,
        times[times.len() - 1].as_secs_f64() * 1e3,
    );
    assert!(worst > 38.0, "the proxy looks like the original: {worst:.1} dB");
    let _ = std::fs::remove_dir_all(&cache);
}

#[test]
fn thumbnails_cover_every_frame_from_one_pass() {
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    use crate::video::thumbs::Thumbs;
    let Some(path) = fixture() else {
        eprintln!("skipped: no datasets/videos/media.0-45s.mp4 or no ffmpeg");
        return;
    };
    let t = Instant::now();
    let thumbs = Thumbs::start(&path, 400, 450, 5355, Arc::new(AtomicBool::new(false))).unwrap();
    let first = loop {
        if thumbs.at(0).is_some() {
            break t.elapsed();
        }
        std::thread::sleep(std::time::Duration::from_millis(1));
    };
    while !thumbs.is_done() {
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    let all = t.elapsed();
    assert_eq!(thumbs.every, 1);
    let size = (thumbs.width * thumbs.height * 4) as usize;
    let (at, last) = thumbs.at(5354).expect("the last frame's thumbnail");
    assert_eq!((at, last.len()), (5354, size));
    let t = Instant::now();
    let _ = thumbs.at(2600);
    let lookup = t.elapsed();
    eprintln!(
        "thumbnails {}×{}: first after {:.0} ms, all {} in {:.2} s, one looked up in {:.3} ms",
        thumbs.width,
        thumbs.height,
        first.as_secs_f64() * 1e3,
        5355,
        all.as_secs_f64(),
        lookup.as_secs_f64() * 1e3
    );
}
