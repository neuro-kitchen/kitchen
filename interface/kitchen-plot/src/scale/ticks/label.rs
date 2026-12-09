//! Short tick labels: `0.5`, `12`, `1500`, `12k`, `3e-4`.

pub fn tick_label(v: f32) -> String {
    let a = v.abs();
    let trimmed = |s: String| s.trim_end_matches('0').trim_end_matches('.').to_string();
    if a == 0.0 {
        "0".into()
    } else if a >= 10_000.0 {
        format!("{:.0}k", v / 1000.0)
    } else if a >= 100.0 {
        format!("{v:.0}")
    } else if a >= 1.0 {
        trimmed(format!("{v:.2}"))
    } else if a >= 0.001 {
        trimmed(format!("{v:.4}"))
    } else {
        format!("{v:.0e}")
    }
}
