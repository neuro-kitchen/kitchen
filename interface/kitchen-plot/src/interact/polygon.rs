//! Whether a point is inside a polygon (ray casting; fewer than 3 points hold nothing).

pub fn inside(p: (f32, f32), polygon: &[(f32, f32)]) -> bool {
    if polygon.len() < 3 {
        return false;
    }
    let mut on = false;
    let mut j = polygon.len() - 1;
    for i in 0..polygon.len() {
        let ((xi, yi), (xj, yj)) = (polygon[i], polygon[j]);
        if (yi > p.1) != (yj > p.1) && p.0 < (xj - xi) * (p.1 - yi) / (yj - yi) + xi {
            on = !on;
        }
        j = i;
    }
    on
}

/// The bounding box of `polygon`: `((x0, x1), (y0, y1))`.
pub fn bounds(polygon: &[(f32, f32)]) -> ((f32, f32), (f32, f32)) {
    polygon
        .iter()
        .fold(((f32::INFINITY, f32::NEG_INFINITY), (f32::INFINITY, f32::NEG_INFINITY)), |((a, b), (c, d)), p| {
            ((a.min(p.0), b.max(p.0)), (c.min(p.1), d.max(p.1)))
        })
}
