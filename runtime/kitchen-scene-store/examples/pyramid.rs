//! Times building the whole min/max pyramid of a raw recording in memory: the bar against
//! dsp-kitchen's `dspk open --pyramid` (same file, same base, same block size).
//!
//! `cargo run --profile validate -p kitchen-scene-store --example pyramid -- <file.bin> [runs]`

use std::path::PathBuf;
use std::time::Instant;

use kitchen_scene_store::lod::{MEMORY_BASE, Pyramid};
use kitchen_scene_store::{DenseSource, RawSignal};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = PathBuf::from(args.next().ok_or("usage: pyramid <file.bin> [runs]")?);
    let runs: usize = args.next().map_or(Ok(3), |r| r.parse())?;
    let rec = RawSignal::open(&path)?;
    let s = rec.shape().clone();
    println!("{}: {} channels × {} samples, {} at {} Hz", path.display(), s.channels, s.samples, s.dtype, s.rate);
    let mut times = Vec::new();
    for run in 0..runs {
        let t = Instant::now();
        let pyramid = Pyramid::in_memory(&rec, MEMORY_BASE)?;
        let done = pyramid.fill(&rec, 0, s.samples, 1 << 22, || false)?;
        let secs = t.elapsed().as_secs_f64();
        assert!(done && pyramid.is_complete());
        println!("run {run}: {secs:.2} s ({:.0} Msamples/s)", s.channels as f64 * s.samples as f64 / secs / 1e6);
        times.push(secs);
    }
    times.sort_by(f64::total_cmp);
    let median = times[times.len() / 2];
    println!(
        "Pyramid: whole recording in {median:.2} s median of {runs} ({:.0} Msamples/s, {:.1}x real time)",
        s.channels as f64 * s.samples as f64 / median / 1e6,
        s.samples as f64 / s.rate / median
    );
    Ok(())
}
