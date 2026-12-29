//! Where the panels around the workspace are ([`Layout`]): which are open, on which side, in which
//! order, how wide. One readable JSON file per app and person ([`user_file`]), and optionally one
//! in a project's `.<app>/` folder ([`project_file`]), written by the frame off the UI thread:
//!
//! ```json
//! {
//!   "format": 1,
//!   "scripts": true,
//!   "left": { "size": 320.0, "tabs": ["units"], "active": "units" },
//!   "right": { "size": 320.0, "tabs": [] },
//!   "bottom": { "size": 240.0, "tabs": ["quality"] },
//!   "closed": ["notes"]
//! }
//! ```
//!
//! A panel the file names and the app does not have keeps its place ([`crate::frame`] draws a
//! placeholder there): it comes back with its panel.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use kitchen_ui::widgets::PaneSide;
use serde::{Deserialize, Serialize};

/// The version of the file this kitchen writes; a later one is not read.
pub const FORMAT: u32 = 1;
/// Starts any app with its built-in layout and no script panels, when set (and not `0`).
pub const SAFE_VARIABLE: &str = "KITCHEN_SAFE";
/// The same, as an argument of the app.
pub const SAFE_ARGUMENT: &str = "--safe";

/// The sides, in the order the file and the menus list them.
pub const SIDES: [PaneSide; 3] = [PaneSide::Left, PaneSide::Right, PaneSide::Bottom];

/// The panels of one side.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SideLayout {
    /// Its width (the bottom's height), in logical pixels.
    pub size: f32,
    /// The open panels' ids, in the order of their tabs; none: the side is not drawn.
    pub tabs: Vec<String>,
    /// The tab shown; the first when it is not one of them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub active: Option<String>,
}

impl Default for SideLayout {
    fn default() -> Self {
        Self { size: 320., tabs: Vec::new(), active: None }
    }
}

impl SideLayout {
    /// The id of the tab shown, among those `shown` lets through.
    pub fn active(&self, shown: impl Fn(&str) -> bool) -> Option<&str> {
        let active = self.active.as_deref().filter(|a| self.tabs.iter().any(|t| t == a) && shown(a));
        active.or_else(|| self.tabs.iter().map(String::as_str).find(|t| shown(t)))
    }
}

/// Where the panels are.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Layout {
    /// The file's version ([`FORMAT`]).
    pub format: u32,
    /// Whether script panels show (restoring the built-in layout turns them off).
    pub scripts: bool,
    /// The panels at the left of the workspace.
    pub left: SideLayout,
    /// At its right.
    pub right: SideLayout,
    /// Under it.
    pub bottom: SideLayout,
    /// The panels closed by the user: one named nowhere is new, and opens if it is made to.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub closed: Vec<String>,
}

impl Default for Layout {
    fn default() -> Self {
        Self {
            format: FORMAT,
            scripts: true,
            left: SideLayout::default(),
            right: SideLayout::default(),
            bottom: SideLayout { size: 240., ..SideLayout::default() },
            closed: Vec::new(),
        }
    }
}

impl Layout {
    /// The layout `text` holds, put in order: a panel is in one place, sizes are sizes.
    ///
    /// # Errors
    ///
    /// Why it is not a layout, with the line.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut layout: Self = serde_json::from_str(text).map_err(|e| e.to_string())?;
        if layout.format > FORMAT {
            return Err(format!("format {}: this app reads {FORMAT}", layout.format));
        }
        let mut seen = BTreeSet::new();
        for (side, size) in SIDES.into_iter().zip([320., 320., 240.]) {
            let side = layout.side_mut(side);
            side.tabs.retain(|id| seen.insert(id.clone()));
            side.size = if side.size.is_finite() && side.size > 0. { side.size.clamp(60., 4000.) } else { size };
        }
        layout.closed.retain(|id| seen.insert(id.clone()));
        Ok(layout)
    }

    /// The file's text.
    pub fn text(&self) -> String {
        serde_json::to_string_pretty(self).map(|t| t + "\n").unwrap_or_default()
    }

    /// One side.
    pub fn side(&self, side: PaneSide) -> &SideLayout {
        match side {
            PaneSide::Left => &self.left,
            PaneSide::Right => &self.right,
            PaneSide::Bottom => &self.bottom,
        }
    }

    /// One side, to change.
    pub fn side_mut(&mut self, side: PaneSide) -> &mut SideLayout {
        match side {
            PaneSide::Left => &mut self.left,
            PaneSide::Right => &mut self.right,
            PaneSide::Bottom => &mut self.bottom,
        }
    }

    /// The side panel `id` is open on.
    pub fn side_of(&self, id: &str) -> Option<PaneSide> {
        SIDES.into_iter().find(|s| self.side(*s).tabs.iter().any(|t| t == id))
    }

    /// Whether the layout says anything about panel `id`.
    pub fn knows(&self, id: &str) -> bool {
        self.side_of(id).is_some() || self.closed.iter().any(|c| c == id)
    }

    /// Opens panel `id` on `side` (moves it there) and shows it.
    pub fn open(&mut self, id: &str, side: PaneSide) {
        if self.side_of(id) != Some(side) {
            self.forget(id);
            self.side_mut(side).tabs.push(id.to_string());
        }
        self.side_mut(side).active = Some(id.to_string());
    }

    /// Closes panel `id`.
    pub fn close(&mut self, id: &str) {
        self.forget(id);
        self.closed.push(id.to_string());
    }

    fn forget(&mut self, id: &str) {
        for side in SIDES {
            let side = self.side_mut(side);
            // Its neighbour shows next
            if let Some(at) = side.tabs.iter().position(|t| t == id) {
                side.tabs.remove(at);
                if side.active.as_deref() == Some(id) {
                    side.active = side.tabs.get(at.min(side.tabs.len().saturating_sub(1))).cloned();
                }
            }
        }
        self.closed.retain(|c| c != id);
    }
}

/// Where an app keeps its layouts. None (the default): the layout lasts as long as the window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LayoutFiles {
    /// The person's ([`user_file`]).
    pub user: Option<PathBuf>,
    /// The open project's ([`project_file`]): used instead of the person's when it is there.
    pub project: Option<PathBuf>,
}

/// The person's layout of `app`: `<config>/<app>/layout.json` (XDG_CONFIG_HOME, APPDATA, or
/// ~/.config).
pub fn user_file(app: &str) -> Option<PathBuf> {
    std::env::var_os("XDG_CONFIG_HOME")
        .or_else(|| std::env::var_os("APPDATA"))
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .map(|config| config.join(app).join("layout.json"))
}

/// The layout a project of `app` keeps: `<project>/.<app>/layout.json`.
pub fn project_file(project: &Path, app: &str) -> PathBuf {
    project.join(format!(".{app}")).join("layout.json")
}

/// Whether this run was started safe: [`SAFE_VARIABLE`] set, or [`SAFE_ARGUMENT`] given. An app
/// that reads its arguments strictly declares `--safe` too.
pub fn safe_start() -> bool {
    std::env::var_os(SAFE_VARIABLE).is_some_and(|v| !v.is_empty() && v != "0")
        || std::env::args_os().skip(1).any(|a| a == SAFE_ARGUMENT)
}

/// Reads the layout at `path`; `None` when there is no file.
pub(crate) fn read(path: &Path) -> Option<Result<Layout, String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Some(Layout::parse(&text).map_err(|e| format!("{}: {e}", path.display()))),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        // A browser has no files
        Err(e) if e.kind() == std::io::ErrorKind::Unsupported => None,
        Err(e) => Some(Err(format!("{}: {e}", path.display()))),
    }
}

/// Writes `text` to `path`, whole or not at all; the file that was there goes to `keep` when named.
pub(crate) fn write(path: &Path, text: &str, keep: Option<&str>) -> std::io::Result<()> {
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder)?;
    }
    if let Some(name) = keep
        && path.exists()
    {
        std::fs::copy(path, path.with_file_name(name))?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_layout_reads_back_as_written() {
        let mut layout = Layout::default();
        layout.open("units", PaneSide::Left);
        layout.open("quality", PaneSide::Bottom);
        layout.open("notes", PaneSide::Left);
        layout.close("quality");
        layout.left.size = 410.;
        assert_eq!(Layout::parse(&layout.text()), Ok(layout.clone()));
        assert_eq!(layout.left.tabs, ["units", "notes"]);
        assert_eq!(layout.closed, ["quality"]);
        assert!(layout.knows("quality") && !layout.knows("other"));
    }

    #[test]
    fn a_panel_moves_and_its_neighbour_shows() {
        let mut layout = Layout::default();
        for id in ["a", "b", "c"] {
            layout.open(id, PaneSide::Left);
        }
        layout.side_mut(PaneSide::Left).active = Some("b".into());
        layout.open("b", PaneSide::Right);
        assert_eq!(layout.side_of("b"), Some(PaneSide::Right));
        assert_eq!(layout.left.active(|_| true), Some("c"));
        // One that is not shown (a script panel turned off) leaves the tab to the next
        assert_eq!(layout.left.active(|id| id != "c"), Some("a"));
        assert_eq!(layout.left.active(|_| false), None);
    }

    #[test]
    fn a_file_written_by_hand_is_put_in_order() {
        let text =
            r#"{ "left": { "size": -3, "tabs": ["a", "a", "b"] }, "right": { "tabs": ["b"] }, "closed": ["a"] }"#;
        let layout = Layout::parse(text).unwrap();
        assert_eq!((layout.left.size, layout.left.tabs.len()), (320., 2));
        assert!(layout.right.tabs.is_empty() && layout.closed.is_empty() && layout.scripts);
        assert!(Layout::parse(r#"{ "format": 9 }"#).unwrap_err().contains("format 9"));
        assert!(Layout::parse("{\n  oops").unwrap_err().contains("line 2"), "the line is named");
    }

    #[test]
    fn the_file_replaced_is_kept_when_asked() {
        let dir = std::env::temp_dir().join(format!("kitchen-layout-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = project_file(&dir, "gallery");
        assert!(read(&file).is_none());
        write(&file, "one", None).unwrap();
        write(&file, "two", Some("layout.previous.json")).unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "two");
        assert_eq!(std::fs::read_to_string(file.with_file_name("layout.previous.json")).unwrap(), "one");
        assert!(read(&file).unwrap().is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
