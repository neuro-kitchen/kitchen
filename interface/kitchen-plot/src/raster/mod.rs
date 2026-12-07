//! Charts drawn on the CPU into a frame, on a background thread: the plot areas only (the axes
//! are text over the image, [`crate::axes`]).

pub mod canvas;
pub mod draw;
pub mod frame;
pub mod marks;
pub mod palette;
pub mod pixel;

pub use canvas::Canvas;
pub use draw::draw;
pub use frame::Frame;
pub use palette::Palette;
pub use pixel::Pixel;
