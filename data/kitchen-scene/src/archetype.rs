//! Archetypes: what an entity is drawn as, the components it carries, and the contract types it
//! can come from. A view lists the archetypes it can draw; the scene offers it the entities that
//! are one.

use kitchen_time::TimeMode;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::components::Component;

/// What an entity is drawn as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Archetype {
    /// Sampled values on channels over time (a recording, a filtered band, a calcium trace).
    Series,
    /// Points in time, per instance (spikes per unit, stimuli, TTLs).
    Events,
    /// Intervals with a class or label (behaviour bouts, trials, sleep stages).
    Intervals,
    /// Points in 2D or 3D with values (a scatter, an embedding, cell centroids).
    Points,
    /// Positions of named parts per frame, with confidence (pose tracking: DeepLabCut, SLEAP).
    Keypoints,
    /// One image (a plane, a mosaic).
    Image,
    /// Frames of images over time or depth (calcium imaging, a z-stack).
    ImageStack,
    /// A video with exact frame times.
    Video,
    /// An integer per pixel: objects (cells, ROIs).
    Segmentation,
    /// Rows and named columns, with or without time.
    Table,
}

impl Archetype {
    /// Every archetype.
    pub const ALL: [Archetype; 10] = [
        Archetype::Series,
        Archetype::Events,
        Archetype::Intervals,
        Archetype::Points,
        Archetype::Keypoints,
        Archetype::Image,
        Archetype::ImageStack,
        Archetype::Video,
        Archetype::Segmentation,
        Archetype::Table,
    ];

    /// Components it must have.
    pub fn required(&self) -> &'static [Component] {
        use Component::*;
        match self {
            Archetype::Series => &[Time, Channel, Value],
            Archetype::Events => &[Time],
            Archetype::Intervals => &[Time, End],
            Archetype::Points => &[Position2d],
            Archetype::Keypoints => &[Time, Instance, Position2d],
            Archetype::Image => &[Pixels],
            Archetype::ImageStack => &[Time, Pixels],
            Archetype::Video => &[Time, Frame],
            Archetype::Segmentation => &[Pixels, Instance],
            Archetype::Table => &[],
        }
    }

    /// Components it may have.
    pub fn optional(&self) -> &'static [Component] {
        use Component::*;
        match self {
            Archetype::Series => &[Label],
            Archetype::Events => &[Instance, Channel, Value, Label, Class],
            Archetype::Intervals => &[Instance, Label, Class],
            Archetype::Points => &[Time, Position3d, Instance, Value, Color, Label, Class],
            Archetype::Keypoints => &[Confidence, Position3d, Label],
            Archetype::Image => &[Channel],
            Archetype::ImageStack => &[Channel],
            Archetype::Video => &[],
            Archetype::Segmentation => &[Time, Label, Class],
            Archetype::Table => &[Time, Instance, Value, Label, Class],
        }
    }

    /// The contract types (kitchen-contract's shared types) it is read from.
    pub fn contract_types(&self) -> &'static [&'static str] {
        match self {
            Archetype::Series => &["signal"],
            Archetype::Events => &["events", "table"],
            Archetype::Intervals => &["region", "table", "events"],
            Archetype::Points => &["table"],
            Archetype::Keypoints => &["table"],
            Archetype::Image => &["image"],
            Archetype::ImageStack => &["image"],
            Archetype::Video => &["video"],
            Archetype::Segmentation => &["labels", "mask"],
            Archetype::Table => &["table"],
        }
    }

    /// How a new view of it follows the clock, unless set otherwise.
    pub fn default_mode(&self) -> TimeMode {
        match self {
            Archetype::Series | Archetype::Events | Archetype::Intervals => TimeMode::Visible,
            Archetype::Keypoints | Archetype::Video | Archetype::ImageStack => TimeMode::AtCursor,
            Archetype::Points | Archetype::Image | Archetype::Segmentation | Archetype::Table => TimeMode::Static,
        }
    }

    /// Whether `component` belongs to it.
    pub fn allows(&self, component: Component) -> bool {
        self.required().contains(&component) || self.optional().contains(&component)
    }
}
