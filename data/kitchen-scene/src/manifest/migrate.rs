//! Reading and writing `scene.json`, older versions included.

use serde_json::Value;

use super::Scene;

/// The manifest format this crate writes.
pub const SCENE_VERSION: u32 = 1;

/// Why a manifest could not be read.
#[derive(Clone, Debug, PartialEq)]
pub enum SceneError {
    /// Not JSON, or not a scene.
    Invalid(String),
    /// Written by a newer kitchen.
    Newer { found: u32, supported: u32 },
}

impl std::fmt::Display for SceneError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SceneError::Invalid(why) => write!(f, "not a scene: {why}"),
            SceneError::Newer { found, supported } => {
                write!(f, "scene version {found} is newer than this kitchen reads ({supported}): update it")
            }
        }
    }
}

impl std::error::Error for SceneError {}

/// Steps from each older version to the next: `STEPS[k]` takes version `k + 1` to `k + 2`.
const STEPS: &[fn(&mut Value)] = &[];

impl Scene {
    /// A manifest's text, migrated to [`SCENE_VERSION`].
    pub fn from_json(text: &str) -> Result<Scene, SceneError> {
        let mut value: Value = serde_json::from_str(text).map_err(|e| SceneError::Invalid(e.to_string()))?;
        let found = value["version"].as_u64().ok_or_else(|| SceneError::Invalid("no \"version\"".into()))? as u32;
        if found > SCENE_VERSION {
            return Err(SceneError::Newer { found, supported: SCENE_VERSION });
        }
        if found == 0 {
            return Err(SceneError::Invalid("version 0".into()));
        }
        for step in &STEPS[(found - 1) as usize..] {
            step(&mut value);
        }
        value["version"] = SCENE_VERSION.into();
        serde_json::from_value(value).map_err(|e| SceneError::Invalid(e.to_string()))
    }

    /// The manifest's text (pretty, stable key order of the types).
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).expect("a scene is plain data") + "\n"
    }
}
