//! A made-up session: an animal (a bright blob) running a loop at 30 fps for 10 s, three
//! keypoints on it, 8 channels at 2 kHz with four units' spikes, a chirp's spectrogram, two
//! marked bouts.

use std::sync::atomic::AtomicBool;

use kitchen_scene::InstanceKey;
use kitchen_time::TimeRange;
use kitchen_views::frame_view::{Keypoint, KeypointTrack, StackFrames};
use kitchen_views::time_panel::{EventTrack, MemoryTraces, RasterRow, SpectrogramSource, Spectrum};
use kitchen_views::video::VideoResult;

pub const FPS: f64 = 30.0;
pub const SECONDS: f64 = 10.0;
pub const SIZE: u32 = 160;

/// Where the animal is at `t` (px).
pub fn position(t: f64) -> (f32, f32) {
    let a = t * 0.9;
    (80.0 + 50.0 * a.cos() as f32, 80.0 + 35.0 * (2.0 * a).sin() as f32)
}

pub struct Blob;

impl StackFrames for Blob {
    fn len(&self) -> usize {
        (FPS * SECONDS) as usize
    }

    fn size(&self) -> (u32, u32) {
        (SIZE, SIZE)
    }

    fn read(&mut self, index: usize) -> VideoResult<Vec<f32>> {
        let (cx, cy) = position(index as f64 / FPS);
        let n = SIZE as usize;
        Ok((0..n * n)
            .map(|k| {
                let (x, y) = ((k % n) as f32 - cx, (k / n) as f32 - cy);
                (-(x * x + y * y) / 120.0).exp() + 0.08 * (((k * 7919 + index * 31) % 97) as f32 / 97.0)
            })
            .collect())
    }
}

/// Nose, left and right ear around the animal.
pub fn keypoints() -> KeypointTrack {
    let frames = (0..(FPS * SECONDS) as usize)
        .map(|i| {
            let (x, y) = position(i as f64 / FPS);
            [(0u64, 0.0, -9.0), (1, -6.0, 3.0), (2, 6.0, 3.0)]
                .into_iter()
                .map(|(k, dx, dy)| Keypoint { instance: InstanceKey(k), x: x + dx, y: y + dy, likelihood: 0.99 })
                .collect()
        })
        .collect();
    let (nose, left, right) = (InstanceKey(0), InstanceKey(1), InstanceKey(2));
    KeypointTrack { frames, skeleton: vec![(nose, left), (nose, right), (left, right)], min_likelihood: 0.6 }
}

/// Four units' spike times (s).
pub fn units() -> Vec<RasterRow> {
    (0..4u64)
        .map(|u| {
            let rate = 4.0 + 3.0 * u as f64;
            let times = (0..(rate * SECONDS) as usize)
                .map(|i| (i as f64 + 0.37 * ((i * 13 + u as usize * 5) % 7) as f64) / rate)
                .filter(|t| *t < SECONDS)
                .collect();
            RasterRow {
                name: format!("unit {u}"),
                ink: kitchen_plot::Ink::instance(u),
                instance: Some(InstanceKey(u)),
                times,
            }
        })
        .collect()
}

/// 8 channels of noise with the units' spikes on their channels.
pub fn traces(units: &[RasterRow]) -> MemoryTraces {
    let (rate, channels) = (2000.0, 8usize);
    let n = (rate * SECONDS) as usize;
    let mut samples: Vec<f32> =
        (0..channels * n).map(|k| 12.0 * ((((k * 2654435761) % 1000) as f32 / 1000.0) - 0.5)).collect();
    for (u, row) in units.iter().enumerate() {
        for &t in &row.times {
            let s = (t * rate) as usize;
            for (j, v) in [-40.0f32, -90.0, -30.0, 20.0, 10.0].into_iter().enumerate() {
                for ch in [2 * u, 2 * u + 1] {
                    if let Some(x) = samples.get_mut(ch * n + s + j) {
                        *x += v * if ch % 2 == 0 { 1.0 } else { 0.6 };
                    }
                }
            }
        }
    }
    MemoryTraces { samples, channels, rate, start: 0.0, unit: "µV".into() }
}

/// A chirp rising from 5 to 80 Hz over the session.
pub struct Chirp;

impl SpectrogramSource for Chirp {
    fn span(&self) -> TimeRange {
        TimeRange::new(0.0, SECONDS)
    }

    fn frequencies(&self) -> (f32, f32) {
        (0.0, 100.0)
    }

    fn spectrum(&self, range: TimeRange, columns: usize, _: &AtomicBool) -> Option<Spectrum> {
        let bins = 64;
        let mut values = Vec::with_capacity(columns * bins);
        for c in 0..columns {
            let t = range.start + (c as f64 + 0.5) / columns as f64 * (range.end - range.start);
            let f = 5.0 + 75.0 * t / SECONDS;
            for b in 0..bins {
                let fb = b as f64 / bins as f64 * 100.0;
                values.push((1e-3 + (-(fb - f).powi(2) / 20.0).exp()) as f32);
            }
        }
        Some(Spectrum { time: range, columns, bins, values, complete: true })
    }
}

/// Two bouts marked already.
pub fn bouts() -> EventTrack {
    let mut t = EventTrack::new("groom");
    t.add(2.0, 3.2);
    t.add(6.5, 7.0);
    t.selected = None;
    t
}
