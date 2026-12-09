//! Moving a range with the pointer (drag).

use super::range::Range2;

/// The range after dragging from fractions `start` to `now` of the plot (`fy` from the top),
/// `r0` the range when the drag began: the data under the pointer stays under it.
pub fn pan(r0: Range2, start: (f32, f32), now: (f32, f32)) -> Range2 {
    let (dx, dy) = (now.0 - start.0, now.1 - start.1);
    let (sx, sy) = (r0.x.1 - r0.x.0, r0.y.1 - r0.y.0);
    Range2 { x: (r0.x.0 - dx * sx, r0.x.1 - dx * sx), y: (r0.y.0 + dy * sy, r0.y.1 + dy * sy) }
}
