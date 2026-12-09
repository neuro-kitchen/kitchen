//! Axis ticks at round values (1-2-5 × 10ᵏ) and their labels. dsp-kitchen had two copies
//! (Curation's and the traces'): both are these.

pub mod label;
pub mod step;

pub use label::tick_label;
pub use step::nice_step;

/// About `n` round tick values within `r`.
pub fn ticks(r: (f32, f32), n: usize) -> Vec<f32> {
    let span = (r.1 - r.0).abs();
    if !(span > 0.0) || !span.is_finite() {
        return Vec::new();
    }
    let step = nice_step((span / n.max(1) as f32) as f64) as f32;
    let first = (r.0.min(r.1) / step).ceil() * step;
    (0..=n * 3).map(|i| first + i as f32 * step).take_while(|v| *v <= r.0.max(r.1) + step * 1e-3).collect()
}

/// Tick positions over `[min, max]` for about `target` labels, and the decimals they need.
pub fn ticks_with_decimals(min: f64, max: f64, target: usize) -> (Vec<f64>, usize) {
    let span = (max - min).max(1e-12);
    let step = nice_step(span / target.max(2) as f64);
    let decimals = (-step.log10().floor()).max(0.0) as usize;
    let first = (min / step).ceil() as i64;
    // At most a few dozen: `target` is a count of labels on screen
    let values = (first..).map(|i| i as f64 * step).take_while(|&v| v <= max + 1e-12).take(64).collect();
    (values, decimals)
}
