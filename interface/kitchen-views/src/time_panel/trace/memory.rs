//! A signal held in memory (tests, the gallery, small derived signals), folded into envelopes.

use std::sync::atomic::{AtomicBool, Ordering};

use kitchen_scene::Envelope;
use kitchen_time::TimeRange;

use super::TraceSource;

/// `channels` channels of samples at `rate` Hz from `start` s, channel-major.
pub struct MemoryTraces {
    pub samples: Vec<f32>,
    pub channels: usize,
    pub rate: f64,
    pub start: f64,
    pub unit: String,
}

impl MemoryTraces {
    fn len(&self) -> usize {
        self.samples.len() / self.channels.max(1)
    }
}

impl TraceSource for MemoryTraces {
    fn channels(&self) -> usize {
        self.channels
    }

    fn span(&self) -> TimeRange {
        TimeRange::new(self.start, self.start + self.len() as f64 / self.rate)
    }

    fn unit(&self) -> String {
        self.unit.clone()
    }

    fn envelope(&self, channels: &[usize], range: TimeRange, columns: usize, cancel: &AtomicBool) -> Option<Envelope> {
        let n = self.len();
        let s0 = (((range.start - self.start) * self.rate).floor().max(0.0) as usize).min(n);
        let s1 = (((range.end - self.start) * self.rate).ceil().max(0.0) as usize).min(n).max(s0);
        let columns = columns.max(1);
        let mut values = vec![[f32::NAN, f32::NAN]; channels.len() * columns];
        for (r, &c) in channels.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return None;
            }
            let Some(row) = self.samples.get(c * n..(c + 1) * n) else { continue };
            for k in 0..columns {
                // Every sample lands in a column: no peak is dropped
                let (a, b) = (s0 + (s1 - s0) * k / columns, s0 + (s1 - s0) * (k + 1) / columns);
                let span = &row[a..b.max((a + 1).min(s1))];
                if let Some(&first) = span.first() {
                    values[r * columns + k] = span.iter().fold([first, first], |[lo, hi], &v| [lo.min(v), hi.max(v)]);
                }
            }
        }
        Some(Envelope {
            channels: channels.to_vec(),
            columns,
            samples: s0 as u64..s1 as u64,
            time: range,
            values,
            complete: true,
        })
    }
}
