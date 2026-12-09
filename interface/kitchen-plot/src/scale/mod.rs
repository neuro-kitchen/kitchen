//! From data to pixels and back: the visible range, a grid's cells, zoom and pan, ticks.

pub mod cell;
pub mod pan;
pub mod range;
pub mod ticks;
pub mod transform;
pub mod zoom;

pub use cell::{CELL_GAP, GridView, Rect, cell_rects};
pub use pan::pan;
pub use range::Range2;
pub use ticks::{nice_step, tick_label, ticks, ticks_with_decimals};
pub use transform::Transform;
pub use zoom::{ZOOM_PER_PX, zoom, zoom_view};
