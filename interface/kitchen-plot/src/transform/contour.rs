//! Contour lines of a grid of values (marching squares), as segments.

/// The segments where `values` (`nx × ny`, row-major, row 0 at y's low end, cell centres
/// spanning `x × y`) cross `level`.
pub fn segments(
    values: &[f64],
    nx: usize,
    ny: usize,
    x: (f64, f64),
    y: (f64, f64),
    level: f64,
) -> Vec<[(f32, f32); 2]> {
    if nx < 2 || ny < 2 || values.len() < nx * ny {
        return Vec::new();
    }
    let (dx, dy) = ((x.1 - x.0) / nx as f64, (y.1 - y.0) / ny as f64);
    let pos = |i: usize, j: usize| (x.0 + (i as f64 + 0.5) * dx, y.0 + (j as f64 + 0.5) * dy);
    let v = |i: usize, j: usize| values[j * nx + i];
    // Where the level crosses the edge from corner a to corner b
    let cross = |(pa, va): ((f64, f64), f64), (pb, vb): ((f64, f64), f64)| {
        let t = if vb != va { (level - va) / (vb - va) } else { 0.5 };
        ((pa.0 + t * (pb.0 - pa.0)) as f32, (pa.1 + t * (pb.1 - pa.1)) as f32)
    };
    let mut out = Vec::new();
    for j in 0..ny - 1 {
        for i in 0..nx - 1 {
            // Corners counter-clockwise from the bottom left
            let c = [
                (pos(i, j), v(i, j)),
                (pos(i + 1, j), v(i + 1, j)),
                (pos(i + 1, j + 1), v(i + 1, j + 1)),
                (pos(i, j + 1), v(i, j + 1)),
            ];
            let case = c.iter().enumerate().fold(0u8, |acc, (k, &(_, val))| acc | (((val >= level) as u8) << k));
            // The edges (corner pairs) each case's lines join
            let e = |k: usize| cross(c[k], c[(k + 1) % 4]);
            let pairs: &[(usize, usize)] = match case {
                0 | 15 => &[],
                1 | 14 => &[(3, 0)],
                2 | 13 => &[(0, 1)],
                3 | 12 => &[(3, 1)],
                4 | 11 => &[(1, 2)],
                6 | 9 => &[(0, 2)],
                7 | 8 => &[(2, 3)],
                // Saddles: split by the centre's value
                5 | 10 => {
                    let centre = (c[0].1 + c[1].1 + c[2].1 + c[3].1) / 4.0;
                    if (centre >= level) == (case == 5) { &[(3, 2), (0, 1)] } else { &[(3, 0), (1, 2)] }
                }
                _ => &[],
            };
            out.extend(pairs.iter().map(|&(a, b)| [e(a), e(b)]));
        }
    }
    out
}
