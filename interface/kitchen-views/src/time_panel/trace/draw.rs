//! Drawing a trace lane: the envelope placed by time, offsets removed, the amplitude scale
//! chosen, then traces (joined, anti-aliased spans per column) or the heat map.

use std::sync::atomic::{AtomicBool, Ordering};

use kitchen_plot::raster::Canvas;

use super::scale::{choose_scale, percentile, px_per_unit, scale_bar_value};
use super::{TraceLane, TraceMode, heatmap};
use crate::time_panel::lane::{LaneFrame, LaneRequest, blank, column_of};

/// Draws `lane` for `req`; `None` when cancelled.
pub fn draw(lane: &TraceLane, req: &LaneRequest, cancel: &AtomicBool) -> Option<LaneFrame> {
    let mut frame = blank(req);
    let rows = lane.channels.len();
    let Some(seen) = lane.source.span().intersect(&req.range) else {
        return Some(LaneFrame { frame, scale: req.scale_hint, complete: true });
    };
    let (x0, x1) = (
        column_of(seen.start, req.range, req.width).round().max(0.0) as usize,
        column_of(seen.end, req.range, req.width).round() as usize,
    );
    let (x1, w) = (x1.min(req.width as usize), req.width as usize);
    if rows == 0 || x1 <= x0 {
        return Some(LaneFrame { frame, scale: req.scale_hint, complete: true });
    }
    let env = lane.source.envelope(&lane.channels, seen, x1 - x0, cancel)?;
    if cancel.load(Ordering::Relaxed) {
        return None;
    }
    // Rows the full width, NaN where the source does not reach
    let mut values = vec![[f32::NAN, f32::NAN]; rows * w];
    let cols = env.columns.min(x1 - x0);
    for r in 0..rows.min(env.channels.len()) {
        values[r * w + x0..r * w + x0 + cols].copy_from_slice(&env.row(r)[..cols]);
    }
    if lane.remove_dc {
        remove_offsets(&mut values, rows, w);
    }
    let scale = if lane.auto_scale {
        let mut peaks: Vec<f32> =
            values.iter().filter(|v| v[0].is_finite()).map(|v| v[0].abs().max(v[1].abs())).collect();
        choose_scale(percentile(&mut peaks, 99.0).unwrap_or(0.0), req.scale_hint, lane.nominal)
    } else {
        lane.nominal
    };
    let mut canvas = frame.canvas();
    match lane.mode {
        TraceMode::Traces => traces(&mut canvas, lane, req, &values, scale),
        TraceMode::Heatmap => heatmap::draw(&mut canvas, req, &values, rows, lane.gain / (scale * 1.5)),
    }
    Some(LaneFrame { frame, scale, complete: env.complete })
}

/// Each row's offset (the midpoint of the 25th and 75th percentiles of its column midpoints:
/// robust to spikes) subtracted.
fn remove_offsets(values: &mut [[f32; 2]], rows: usize, w: usize) {
    let mut mids = Vec::with_capacity(w);
    for row in values.chunks_mut(w).take(rows) {
        mids.clear();
        mids.extend(row.iter().filter(|v| v[0].is_finite()).map(|v| 0.5 * (v[0] + v[1])));
        let (Some(q1), Some(q3)) = (percentile(&mut mids, 25.0), percentile(&mut mids, 75.0)) else { continue };
        let offset = 0.5 * (q1 + q3);
        for v in row.iter_mut() {
            v[0] -= offset;
            v[1] -= offset;
        }
    }
}

/// The span of column `x` around `center` at `k` px per unit, joined to the previous column
/// so steep edges stay connected; `None` where the row has no data.
fn column_span(row: &[[f32; 2]], x: usize, center: f32, k: f32, (lo, hi): (f32, f32)) -> Option<(f32, f32)> {
    let [mn, mx] = *row.get(x)?;
    if !mn.is_finite() {
        return None;
    }
    let (mut a, mut b) = ((center - mx * k).clamp(lo, hi), (center - mn * k).clamp(lo, hi));
    if let Some(&[pmn, pmx]) = x.checked_sub(1).and_then(|p| row.get(p))
        && pmn.is_finite()
    {
        a = a.min((center - pmn * k).clamp(lo, hi));
        b = b.max((center - pmx * k).clamp(lo, hi));
    }
    Some((a, b))
}

fn traces(canvas: &mut Canvas, lane: &TraceLane, req: &LaneRequest, values: &[[f32; 2]], scale: f32) {
    let (w, rows) = (canvas.width, lane.channels.len());
    let row_h = canvas.height as f32 / rows as f32;
    let k = px_per_unit(row_h, lane.gain, scale);
    let thickness = req.scale.max(1.0);
    let clip = (0.0, canvas.height as f32 - 1.0);
    for (r, &ch) in lane.channels.iter().enumerate() {
        let center = (r as f32 + 0.5) * row_h;
        // Dashed baseline
        let by = center.round() as usize;
        for x in (0..w).filter(|x| x % 4 != 0) {
            canvas.set(x, by, req.palette.baseline);
        }
        let color = req.palette.channel(ch);
        let row = &values[r * w..(r + 1) * w];
        for x in 0..w {
            if let Some((a, b)) = column_span(row, x, center, k, clip) {
                canvas.span_aa(x, a - thickness * 0.5, b + thickness * 0.5, color);
            }
        }
    }
    let bar = if lane.scale_bar { scale_bar_value(row_h, k) } else { 0.0 };
    if bar > 0.0 {
        let x = w.saturating_sub((12.0 * req.scale) as usize);
        let bottom = canvas.height as f32 - 6.0 * req.scale;
        let top = (bottom - bar * k).max(0.0);
        for dx in 0..(thickness as usize).max(1) {
            canvas.vline(x + dx, top as usize, bottom as usize, req.palette.text);
        }
    }
}
