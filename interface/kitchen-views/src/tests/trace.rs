use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use kitchen_plot::Palette;
use kitchen_scene::Selection;
use kitchen_time::TimeRange;

use crate::time_panel::axis::{format_time, time_labels};
use crate::time_panel::lane::{Lane, LaneRequest};
use crate::time_panel::trace::scale::{choose_scale, nominal_amplitude, percentile};
use crate::time_panel::{MemoryTraces, RasterLane, RasterRow, TraceLane, TraceSource};

fn source() -> Arc<MemoryTraces> {
    // Two channels at 1 kHz for 2 s; a spike of 500 on channel 1 at 1.0 s
    let mut samples = vec![0.0f32; 4000];
    samples[2000 + 1000] = 500.0;
    Arc::new(MemoryTraces { samples, channels: 2, rate: 1000.0, start: 0.0, unit: "µV".into() })
}

fn request(range: TimeRange) -> LaneRequest {
    LaneRequest {
        range,
        width: 200,
        height: 100,
        scale: 1.0,
        palette: Palette::DARK,
        selection: Arc::new(Selection::default()),
        scale_hint: 0.0,
    }
}

#[test]
fn envelopes_keep_every_peak() {
    let s = source();
    let e = s.envelope(&[1], TimeRange::new(0.0, 2.0), 10, &AtomicBool::new(false)).unwrap();
    assert_eq!(e.values.iter().map(|v| v[1]).fold(f32::MIN, f32::max), 500.0);
    assert_eq!(s.span(), TimeRange::new(0.0, 2.0));
}

#[test]
fn a_trace_lane_draws_its_spike_and_leaves_the_rest_empty() {
    let lane = Lane::Trace(TraceLane::new(source()));
    // The window runs past the signal's end: those columns stay background
    let out =
        lane.job(TimeRange::new(0.0, 4.0)).draw(&request(TimeRange::new(0.0, 4.0)), &AtomicBool::new(false)).unwrap();
    assert!(out.complete && out.scale > 0.0);
    let bg = Palette::DARK.background;
    let column = |x: u32| {
        (0..100)
            .filter(|&y| out.frame.at(x, y) != Some(bg) && out.frame.at(x, y) != Some(Palette::DARK.baseline))
            .count()
    };
    assert!(column(50) > 5, "the spike at 1 s is drawn tall");
    assert_eq!(column(150), 0, "past the signal: nothing");
    assert_eq!(lane.row_labels().len(), 2);
}

#[test]
fn a_raster_lane_draws_its_rows() {
    let row =
        RasterRow { name: "u1".into(), ink: kitchen_plot::Ink::instance(1), instance: None, times: vec![0.5, 1.5] };
    let lane = Lane::Raster(RasterLane::new(vec![row], None));
    let out =
        lane.job(TimeRange::new(0.0, 2.0)).draw(&request(TimeRange::new(0.0, 2.0)), &AtomicBool::new(false)).unwrap();
    assert_ne!(out.frame.at(50, 50), Some(Palette::DARK.background));
    assert_eq!(out.frame.at(100, 50), Some(Palette::DARK.background));
}

#[test]
fn scales_hold_while_the_data_fits() {
    assert_eq!(choose_scale(90.0, 100.0, 80.0), 100.0);
    assert_eq!(choose_scale(300.0, 100.0, 80.0), 300.0);
    assert_eq!(choose_scale(f32::NAN, 0.0, 80.0), 80.0);
    assert_eq!(nominal_amplitude("µV"), 80.0);
    assert_eq!(nominal_amplitude("AU"), 1.0);
    assert_eq!(percentile(&mut [3.0, 1.0, 2.0], 50.0), Some(2.0));
}

#[test]
fn time_labels_read_as_times() {
    let l = time_labels(TimeRange::new(0.0, 10.0), 5);
    assert_eq!(l.first().map(|l| l.text.as_str()), Some("0"));
    assert_eq!(format_time(3723.5, 1), "1:02:03.5");
    assert_eq!(format_time(12.25, 2), "12.25");
}
