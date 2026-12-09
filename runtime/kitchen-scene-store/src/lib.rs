//! The scene store: a scene's data opened on demand, answering what views ask (kitchen-scene's
//! queries) at the resolution they draw. Runtime side: views reach it through the runtime's
//! client, in-process on a desktop, over the wire from a page.
//!
//! - [`source`]: [`DenseSource`], the trait every series is read through; the standard's fast
//!   paths ([`source::raw`] `.bin` + JSON sidecar, [`source::zarr`] 2D Zarr), and
//!   [`source::MemorySignal`]. An app with its own readers implements the trait and hands the
//!   store its source ([`Store::give_source`]).
//! - [`lod`]: level of detail: min/max folds, pipelined reading, min/max pyramids and their
//!   background builder (moved from dsp-kitchen's `dspk::view`, 2026-12-07; pyramid files are
//!   compatible).
//! - [`query`]: [`Store`]: entities opened once, queries answered ([`Answer`]).

pub mod error;
pub mod lod;
pub mod query;
pub mod source;

pub use error::{StoreError, StoreResult};
pub use query::{Answer, Envelope, Frames, Rows, Samples, Store};
pub use source::{DenseShape, DenseSource, MemoryOrder, MemorySignal, RawSignal};
