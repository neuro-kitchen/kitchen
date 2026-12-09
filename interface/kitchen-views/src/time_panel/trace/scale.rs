//! Amplitude scales: a nominal size by unit, auto-scale with hysteresis, the scale bar.

use kitchen_plot::scale::nice_step;

/// Voltage filling a row's half-height at gain 1 when not auto-scaled: a large spike.
pub const NOMINAL_VOLTS: f64 = 80e-6;
/// The same for values that are not voltages (no natural size: auto-scale is the useful mode).
pub const NOMINAL_OTHER: f32 = 1.0;
/// Fraction of a row's half-height the nominal amplitude fills.
pub const ROW_FILL: f32 = 0.84;

/// The nominal amplitude in `unit`.
pub fn nominal_amplitude(unit: &str) -> f32 {
    let volts_per_unit = match unit {
        "V" => 1.0,
        "mV" => 1e-3,
        "µV" | "uV" => 1e-6,
        _ => return NOMINAL_OTHER,
    };
    (NOMINAL_VOLTS / volts_per_unit) as f32
}

/// Pixels per unit for a row `row_h` px tall where `nominal` units fill [`ROW_FILL`] of its
/// half-height at `gain`.
pub fn px_per_unit(row_h: f32, gain: f32, nominal: f32) -> f32 {
    row_h * 0.5 * ROW_FILL * gain / nominal.max(f32::MIN_POSITIVE)
}

/// The scale bar's value (1-2-5) about 45 % of a row tall at `k` px per unit.
pub fn scale_bar_value(row_h: f32, k: f32) -> f32 {
    if k <= 0.0 || row_h <= 0.0 { 0.0 } else { nice_step((0.45 * row_h / k) as f64) as f32 }
}

/// Auto-scale: the previous scale while the visible amplitude stays within 50–125 % of it, so
/// views do not jump; else the new amplitude.
pub fn choose_scale(amplitude: f32, hint: f32, nominal: f32) -> f32 {
    if !(amplitude.is_finite() && amplitude > 0.0) {
        return if hint > 0.0 { hint } else { nominal };
    }
    if hint > 0.0 && amplitude >= 0.5 * hint && amplitude <= 1.25 * hint { hint } else { amplitude }
}

/// The `p`-th percentile (0–100) of `v` (reordered), nearest rank; `None` when empty.
pub fn percentile(v: &mut [f32], p: f32) -> Option<f32> {
    if v.is_empty() {
        return None;
    }
    let k = (((v.len() - 1) as f32) * p / 100.0).round() as usize;
    let (_, x, _) = v.select_nth_unstable_by(k.min(v.len() - 1), f32::total_cmp);
    Some(*x)
}
