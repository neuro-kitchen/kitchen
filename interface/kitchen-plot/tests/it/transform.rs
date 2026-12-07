//! Against R and SciPy: bw.nrd0, quantile(type = 7), ecdf, density's area.

use kitchen_plot::transform::{bandwidth, contour, ecdf, hexbin, kde, quantiles};

#[test]
fn silverman_matches_r_bw_nrd0() {
    // R: bw.nrd0(1:10) = 1.719286
    let x: Vec<f64> = (1..=10).map(f64::from).collect();
    assert!((bandwidth::silverman(&x) - 1.719_286).abs() < 1e-5);
    // SciPy: gaussian_kde(1..10).factor * std(ddof=1) = 10^-0.2 * 3.02765 = 1.910310
    assert!((bandwidth::scott(&x) - 1.910_310).abs() < 1e-5);
}

#[test]
fn quantiles_are_type_seven() {
    // numpy.quantile([2,4,4,4,5,5,7,9], [0, .25, .5, .9, 1])
    let x = [2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0];
    for (p, want) in [(0.0, 2.0), (0.25, 4.0), (0.5, 4.5), (0.9, 7.6), (1.0, 9.0)] {
        assert!((quantiles::quantile_sorted(&x, p) - want).abs() < 1e-12, "p {p}");
    }
    assert!(quantiles::quantile_sorted(&[], 0.5).is_nan());
    let b = quantiles::box_stats(&[1.0, 2.0, 3.0, 4.0, 100.0]).unwrap();
    assert_eq!((b.low, b.high, b.outliers), (1.0, 4.0, vec![100.0]));
}

#[test]
fn densities_integrate_to_one() {
    let x = [1.0, 2.0, 2.5, 3.0, 7.0];
    let bw = bandwidth::silverman(&x);
    let (lo, hi) = kde::support(&x, bw);
    let d = kde::gaussian(&x, bw, lo, hi, 512);
    let area: f64 = d.iter().map(|p| p.1).sum::<f64>() * (hi - lo) / 511.0;
    assert!((area - 1.0).abs() < 0.01, "area {area}");
    let grid = kde::gaussian_2d(&[(0.0, 0.0), (1.0, 1.0)], (0.3, 0.3), (-2.0, 3.0), (-2.0, 3.0), 50, 50);
    let area2: f64 = grid.iter().sum::<f64>() * 0.1 * 0.1;
    assert!((area2 - 1.0).abs() < 1e-6, "{area2}");
}

#[test]
fn ecdf_steps_through_ties() {
    let s = ecdf::steps(&[1.0, 2.0, 2.0, 3.0]);
    assert_eq!(s.first(), Some(&(1.0, 0.0)));
    assert_eq!(s.last(), Some(&(3.0, 1.0)));
    assert!(s.contains(&(2.0, 0.75)));
    assert_eq!(ecdf::at(&[1.0, 2.0, 2.0, 3.0], 2.0), 0.75);
}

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
    let v: Vec<f64> = (0..n * n).map(|k| { let (i, j) = ((k % n) as f64 - 10.0, (k / n) as f64 - 10.0); 10.0 - (i * i + j * j).sqrt() }).collect();
    let segs = contour::segments(&v, n, n, (0.0, 21.0), (0.0, 21.0), 5.0);
    assert!(segs.len() > 20, "{} segments", segs.len());
    for [a, b] in segs {
        for (x, y) in [a, b] {
            let r = ((x - 10.5).powi(2) + (y - 10.5).powi(2)).sqrt();
            assert!((r - 5.0).abs() < 0.6, "on the ring: {r}");
        }
    }
}
