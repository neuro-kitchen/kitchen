//! The neuro-kitchen scene: what a workspace shows and how it lines up in time. Plain data
//! (serde, JSON Schema), no I/O, nothing drawn: the store (kitchen-scene-store) reads and
//! answers, the views draw, the wire carries these types between them.
//!
//! - [`ids`]: [`EntityPath`], [`EntityId`] and [`RowId`] (UUIDv7), [`InstanceKey`].
//! - [`components`]: [`Component`]: the named fields data is drawn from.
//! - [`archetype`]: [`Archetype`]: what an entity is drawn as, from which contract types.
//! - [`manifest`]: [`Scene`] (`scene.json`): entities, where their data is, their time.
//! - [`query`]: [`SceneQuery`]: what a view asks for.
//! - [`selection`]: [`Selection`]: what is selected, shared by every view of a workspace.
//!
//! Model and words follow Rerun's (entity paths, instances, timelines, latest-at and range
//! queries), on neuro-kitchen's standards: data in Zarr, Parquet and video files, described by
//! the contract's types and results.

pub mod archetype;
pub mod components;
pub mod envelope;
pub mod ids;
pub mod manifest;
pub mod query;
pub mod selection;

pub use archetype::Archetype;
pub use components::{Component, Interpolation};
pub use envelope::Envelope;
pub use ids::{EntityId, EntityPath, InstanceKey, RowId};
pub use manifest::{EntityEntry, Problem, SCENE_VERSION, Scene, SceneError, Storage, TimeSource};
pub use query::{Resolution, SceneQuery};
pub use selection::{Selected, Selection};
