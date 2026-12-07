//! What a view asks the store for: an entity (or a pattern of them), the part of time its
//! binding asks for, and how finely (a zoomed-out trace asks for one min/max per pixel column,
//! not every sample).

use kitchen_time::{ClockState, TimeBinding, TimeQuery};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::components::Component;
use crate::ids::{EntityPath, InstanceKey};

/// How finely to answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "at", rename_all = "snake_case")]
pub enum Resolution {
    /// Every item.
    Full,
    /// At most this many columns over the range (a series becomes a min/max envelope).
    Columns { columns: u32 },
}

/// A view's question.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct SceneQuery {
    pub entity: EntityPath,
    pub time: TimeQuery,
    #[serde(default = "full")]
    pub resolution: Resolution,
    /// Only these channels (series), all when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub channels: Vec<usize>,
    /// Only these instances (units, body parts), all when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instances: Vec<InstanceKey>,
    /// Only these components, all when empty.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub components: Vec<Component>,
}

fn full() -> Resolution {
    Resolution::Full
}

impl SceneQuery {
    /// Everything of `entity` at full resolution.
    pub fn all(entity: EntityPath) -> Self {
        Self {
            entity,
            time: TimeQuery::All,
            resolution: Resolution::Full,
            channels: Vec::new(),
            instances: Vec::new(),
            components: Vec::new(),
        }
    }

    /// What a view of `entity` with `binding` asks for at the clock's state, `columns` wide.
    pub fn for_view(entity: EntityPath, binding: &TimeBinding, clock: &ClockState, columns: Option<u32>) -> Self {
        Self {
            time: binding.query(clock),
            resolution: columns.map_or(Resolution::Full, |columns| Resolution::Columns { columns }),
            ..Self::all(entity)
        }
    }
}
