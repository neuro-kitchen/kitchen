//! The axes as text over the image: what to write and where, so a view lays it out sharp at
//! any size (nothing here draws).

pub mod labels;
pub mod layout;

pub use labels::{AxisLabels, Label, labels};
pub use layout::Margins;
