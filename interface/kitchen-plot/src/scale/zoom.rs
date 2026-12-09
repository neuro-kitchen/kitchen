//! Zooming a range around a point (the wheel).

use super::range::Range2;

/// Zoom per pixel of wheel movement.
pub const ZOOM_PER_PX: f32 = 0.003;

/// `r` zoomed by `factor` (< 1: closer) around the fraction `at` of it.
pub fn zoom(r: (f32, f32), factor: f32, at: f32) -> (f32, f32) {
    let span = (r.1 - r.0) * factor;
    let a = r.0 + (r.1 - r.0) * at - span * at;
    (a, a + span)
}

/// `view` zoomed by `factor` around fractions `(fx, fy)` of the plot (`fy` from the top), on
/// x, on y, or both.
pub fn zoom_view(view: Range2, factor: f32, (fx, fy): (f32, f32), x: bool, y: bool) -> Range2 {
    Range2 {
        x: if x { zoom(view.x, factor, fx) } else { view.x },
        y: if y { zoom(view.y, factor, 1.0 - fy) } else { view.y },
    }
}
