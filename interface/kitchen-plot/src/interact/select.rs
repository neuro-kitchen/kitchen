//! Hits to what they are: rows of an entity (a split, a table), or selected instances.

use std::collections::BTreeSet;

use kitchen_scene::{EntityId, Selected};

use super::hit::Hit;
use crate::model::{Chart, Ink, Layer};

/// The rows `hits` are, by entity (`None`: points that are rows of nothing, by index).
pub fn rows_of(chart: &Chart, hits: &[Hit]) -> Vec<(Option<EntityId>, u64)> {
    hits.iter()
        .filter_map(|h| match chart.layers.get(h.layer)? {
            Layer::Points(p) => Some((p.rows.entity, p.rows.row(h.index))),
            _ => None,
        })
        .collect()
}

/// The instances `hits` belong to (by their layer's ink) as selection items of `entity`: a
/// click or a lasso on a scatter selects the units it touches.
pub fn selected_of(chart: &Chart, hits: &[Hit], entity: EntityId) -> Vec<Selected> {
    let layers: BTreeSet<usize> = hits.iter().map(|h| h.layer).collect();
    layers
        .into_iter()
        .filter_map(|l| match chart.layers.get(l)? {
            Layer::Points(p) => match p.ink {
                Ink::Instance(k) => Some(Selected { entity: p.rows.entity.unwrap_or(entity), instance: Some(k) }),
                _ => None,
            },
            _ => None,
        })
        .collect()
}
