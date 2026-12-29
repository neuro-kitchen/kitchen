//! `panel.json` ([`Manifest`]): what a panel is called, where it may be, which calls it makes.

use std::path::Path;

use kitchen_ui::icons::AppAssets;
use kitchen_ui::widgets::PaneSide;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::problem::Problem;

/// The file that makes a folder a panel.
pub const MANIFEST: &str = "panel.json";
/// The form of `panel.json`, and of the `kitchen` object a script is given, that this kitchen has.
pub const FORM: u32 = 1;
/// The panel's script.
pub const MAIN: &str = "main.js";

/// A side of the workspace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    /// At its left.
    Left,
    /// At its right.
    Right,
    /// Under it.
    Bottom,
}

impl From<Side> for PaneSide {
    fn from(side: Side) -> Self {
        match side {
            Side::Left => PaneSide::Left,
            Side::Right => PaneSide::Right,
            Side::Bottom => PaneSide::Bottom,
        }
    }
}

/// What a panel says of itself.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// The form this file and its script were written for; left out: 1. One newer than the app has is
    /// refused.
    #[serde(default = "form")]
    pub form: u32,
    /// Its id: lower-case letters, digits, `-` and `_`. The layout and its command name it so.
    pub id: String,
    /// Its name on the tab.
    pub title: String,
    /// Its icon: a Lucide icon the app ships (`table`, `list-checks`, `activity`).
    #[serde(default = "icon")]
    pub icon: String,
    /// What it is for, in one line.
    #[serde(default)]
    pub hint: String,
    /// The sides of the workspace it may be on, its own first.
    #[serde(default = "sides")]
    pub sides: Vec<Side>,
    /// Whether it is open until the user closes it.
    #[serde(default)]
    pub open: bool,
    /// Every call it makes, by name: `doc.open`, `curation.units`, `subscribe`. Any other is
    /// refused.
    #[serde(default)]
    pub calls: Vec<String>,
}

fn form() -> u32 {
    1
}

fn icon() -> String {
    "layout-grid".into()
}

fn sides() -> Vec<Side> {
    vec![Side::Right, Side::Left, Side::Bottom]
}

impl Manifest {
    /// The panel in `folder`.
    ///
    /// # Errors
    ///
    /// What is wrong with its `panel.json`, with the line when it is not JSON or not a manifest.
    pub fn read(folder: &Path) -> Result<Self, Problem> {
        let file = folder.join(MANIFEST);
        let text = std::fs::read_to_string(&file).map_err(|e| {
            Problem::new(format!("not read: {e}"))
                .at(&file, None)
                .help("A panel is a folder with a panel.json and a main.js. `kitchen-panels new <name>` makes one.")
        })?;
        // Before its fields: a newer one may have others
        let written = serde_json::from_str::<Value>(&text).ok().and_then(|v| v.get("form")?.as_u64());
        if let Some(newer) = written.filter(|form| *form > u64::from(FORM)) {
            let why = format!("written for panels of form {newer}; this app has form {FORM}");
            return Err(Problem::new(why).at(&file, None).help("Update the app to use this panel."));
        }
        let manifest: Self = serde_json::from_str(&text).map_err(|e| {
            let line = u32::try_from(e.line()).ok().filter(|l| *l > 0);
            Problem::new(e.to_string())
                .at(&file, line)
                .help("It has `id`, `title`, and optionally `icon`, `hint`, `sides`, `open` and `calls`.")
        })?;
        manifest.valid().map_err(|why| Problem::new(why).at(&file, None))?;
        Ok(manifest)
    }

    fn valid(&self) -> Result<(), String> {
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_';
        if self.id.is_empty() || !self.id.chars().all(plain) {
            return Err(format!("`id` {:?}: lower-case letters, digits, - and _", self.id));
        }
        if self.title.trim().is_empty() {
            return Err("`title` is empty: it is the name on the tab".into());
        }
        if self.sides.is_empty() {
            return Err("`sides` is empty: name at least one of left, right, bottom".into());
        }
        Ok(())
    }

    /// The JSON Schema of `panel.json`.
    pub fn schema() -> Value {
        serde_json::to_value(schemars::schema_for!(Self)).unwrap_or(Value::Null)
    }
}

/// The icon `name`, when every app has it to draw.
pub(crate) fn icon_named(name: &str) -> Option<gpui_kit::assets::IconName> {
    use gpui_kit::AssetSource as _;
    let path = format!("icons/{name}.svg");
    let icon = gpui_kit::assets::IconName::ALL.iter().copied().find(|i| *i.path() == *path)?;
    AppAssets::new().load(&path).ok().flatten().is_some().then_some(icon)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(name: &str, text: &str) -> Result<Manifest, Problem> {
        let dir = std::env::temp_dir().join(format!("kitchen-panels-manifest-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(MANIFEST), text).unwrap();
        let read = Manifest::read(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        read
    }

    #[test]
    fn a_manifest_needs_an_id_and_a_title() {
        let m = read("least", r#"{ "id": "units", "title": "Units" }"#).unwrap();
        assert_eq!((m.form, m.sides.len(), m.open, m.calls.len()), (1, 3, false, 0));
        assert!(read("id", r#"{ "id": "My units", "title": "Units" }"#).unwrap_err().message.contains("lower-case"));
    }

    #[test]
    fn a_misspelt_field_is_named_with_its_line() {
        let e = read("field", "{\n  \"id\": \"a\",\n  \"titel\": \"A\"\n}").unwrap_err();
        assert!(e.message.contains("titel") && e.line == Some(3), "{e}");
    }

    #[test]
    fn a_panel_of_a_newer_kitchen_is_refused_with_what_to_do() {
        let e = read("newer", r#"{ "form": 2, "id": "a", "title": "A", "dock": true }"#).unwrap_err();
        assert!(e.message.contains("form 2"), "{e}");
    }

    #[test]
    fn icons_are_those_every_app_ships() {
        assert!(icon_named("list-checks").is_some() && icon_named(&icon()).is_some());
        assert!(icon_named("no-such-icon").is_none());
    }

    #[test]
    fn the_schema_describes_every_field() {
        let schema = Manifest::schema();
        for field in ["form", "id", "title", "icon", "hint", "sides", "open", "calls"] {
            assert!(schema["properties"][field]["description"].is_string(), "{field}");
        }
    }
}
