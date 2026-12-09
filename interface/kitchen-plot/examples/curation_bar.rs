//! The row 4 bar: Curation's frame and lasso on a sorted recording's worth of spikes.
//!
//! A million spikes of 20 units as an amplitude-over-time scatter: the frame drawn at a
//! 1200 × 600 plot (× 1.5), and a lasso's spikes found through the index; against the lasso as
//! dsp-kitchen ran it (every spike tested). Median of 5.
//!
//! `cargo run --profile validate -p kitchen-plot --example curation_bar`

use std::time::Instant;

use kitchen_plot::charts::{XyGroup, series};
use kitchen_plot::interact::inside;
use kitchen_plot::{ChartGrid, GridView as _, Ink, Palette, PointIndex, Rows, draw};

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v[v.len() / 2]
}

fn main() {
    let (units, per) = (20u64, 50_000usize);
    let groups: Vec<XyGroup> = (0..units)
        .map(|u| {
            let pts = (0..per)
                .map(|i| {
                    let t = i as f32 / per as f32 * 1800.0;
                    let noise = ((i as u64 * 2654435761 + u * 97) % 1000) as f32 / 1000.0 - 0.5;
                    (t, -40.0 - 6.0 * u as f32 + 12.0 * noise)
                })
                .collect();
            XyGroup::new(Ink::instance(u), pts).with_rows(Rows::of(None, (0..per as u64).collect()))
        })
        .collect();
    let chart = series::amplitude(groups, "amplitude (µV)").unwrap();
    let grid = ChartGrid::one(chart.clone());
    let view = grid.full();
    let (w, h) = (1800, 900);
    let draws: Vec<f64> = (0..5)
        .map(|_| {
            let t = Instant::now();
            let f = draw(&grid, &view, w, h, &Palette::DARK, 1.5);
            std::hint::black_box(f);
            t.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    let t = Instant::now();
    let index = PointIndex::of(&chart);
    let build = t.elapsed().as_secs_f64() * 1e3;
    // A lasso around a fifth of the time and two units' amplitudes
    let polygon = [(600.0, -95.0), (960.0, -95.0), (960.0, -80.0), (600.0, -80.0)];
    let lassos: Vec<f64> = (0..5)
        .map(|_| {
            let t = Instant::now();
            std::hint::black_box(index.in_polygon(&polygon));
            t.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    let scans: Vec<f64> = (0..5)
        .map(|_| {
            let t = Instant::now();
            let n = chart
                .layers
                .iter()
                .filter_map(|l| match l {
                    kitchen_plot::Layer::Points(p) => Some(p.points.iter().filter(|&&q| inside(q, &polygon)).count()),
                    _ => None,
                })
                .sum::<usize>();
            std::hint::black_box(n);
            t.elapsed().as_secs_f64() * 1e3
        })
        .collect();
    let found = index.in_polygon(&polygon).len();
    println!("{} spikes, {units} units; frame {w} × {h}", units as usize * per);
    println!("draw:  {:.1} ms median of 5", median(draws));
    println!("index: {build:.1} ms (once per chart)");
    println!(
        "lasso: {:.2} ms through the index ({found} spikes); {:.2} ms testing every spike (dsp-kitchen's way)",
        median(lassos),
        median(scans)
    );
}
