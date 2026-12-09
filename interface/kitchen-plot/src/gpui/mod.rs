//! A chart as a GPUI view: the image drawn in the background for the visible range and the
//! plot's size, the axes as text around it, wheel zoom (Shift: x only, Alt: y only), drag to
//! pan, double-click for everything, a lasso when the tool is on (Shift+drag still pans), a
//! click on a point. It tells what happened ([`ChartEvent`]); the app decides what it means.

pub mod element;
pub mod input;
pub mod render_task;
pub mod view;

pub use element::{hsla, to_image};
pub use view::{ChartEvent, ChartView, Tool};
