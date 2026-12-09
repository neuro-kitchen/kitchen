//! Live plots: what dsp-kitchen's Curation charts are, for every app.
//!
//! A chart is data ([`model`]): layers (lines, points, bars, markers, heat maps, areas, polygons,
//! rules) in the data's own units (ms, µV, counts, µm), colours by what they mean ([`Ink`]: an
//! instance, the unsorted, the grid), the extent of its data, and for points the rows they come
//! from ([`Rows`]). Builders ([`charts`]) turn data into charts: statistics (histogram, KDE, ECDF,
//! box, violin, bars, error bars, matrix heat map), xy (scatter, line, area, hexbin, contour),
//! series (amplitude over time, raster, PSTH) and spatial ones (trajectory, place map, probe
//! layout); the numbers they need are in [`transform`].
//!
//! Drawing ([`raster`]) is on the CPU into a [`Frame`] on a background thread, for the visible
//! range ([`scale`]); the axes ([`axes`]) are text laid over the image so they stay sharp.
//! [`interact`] maps a pointer to the nearest mark and a lasso to the marks inside it, and
//! those to the shared [`kitchen_scene::Selection`]. [`time`] says which rows a chart bound to
//! time shows. With the `gpui` feature, [`gpui::ChartView`] is all of it as a view.
//!
//! Which plots a table can have, and the columns each takes, is the [`catalog`] (garnish's list,
//! shared); [`table`] draws a table's rows as any of them kitchen-plot draws live. Static
//! figures for papers (SVG, PDF) are lienzo's.

pub mod axes;
pub mod catalog;
pub mod charts;
pub mod interact;
pub mod model;
pub mod raster;
pub mod scale;
pub mod table;
pub mod time;
pub mod transform;

#[cfg(feature = "gpui")]
pub mod gpui;

pub use interact::{Hit, PointIndex};
pub use model::{Axis, Chart, ChartGrid, Ink, Layer, Rows};
pub use raster::{Frame, Palette, Pixel, draw};
pub use scale::{GridView, Range2};
