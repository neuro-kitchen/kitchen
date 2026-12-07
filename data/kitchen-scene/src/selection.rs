//! What is selected: one selection per workspace, shared by every view. Selecting a unit in a
//! raster highlights its spikes over the traces, its waveform and its cluster in a scatter.

use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::ids::{EntityId, InstanceKey};

/// One selected thing: an entity, or one instance of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
pub struct Selected {
    pub entity: EntityId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<InstanceKey>,
}

/// The selection, in the order things were added (the last is the one views focus on).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Selection {
    items: Vec<Selected>,
}

impl Selection {
    pub fn items(&self) -> &[Selected] {
        &self.items
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    /// The most recent.
    pub fn focus(&self) -> Option<Selected> {
        self.items.last().copied()
    }

    /// Only `item` (a click).
    pub fn set(&mut self, item: Selected) {
        self.items = vec![item];
    }

    /// `item` added, or removed when it was there (Ctrl+click).
    pub fn toggle(&mut self, item: Selected) {
        match self.items.iter().position(|i| *i == item) {
            Some(i) => {
                self.items.remove(i);
            }
            None => self.items.push(item),
        }
    }

    /// `items` added (a lasso), keeping order and skipping ones already there.
    pub fn extend(&mut self, items: impl IntoIterator<Item = Selected>) {
        // A lasso brings thousands: membership through a set, not a scan per item
        let mut seen: BTreeSet<Selected> = self.items.iter().copied().collect();
        for item in items {
            if seen.insert(item) {
                self.items.push(item);
            }
        }
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    /// Whether `entity` (any of its instances, or itself) is selected.
    pub fn touches(&self, entity: EntityId) -> bool {
        self.items.iter().any(|i| i.entity == entity)
    }

    /// The selected instances of `entity` (empty when the entity itself or nothing is).
    pub fn instances_of(&self, entity: EntityId) -> BTreeSet<InstanceKey> {
        self.items.iter().filter(|i| i.entity == entity).filter_map(|i| i.instance).collect()
    }
}
