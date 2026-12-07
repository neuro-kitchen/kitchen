//! Charts as data: they travel as JSON (a server makes them, a page or the app draws them).

pub mod chart;
pub mod encoding;
pub mod grid;
pub mod ink;
pub mod layer;
pub mod rows;

pub use chart::Chart;
pub use encoding::{Channel, Encoding};
pub use grid::ChartGrid;
pub use ink::Ink;
pub use layer::{Axis, Layer};
pub use rows::Rows;
