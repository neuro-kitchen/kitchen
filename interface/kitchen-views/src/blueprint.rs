//! A workspace's views as data: which views, what each shows and how it follows time, how they
//! are arranged, the visible window. Saved with the workspace, so it opens as it was left; an
//! app or a script can write one to open a layout ("video, keypoints and traces").

use kitchen_time::TimeBinding;
use serde::{Deserialize, Serialize};

use crate::container::Arrangement;

/// The blueprint format's version.
pub const BLUEPRINT_VERSION: u32 = 1;

/// What kind of view.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "name")]
pub enum ViewKind {
    /// The time panel: lanes of traces, rasters, spectrograms, events.
    TimePanel,
    /// A chart (kitchen-plot) by its builder's name ("scatter", "histogram"…).
    Plot(String),
    /// A video or image stack with overlays.
    Frame,
    /// An app's own view, by name.
    Other(String),
}

/// One view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ViewSpec {
    /// Stable within the blueprint (a dock panel's id).
    pub id: String,
    pub kind: ViewKind,
    pub title: String,
    /// The entities it shows: paths or globs (`/ephys/**`).
    #[serde(default)]
    pub entities: Vec<String>,
    #[serde(default = "TimeBinding::fixed")]
    pub time: TimeBinding,
    /// The view's own settings (channels, bins, colours), as it writes them.
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub settings: serde_json::Value,
}

/// The workspace's views.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Blueprint {
    pub version: u32,
    pub views: Vec<ViewSpec>,
    pub arrangement: Arrangement,
    /// The visible window, when one was set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visible: Option<(f64, f64)>,
}

impl Default for Blueprint {
    fn default() -> Self {
        Self { version: BLUEPRINT_VERSION, views: Vec::new(), arrangement: Arrangement::Grid, visible: None }
    }
}

impl Blueprint {
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a blueprint is plain data")
    }

    /// A blueprint from its JSON; newer versions than this build reads are refused.
    pub fn from_json(text: &str) -> Result<Self, String> {
        let b: Blueprint = serde_json::from_str(text).map_err(|e| format!("not a blueprint: {e}"))?;
        if b.version > BLUEPRINT_VERSION {
            return Err(format!("blueprint version {} is newer than this app reads ({BLUEPRINT_VERSION})", b.version));
        }
        Ok(b)
    }

    /// The view `id`.
    pub fn view(&self, id: &str) -> Option<&ViewSpec> {
        self.views.iter().find(|v| v.id == id)
    }

    /// Adds `view`, replacing one of the same id.
    pub fn put(&mut self, view: ViewSpec) {
        match self.views.iter_mut().find(|v| v.id == view.id) {
            Some(v) => *v = view,
            None => self.views.push(view),
        }
    }
}
