//! Distributions and comparisons of groups.

pub mod bar;
pub mod box_plot;
pub mod ecdf;
pub mod error_bars;
pub mod heatmap;
pub mod histogram;
pub mod kde;
pub mod stacked;
pub mod violin;

pub use bar::bar;
pub use box_plot::box_plot;
pub use ecdf::ecdf;
pub use error_bars::{Spread, error_bars};
pub use heatmap::matrix;
pub use histogram::histogram;
pub use kde::kde;
pub use stacked::histogram_stacked;
pub use violin::violin;
