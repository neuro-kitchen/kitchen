//! Components: the named fields an entity's data is drawn from. A store maps each to a column
//! of a table or an axis of an array; a view asks for the ones it draws. Values keep their
//! stored dtype: a component names a meaning, not a type.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// How a value is read between two items.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Interpolation {
    /// The last value holds until the next (a frame, a label, a state).
    Step,
    /// Values are joined by lines (a sampled signal, a position).
    Linear,
    /// No value between items (events, spikes).
    None,
}

/// A named field.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Component {
    /// When: a time on the entity's own timeline.
    Time,
    /// An interval's end (its start is `time`).
    End,
    /// A sampled value (one per channel and time).
    Value,
    /// Which channel.
    Channel,
    /// Which instance (unit, ROI, body part): an [`crate::InstanceKey`].
    Instance,
    /// A position in 2D (x, y) in the entity's coordinates.
    Position2d,
    /// A position in 3D (x, y, z).
    Position3d,
    /// A colour (RGBA).
    Color,
    /// A text label.
    Label,
    /// A class id (a behaviour, a cell type).
    Class,
    /// How sure a detector was (0 to 1).
    Confidence,
    /// Which frame of a video.
    Frame,
    /// Pixels of an image (planes, a stack, a pyramid).
    Pixels,
}

impl Component {
    /// How values of this component are read between items.
    pub fn interpolation(&self) -> Interpolation {
        match self {
            Component::Value | Component::Position2d | Component::Position3d => Interpolation::Linear,
            Component::Time | Component::End | Component::Instance => Interpolation::None,
            _ => Interpolation::Step,
        }
    }

    /// Its name, as in `scene.json`.
    pub fn name(&self) -> &'static str {
        match self {
            Component::Time => "time",
            Component::End => "end",
            Component::Value => "value",
            Component::Channel => "channel",
            Component::Instance => "instance",
            Component::Position2d => "position2d",
            Component::Position3d => "position3d",
            Component::Color => "color",
            Component::Label => "label",
            Component::Class => "class",
            Component::Confidence => "confidence",
            Component::Frame => "frame",
            Component::Pixels => "pixels",
        }
    }
}
