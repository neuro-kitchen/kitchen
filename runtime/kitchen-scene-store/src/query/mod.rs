//! The store: a scene's entities opened on demand, answering what views ask. One store per open
//! scene; every view of a workspace asks the same store (through the runtime's client), so a
//! source is opened once and its pyramid built once.

mod answer;
mod frames;
mod series;
mod table;

pub use answer::{Answer, Envelope, Frames, Rows, Samples};

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use kitchen_dataframe::Table;
use kitchen_scene::{Archetype, EntityEntry, EntityId, Scene, SceneQuery};

use crate::error::{StoreError, StoreResult};
use crate::source::DenseSource;
use series::Series;

/// A scene's data.
pub struct Store {
    root: PathBuf,
    scene: Scene,
    series: Mutex<HashMap<EntityId, Arc<Series>>>,
    tables: Mutex<HashMap<EntityId, Arc<Table>>>,
    /// Sources an app opened itself (its own readers), by entity.
    given: Mutex<HashMap<EntityId, Arc<dyn DenseSource>>>,
    /// Stops the pyramid builders when the store goes.
    cancel: Arc<AtomicBool>,
}

impl Store {
    /// The scene in folder `dir` (its `scene.json`).
    pub fn open(dir: &Path) -> StoreResult<Self> {
        let file = dir.join("scene.json");
        let text = std::fs::read_to_string(&file).map_err(|e| StoreError::Io(format!("{}: {e}", file.display())))?;
        let scene =
            Scene::from_json(&text).map_err(|e| StoreError::InvalidConfig(format!("{}: {e}", file.display())))?;
        Self::new(dir, scene)
    }

    /// `scene`, its paths relative to `root`. Refused when the scene has problems.
    pub fn new(root: &Path, scene: Scene) -> StoreResult<Self> {
        let problems = scene.check();
        if let Some(p) = problems.first() {
            let at = p.path.as_ref().map(|p| format!("{p}: ")).unwrap_or_default();
            return Err(StoreError::InvalidConfig(format!("{at}{} ({} problem(s))", p.message, problems.len())));
        }
        Ok(Self {
            root: root.to_path_buf(),
            scene,
            series: Mutex::default(),
            tables: Mutex::default(),
            given: Mutex::default(),
            cancel: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn scene(&self) -> &Scene {
        &self.scene
    }

    /// The folder the scene's paths are relative to.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Hands the store a source for `entity`, opened by the app's own reader (formats beyond the
    /// standard's fast paths). Used instead of the entity's storage from then on.
    pub fn give_source(&self, entity: EntityId, source: Arc<dyn DenseSource>) {
        lock(&self.given).insert(entity, source);
        lock(&self.series).remove(&entity);
    }

    /// The answer to `query`.
    pub fn answer(&self, query: &SceneQuery) -> StoreResult<Answer> {
        let entity = self
            .scene
            .entity(&query.entity)
            .ok_or_else(|| StoreError::NoEntity(format!("no entity at {}", query.entity)))?;
        match entity.archetype {
            Archetype::Series => self.series(entity)?.answer(query),
            Archetype::Video | Archetype::ImageStack => frames::answer(self, entity, query),
            Archetype::Events
            | Archetype::Intervals
            | Archetype::Points
            | Archetype::Keypoints
            | Archetype::Table
            | Archetype::Segmentation => table::answer(self, entity, query),
            Archetype::Image => Ok(Answer::Nothing),
        }
    }

    /// The series at `path`: its shape (channels, samples, rate, unit) and the reference time it
    /// covers. Opens it (and starts its pyramid) when not yet open.
    pub fn series_shape(
        &self,
        path: &kitchen_scene::EntityPath,
    ) -> StoreResult<(crate::source::DenseShape, Option<kitchen_time::TimeRange>)> {
        let entity = self.scene.entity(path).ok_or_else(|| StoreError::NoEntity(format!("no entity at {path}")))?;
        if entity.archetype != Archetype::Series {
            return Err(StoreError::InvalidConfig(format!("{path} is not a series")));
        }
        Ok(self.series(entity)?.shape())
    }

    /// The opened series of `entity` (opened on first use).
    fn series(&self, entity: &EntityEntry) -> StoreResult<Arc<Series>> {
        if let Some(s) = lock(&self.series).get(&entity.id) {
            return Ok(s.clone());
        }
        let given = lock(&self.given).get(&entity.id).cloned();
        let opened = Arc::new(Series::open(self, entity, given)?);
        Ok(lock(&self.series).entry(entity.id).or_insert(opened).clone())
    }

    /// The table of `entity` (read on first use).
    fn table(&self, entity: &EntityEntry) -> StoreResult<Arc<Table>> {
        if let Some(t) = lock(&self.tables).get(&entity.id) {
            return Ok(t.clone());
        }
        let table = Arc::new(table::read(&self.path_of(&entity.storage.path), &entity.storage.format.0)?);
        Ok(lock(&self.tables).entry(entity.id).or_insert(table).clone())
    }

    /// A path of the scene, on disk.
    fn path_of(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }
}

impl Drop for Store {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Relaxed);
    }
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
