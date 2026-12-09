//! The rows marks come from: a lasso or a click on a point names rows of its entity, so the
//! selection, a split or a table can follow.

use kitchen_scene::EntityId;
use serde::{Deserialize, Serialize};

/// Row `rows[i]` of `entity` is point `i` of a layer (empty: the points are not rows of anything).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Rows {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub entity: Option<EntityId>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rows: Vec<u64>,
}

impl Rows {
    pub fn none() -> Self {
        Self::default()
    }

    /// `rows` of `entity`.
    pub fn of(entity: Option<EntityId>, rows: Vec<u64>) -> Self {
        Self { entity, rows }
    }

    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The row of point `i` (its index when the points are not rows of a table).
    pub fn row(&self, i: usize) -> u64 {
        self.rows.get(i).copied().unwrap_or(i as u64)
    }
}
