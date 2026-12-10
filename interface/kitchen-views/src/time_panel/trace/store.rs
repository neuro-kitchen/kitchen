//! A trace lane reading a series of kitchen-scene-store (feature `store`): the store's envelopes
//! (from its min/max pyramid where built, else folded from the samples) at the width drawn. What
//! every app's time panel uses for a recording opened as a scene.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use kitchen_scene::{EntityPath, Envelope, Resolution, SceneQuery};
use kitchen_scene_store::{Answer, Store, StoreResult};
use kitchen_time::{TimeQuery, TimeRange};

use super::TraceSource;

/// The series at `path` of `store`.
pub struct StoreTraces {
    store: Arc<Store>,
    path: EntityPath,
    channels: usize,
    span: TimeRange,
    unit: String,
}

impl StoreTraces {
    /// Opens the series (its pyramid starts building).
    pub fn new(store: Arc<Store>, path: EntityPath) -> StoreResult<Self> {
        let (shape, span) = store.series_shape(&path)?;
        let span = span.unwrap_or_else(|| TimeRange::new(0.0, shape.samples as f64 / shape.rate));
        Ok(Self { channels: shape.channels, span, unit: shape.unit.unwrap_or_default(), store, path })
    }
}

impl TraceSource for StoreTraces {
    fn channels(&self) -> usize {
        self.channels
    }

    fn span(&self) -> TimeRange {
        self.span
    }

    fn unit(&self) -> String {
        self.unit.clone()
    }

    fn envelope(&self, channels: &[usize], range: TimeRange, columns: usize, cancel: &AtomicBool) -> Option<Envelope> {
        if cancel.load(Ordering::Relaxed) {
            return None;
        }
        let mut q = SceneQuery::all(self.path.clone());
        q.time = TimeQuery::Range { range };
        q.resolution = Resolution::Columns { columns: columns as u32 };
        q.channels = channels.to_vec();
        match self.store.answer(&q) {
            Ok(Answer::Envelope(e)) => Some(e),
            _ => None,
        }
    }
}
