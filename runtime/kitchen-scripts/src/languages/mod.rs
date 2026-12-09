//! The languages code is written in: one folder each, a plugin in the way of Zed's languages
//! (plan 66). The editor shows text; a language adds everything about itself:
//!
//! - **What it is** (`config.toml`): name, chip, files, comment, cell marker, the tree-sitter
//!   grammar the editor highlights it with, the file that marks a project (`pyproject.toml`).
//! - **Its queries** (`outline.scm`): its functions, classes and cells, for the outline and Go to
//!   Symbol (the editor runs them on the grammar).
//! - **Its servers** ([`servers`]): one adapter each, found, checked and installed here; the
//!   editor's one LSP client talks to them.
//! - **Its checks and how it runs**: Python ([`python`]), Rust ([`rust`]), SQL ([`sql`]).
//!
//! A language is registered once, in [`all`]; nothing else lists languages.

pub mod python;
pub mod rust;
pub mod servers;
pub mod sql;

use std::sync::LazyLock;

use serde::Deserialize;

/// A language, as its folder declares it.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Language {
    /// Its id (`python`, `rust`, `sql`).
    pub id: String,
    /// Its name as people read it.
    pub name: String,
    /// The short mark on a cell or a tab (`Py`, `Rs`, `SQL`).
    pub chip: String,
    /// The extensions of its files, without the dot.
    pub path_suffixes: Vec<String>,
    /// What starts a line comment.
    pub line_comment: String,
    /// What starts a cell in a script (`# %%`), when it has cells.
    #[serde(default)]
    pub cell_marker: Option<String>,
    /// The tree-sitter grammar the editor draws it with (gpui-kit's name).
    pub grammar: String,
    /// The file that marks a project in it (`pyproject.toml`, `Cargo.toml`).
    #[serde(default)]
    pub manifest: Option<String>,
    /// Whether a script in it can be an op (a pipeline node).
    #[serde(default)]
    pub ops: bool,
    /// Its outline query (`outline.scm`): captures `@item` with `@name`, and `@cell`.
    #[serde(skip)]
    pub outline: &'static str,
}

/// One folder's files.
fn read(config: &str, outline: &'static str) -> Language {
    let mut l: Language = toml::from_str(config).unwrap_or_else(|e| panic!("a language's config.toml: {e}"));
    l.outline = outline;
    l
}

static ALL: LazyLock<Vec<Language>> = LazyLock::new(|| {
    vec![
        read(include_str!("python/config.toml"), include_str!("python/outline.scm")),
        read(include_str!("rust/config.toml"), include_str!("rust/outline.scm")),
        read(include_str!("sql/config.toml"), include_str!("sql/outline.scm")),
    ]
});

/// Every language, registered once.
pub fn all() -> &'static [Language] {
    &ALL
}

/// The language registered as `id`.
pub fn by_id(id: &str) -> Option<&'static Language> {
    all().iter().find(|l| l.id == id)
}

/// The language of a file with extension `ext` (no dot, any case).
pub fn by_extension(ext: &str) -> Option<&'static Language> {
    let ext = ext.to_ascii_lowercase();
    all().iter().find(|l| l.path_suffixes.iter().any(|s| *s == ext))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_language_is_registered_once_and_found_by_its_files() {
        let mut ids: Vec<&str> = all().iter().map(|l| l.id.as_str()).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), all().len());
        assert_eq!(by_extension("PY").map(|l| l.id.as_str()), Some("python"));
        assert_eq!(by_extension("rs").map(|l| l.line_comment.as_str()), Some("//"));
        assert_eq!(by_id("sql").map(|l| l.chip.as_str()), Some("SQL"));
        assert_eq!(by_id("python").and_then(|l| l.manifest.as_deref()), Some("pyproject.toml"));
        assert!(by_id("python").is_some_and(|l| l.outline.contains("@item")));
        assert!(by_extension("txt").is_none());
    }

    /// The facts the editor used before they were here (cells::comment, line_ops' markers).
    #[test]
    fn the_facts_are_the_editors_old_ones() {
        for (id, comment, cell) in [("python", "#", "# %%"), ("rust", "//", "// %%"), ("sql", "--", "-- %%")] {
            let l = by_id(id).unwrap();
            assert_eq!(l.line_comment, comment);
            assert_eq!(l.cell_marker.as_deref(), Some(cell));
        }
    }
}
