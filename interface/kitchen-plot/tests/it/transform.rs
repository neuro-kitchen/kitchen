//! Hexagon bins and contour lines (the densities, quantiles and bandwidths are kitchen-math's,
//! tested there against R and SciPy).

use kitchen_plot::transform::{contour, hexbin};

#[test]
fn hexagons_hold_nearby_points_together() {
    let g = hexbin::HexGrid::new((0.0, 10.0), (0.0, 10.0), 10);
    assert_eq!(g.key(1.0, 1.0), g.key(1.05, 1.02));
    let bins = hexbin::counts(&[(1.0, 1.0), (1.05, 1.02), (8.0, 8.0)], &g);
    assert_eq!(bins.iter().map(|b| b.1).sum::<u32>(), 3);
    assert_eq!(g.hexagon(bins[0].0).len(), 6);
}

#[test]
fn contours_ring_a_peak() {
    // A cone peaking at the centre of a 21 × 21 grid: the half level is a closed ring
    let n = 21;
    let v: Vec<f64> = (0..n * n)
        .map(|k| {
            let (i, j) = ((k % n) as f64 - 10.0, (k / n) as f64 - 10.0);
            10.0 - (i * i + j * j).sqrt()
        })
        .collect();
    let segs = contour::segments(&v, n, n, (0.0, 21.0), (0.0, 21.0), 5.0);
    assert!(segs.len() > 20, "{} segments", segs.len());
    for [a, b] in segs {
        for (x, y) in [a, b] {
            let r = ((x - 10.5).powi(2) + (y - 10.5).powi(2)).sqrt();
            assert!((r - 5.0).abs() < 0.6, "on the ring: {r}");
        }
    }
}
