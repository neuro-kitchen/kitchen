//! The numbers charts are drawn from. Densities, cumulative distributions, quantiles and
//! bandwidths are kitchen-math's (`stats::describe`, one copy for every app); hexagon bins and
//! contour lines are drawing geometry and live here. Pure host code, nothing drawn.

pub mod contour;
pub mod hexbin;

pub use kitchen_math::stats::describe::density as kde;
pub use kitchen_math::stats::describe::{bandwidth, ecdf, quantiles, sorted_finite};
