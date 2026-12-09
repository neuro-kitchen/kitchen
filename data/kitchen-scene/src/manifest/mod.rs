//! The manifest, `scene.json`: the entities of a session, where each one's data is, and how its
//! time maps onto the reference timeline. Paths are relative to the manifest's folder; the data
//! stays in its own files (raw data is never rewritten to make a scene).
//!
//! ```json
//! { "version": 1, "name": "mouse-12 session 3",
//!   "timelines": [{ "name": "time", "kind": "seconds" }],
//!   "entities": [{
//!     "path": "/ephys/ap", "id": "0190…", "archetype": "series", "type": "signal",
//!     "storage": { "format": "zarr", "path": "ap.zarr" },
//!     "time": { "from": "index", "index": { "kind": "rate", "rate": 30000.0, "start": 0.0, "len": 1350000 } }
//!   }, {
//!     "path": "/behaviour/cam0/keypoints", "id": "0190…", "archetype": "keypoints", "type": "table",
//!     "storage": { "format": "parquet", "path": "cam0.dlc.parquet" },
//!     "components": { "instance": "bodypart", "position2d": "xy", "confidence": "likelihood" },
//!     "time": { "from": "column", "column": "time" },
//!     "alignment": { "slope": 1.000025, "offset": 12.3, "pulses": 54, "rms": 0.0002, "max": 0.0004, "ambiguous": false }
//!   }]
//! }
//! ```

use std::collections::{BTreeMap, HashSet};

use kitchen_contract::{ContentId, Format, Type};
use kitchen_time::{AlignedIndex, Alignment, TimeIndex, Timeline};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::archetype::Archetype;
use crate::components::Component;
use crate::ids::{EntityId, EntityPath};

mod migrate;
pub use migrate::{SCENE_VERSION, SceneError};

/// A session's scene.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Scene {
    /// The manifest format's version ([`SCENE_VERSION`]).
    pub version: u32,
    /// What people call it.
    pub name: String,
    /// Its timelines; the first is the reference (seconds, `time`).
    #[serde(default = "reference")]
    pub timelines: Vec<Timeline>,
    #[serde(default)]
    pub entities: Vec<EntityEntry>,
}

fn reference() -> Vec<Timeline> {
    vec![Timeline::reference()]
}

fn reference_name() -> String {
    Timeline::REFERENCE.into()
}

/// One entity: what it is, where its data is, when.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct EntityEntry {
    pub path: EntityPath,
    pub id: EntityId,
    pub archetype: Archetype,
    /// Its contract type (`signal`, `events`, `table`, `video`, …).
    #[serde(rename = "type")]
    pub kind: Type,
    pub storage: Storage,
    /// Which column (tables) or axis (arrays) holds each component, where the store cannot
    /// tell by itself.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub components: BTreeMap<Component, String>,
    /// When each item was taken, on the entity's own clock. Absent: not in time.
    #[serde(default, skip_serializing_if = "TimeSource::is_none")]
    pub time: TimeSource,
    /// The timeline its time is on.
    #[serde(default = "reference_name")]
    pub timeline: String,
    /// Its clock mapped onto the reference clock (absent: already on it).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alignment: Option<Alignment>,
    /// The unit of its values (`µV`, `px`, `dF/F`), as the source states it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// The result it is (the contract's content id): its run record tells how it was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<ContentId>,
    /// What people call it (default: the path's last part).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

/// Where an entity's data is.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Storage {
    /// `zarr`, `nwb-zarr`, `raw`, `parquet`, `mp4`, `ome-zarr`, …
    pub format: Format,
    /// The file or folder, relative to the manifest.
    pub path: String,
    /// The array or group inside it (`/acquisition/ElectricalSeries/data`), where there are several.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub array: Option<String>,
}

/// Where an entity's times come from.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "from", rename_all = "snake_case")]
pub enum TimeSource {
    /// Not in time (an image, an embedding).
    #[default]
    None,
    /// Stated here: a rate and a start, or timestamps.
    Index { index: TimeIndex },
    /// A column of the entity's table.
    Column { column: String },
    /// A frame-time table beside the data (a video's), relative to the manifest.
    FrameTable { path: String },
}

impl TimeSource {
    pub fn is_none(&self) -> bool {
        matches!(self, TimeSource::None)
    }
}

/// Something wrong in a manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct Problem {
    /// The entity, if it is about one.
    pub path: Option<EntityPath>,
    pub message: String,
}

impl EntityEntry {
    /// An entity of `archetype` and contract type `kind` stored in `storage`, with a new id, not in time.
    pub fn new(path: EntityPath, archetype: Archetype, kind: &str, storage: Storage) -> Self {
        Self {
            path,
            id: EntityId::new(),
            archetype,
            kind: Type::new(kind),
            storage,
            components: BTreeMap::new(),
            time: TimeSource::None,
            timeline: reference_name(),
            alignment: None,
            unit: None,
            result: None,
            label: None,
        }
    }

    /// Its time stated as an index.
    pub fn with_index(mut self, index: TimeIndex) -> Self {
        self.time = TimeSource::Index { index };
        self
    }

    /// Its clock mapped onto the reference.
    pub fn with_alignment(mut self, alignment: Alignment) -> Self {
        self.alignment = Some(alignment);
        self
    }

    /// `component` held by `column`.
    pub fn with_component(mut self, component: Component, column: &str) -> Self {
        self.components.insert(component, column.into());
        self
    }

    /// Its index in reference time, when its time is stated here (a store reads the others).
    pub fn aligned_index(&self) -> Option<AlignedIndex> {
        let TimeSource::Index { index } = &self.time else { return None };
        Some(AlignedIndex::new(index.clone(), self.alignment.unwrap_or_else(Alignment::identity)))
    }

    /// What people call it.
    pub fn label(&self) -> &str {
        self.label.as_deref().unwrap_or_else(|| self.path.name())
    }

    fn problems(&self, timelines: &[Timeline], out: &mut Vec<Problem>) {
        let mut say = |message: String| out.push(Problem { path: Some(self.path.clone()), message });
        if !self.archetype.contract_types().contains(&self.kind.0.as_str()) {
            say(format!(
                "a {:?} is read from {:?}, not {:?}",
                self.archetype,
                self.archetype.contract_types(),
                self.kind.0
            ));
        }
        for c in self.components.keys().filter(|c| !self.archetype.allows(**c)) {
            say(format!("{:?} has no component {:?}", self.archetype, c.name()));
        }
        if !self.time.is_none() && !timelines.iter().any(|t| t.name == self.timeline) {
            say(format!("timeline {:?} is not one of the scene's", self.timeline));
        }
        if self.storage.path.is_empty() {
            say("storage path is empty".into());
        }
        if self.storage.path.starts_with('/') || self.storage.path.split('/').any(|p| p == "..") {
            say(format!("storage path {:?} must be relative and inside the scene's folder", self.storage.path));
        }
        if let Some(a) = &self.alignment {
            if !(a.slope.is_finite() && a.slope > 0.0 && a.offset.is_finite()) {
                say("alignment slope must be positive and finite".into());
            }
        }
    }
}

impl Scene {
    /// An empty scene on the reference timeline.
    pub fn new(name: impl Into<String>) -> Self {
        Self { version: SCENE_VERSION, name: name.into(), timelines: reference(), entities: Vec::new() }
    }

    /// The entity at `path`.
    pub fn entity(&self, path: &EntityPath) -> Option<&EntityEntry> {
        self.entities.iter().find(|e| &e.path == path)
    }

    /// The entity with id `id`.
    pub fn by_id(&self, id: EntityId) -> Option<&EntityEntry> {
        self.entities.iter().find(|e| e.id == id)
    }

    /// Entities whose path matches `pattern` (`*` one part, `**` any).
    pub fn matching<'a>(&'a self, pattern: &'a str) -> impl Iterator<Item = &'a EntityEntry> + 'a {
        self.entities.iter().filter(move |e| e.path.matches(pattern))
    }

    /// Entities of an archetype.
    pub fn of(&self, archetype: Archetype) -> impl Iterator<Item = &EntityEntry> {
        self.entities.iter().filter(move |e| e.archetype == archetype)
    }

    /// Adds an entity; refused when its path or id is taken.
    pub fn add(&mut self, entry: EntityEntry) -> Result<EntityId, String> {
        if self.entity(&entry.path).is_some() {
            return Err(format!("{} is in the scene already", entry.path));
        }
        if self.by_id(entry.id).is_some() {
            return Err(format!("id {} is taken", entry.id));
        }
        let id = entry.id;
        self.entities.push(entry);
        Ok(id)
    }

    /// Everything wrong with it (empty: fine).
    pub fn check(&self) -> Vec<Problem> {
        let mut out = Vec::new();
        if self.timelines.is_empty() {
            out.push(Problem { path: None, message: "a scene needs a reference timeline".into() });
        }
        let (mut paths, mut ids, mut names) = (HashSet::new(), HashSet::new(), HashSet::new());
        for t in &self.timelines {
            if !names.insert(t.name.as_str()) {
                out.push(Problem { path: None, message: format!("timeline {:?} is listed twice", t.name) });
            }
        }
        for e in &self.entities {
            if !paths.insert(&e.path) {
                out.push(Problem { path: Some(e.path.clone()), message: "path listed twice".into() });
            }
            if !ids.insert(e.id) {
                out.push(Problem { path: Some(e.path.clone()), message: format!("id {} listed twice", e.id) });
            }
            e.problems(&self.timelines, &mut out);
        }
        out
    }
}
