//! A pointer on a chart: the mark under it, the marks a lasso holds, and the selection they
//! make. All of it works on data, without a window, so it is tested as is.

pub mod hit;
pub mod index;
pub mod lasso;
pub mod polygon;
pub mod select;

pub use hit::{Hit, nearest};
pub use index::PointIndex;
pub use lasso::Lasso;
pub use polygon::inside;
pub use select::{rows_of, selected_of};
