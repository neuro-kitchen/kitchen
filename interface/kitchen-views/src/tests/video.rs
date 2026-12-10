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
