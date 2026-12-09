//! The row 5 bar: drawing the time panel's trace lanes at a full-width window, the envelope
//! given (what the store's pyramid answers), so the drawing alone is timed: 385 channels as a
//! heat map and 32 as traces, 1800 × 900 px. Median of 9; the frame budget is 16 ms.
//!
//! `cargo run --profile validate -p kitchen-views --example lane_bar`

use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::Instant;

use kitchen_plot::Palette;
use kitchen_scene::{Envelope, Selection};
use kitchen_time::TimeRange;
use kitchen_views::time_panel::lane::{Lane, LaneRequest};
use kitchen_views::time_panel::{TraceLane, TraceMode, TraceSource};

/// An envelope ready: noise with spikes, as a pyramid level answers.
struct Ready {
    channels: usize,
}

impl TraceSource for Ready {
    fn channels(&self) -> usize {
        self.channels
    }

    fn span(&self) -> TimeRange {
        TimeRange::new(0.0, 45.0)
    }

    fn unit(&self) -> String {
        "µV".into()
    }

    fn envelope(&self, channels: &[usize], range: TimeRange, columns: usize, _: &AtomicBool) -> Option<Envelope> {
        let values = (0..channels.len() * columns)
            .map(|k| {
                let n = ((k * 2654435761) % 1000) as f32 / 1000.0;
                let spike = if k % 97 == 0 { -120.0 } else { 0.0 };
                [-20.0 * n + spike, 20.0 * n]
            })
            .collect();
        Some(Envelope { channels: channels.to_vec(), columns, samples: 0..1, time: range, values, complete: true })
    }
}

fn time(lane: &Lane, req: &LaneRequest) -> f64 {
    let mut runs: Vec<f64> = (0..9)
        .map(|_| {
            let t = Instant::now();
            std::hint::black_box(lane.job(req.range).draw(req, &AtomicBool::new(false)));
            t.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    runs.sort_by(f64::total_cmp);
    runs[4]
}

fn main() {
    let range = TimeRange::new(0.0, 45.0);
    let req = LaneRequest {
        range,
        width: 1800,
        height: 900,
        scale: 1.5,
        palette: Palette::DARK,
        selection: Arc::new(Selection::default()),
        scale_hint: 0.0,
    };
    let mut heat = TraceLane::new(Arc::new(Ready { channels: 385 }));
    heat.mode = TraceMode::Heatmap;
    let traces = TraceLane::new(Arc::new(Ready { channels: 32 }));
    println!("heat map, 385 channels: {:.1} ms", time(&Lane::Trace(heat), &req));
    println!("traces, 32 channels:    {:.1} ms", time(&Lane::Trace(traces), &req));
}
