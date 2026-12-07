//! The numbers charts are drawn from: densities, cumulative distributions, quantiles, hexagon
//! bins, contour lines. Pure host code, nothing drawn; tested against R / SciPy values.

pub mod bandwidth;
pub mod contour;
pub mod ecdf;
pub mod hexbin;
pub mod kde;
pub mod quantiles;

/// The finite values of `values`, ascending.
pub fn sorted_finite(values: &[f64]) -> Vec<f64> {
    let mut v: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    v.sort_by(f64::total_cmp);
    v
}
