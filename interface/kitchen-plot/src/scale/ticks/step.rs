//! The tick step: the smallest of the 1-2-5 series (× 10ᵏ) at least the raw step.

/// The smallest 1, 2 or 5 × 10ᵏ that is ≥ `raw` (1 for non-positive or non-finite input).
pub fn nice_step(raw: f64) -> f64 {
    if raw.is_nan() || raw <= 0.0 || !raw.is_finite() {
        return 1.0;
    }
    let mag = 10f64.powf(raw.log10().floor());
    let norm = raw / mag;
    let nice = if norm <= 1.0 {
        1.0
    } else if norm <= 2.0 {
        2.0
    } else if norm <= 5.0 {
        5.0
    } else {
        10.0
    };
    nice * mag
}
