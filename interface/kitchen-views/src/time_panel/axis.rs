//! The time axis: round times across the visible window, at fractions of the lanes' width.

use kitchen_plot::axes::Label;
use kitchen_plot::scale::ticks_with_decimals;
use kitchen_time::TimeRange;

/// Labels for about `target` ticks over `range` (seconds; minutes and hours past an hour).
pub fn time_labels(range: TimeRange, target: usize) -> Vec<Label> {
    let (values, decimals) = ticks_with_decimals(range.start, range.end, target);
    let len = (range.end - range.start).max(1e-12);
    values
        .into_iter()
        .map(|t| Label { at: ((t - range.start) / len) as f32, text: format_time(t, decimals) })
        .filter(|l| (0.0..=1.0).contains(&l.at))
        .collect()
}

/// `12.5`, `1:02:03` past an hour (with the tick's decimals on the seconds).
pub fn format_time(t: f64, decimals: usize) -> String {
    if t.abs() < 3600.0 {
        return format!("{t:.decimals$}");
    }
    let sign = if t < 0.0 { "-" } else { "" };
    let a = t.abs();
    let (h, m, s) = ((a / 3600.0).floor(), ((a % 3600.0) / 60.0).floor(), a % 60.0);
    let width = if decimals > 0 { decimals + 3 } else { 2 };
    format!("{sign}{h:.0}:{m:02.0}:{s:0width$.decimals$}")
}
