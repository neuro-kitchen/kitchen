//! What the editor asks of a language, from its plugin (kitchen-scripts `languages`): its
//! comment, its cell marker, its outline. The editor holds no list of languages (plan 66 row 7).
//!
//! The outline runs the plugin's `outline.scm` on the grammar gpui-kit compiled (desktop); where
//! there is no grammar (a page) or the query does not load, the hand-written reading
//! ([`crate::line_ops::symbols`]) answers.

use kitchen_scripts::languages::{self, Language};
use kitchen_ui::widgets::CodeLanguage;

/// The plugin of `language` (by its grammar name: `python`, `rust`, `sql`).
pub fn of(language: CodeLanguage) -> Option<&'static Language> {
    languages::by_id(language.name())
}

/// What starts a line comment in `language` (`#` when it has no plugin).
pub fn comment(language: CodeLanguage) -> &'static str {
    of(language).map_or("#", |l| l.line_comment.as_str())
}

/// Every language's cell marker (`# %%`, `// %%`, `-- %%`).
pub fn cell_markers() -> Vec<&'static str> {
    languages::all().iter().filter_map(|l| l.cell_marker.as_deref()).collect()
}

/// The script's outline: its functions, classes and cells (0-based line, what it is), as
/// [`crate::line_ops::symbols`] gives it.
pub fn symbols(language: CodeLanguage, text: &str) -> Vec<(usize, String)> {
    #[cfg(not(target_arch = "wasm32"))]
    if let Some(found) = of(language).and_then(|l| outline::run(l, text)) {
        return found;
    }
    let _ = language;
    crate::line_ops::symbols(text)
}

#[cfg(not(target_arch = "wasm32"))]
mod outline {
    use gpui_kit::component::highlighter::LanguageRegistry;
    use kitchen_scripts::languages::Language;
    use tree_sitter::{Parser, Query, QueryCursor, StreamingIterator as _};

    /// `l`'s `outline.scm` over `text`; `None` when its grammar or query is not there.
    pub(super) fn run(l: &Language, text: &str) -> Option<Vec<(usize, String)>> {
        let grammar = LanguageRegistry::singleton().language(&l.grammar)?.language?;
        let query = Query::new(&grammar, l.outline).ok()?;
        let mut parser = Parser::new();
        parser.set_language(&grammar).ok()?;
        let tree = parser.parse(text, None)?;
        let names = query.capture_names();
        let at = |name: &str| names.iter().position(|n| *n == name).map(|i| i as u32);
        let (item, context, name, cell) = (at("item"), at("context"), at("name"), at("cell"));
        // (line, depth, label), depth from the items around it
        let mut found: Vec<(usize, usize, usize, String)> = Vec::new();
        let mut spans: Vec<(usize, usize)> = Vec::new();
        let mut cursor = QueryCursor::new();
        let mut matches = cursor.matches(&query, tree.root_node(), text.as_bytes());
        while let Some(m) = matches.next() {
            let text_of = |i: Option<u32>| {
                m.captures().iter().find(|c| Some(c.index) == i).map(|c| (c.node, &text[c.node.byte_range()]))
            };
            if let Some((node, line)) = text_of(cell) {
                let marker = l.cell_marker.as_deref().unwrap_or("");
                let title = line.trim().strip_prefix(marker).unwrap_or("").trim();
                let label = format!("%% {}", if title.is_empty() { "cell" } else { title });
                found.push((node.start_position().row, node.start_byte(), node.end_byte(), label));
                continue;
            }
            let (Some((node, _)), Some((_, kind)), Some((_, n))) = (text_of(item), text_of(context), text_of(name))
            else {
                continue;
            };
            // `impl<T> Foo<T>`: the name without its generics
            let n: String = n.chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            if n.is_empty() {
                continue;
            }
            spans.push((node.start_byte(), node.end_byte()));
            found.push((node.start_position().row, node.start_byte(), node.end_byte(), format!("{kind} {n}")));
        }
        found.sort_by_key(|f| (f.0, f.1));
        Some(
            found
                .into_iter()
                .map(|(row, start, end, label)| {
                    if label.starts_with("%%") {
                        return (row, label);
                    }
                    let depth = spans.iter().filter(|(a, b)| *a < start && end <= *b).count();
                    (row, format!("{}{label}", "  ".repeat(depth)))
                })
                .collect(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_and_cells_come_from_the_plugins() {
        assert_eq!(comment(CodeLanguage::Rust), "//");
        assert_eq!(comment(CodeLanguage::Sql), "--");
        assert_eq!(comment(CodeLanguage::Python), "#");
        assert_eq!(cell_markers(), ["# %%", "// %%", "-- %%"]);
    }

    /// The plugin's outline finds what the hand-written reading found.
    #[test]
    fn the_outline_query_finds_what_the_old_reading_found() {
        let py = "import x\n\n# %% load\nclass A:\n    def go(self):\n        pass\n\nasync def main():\n    pass\n";
        let want = crate::line_ops::symbols(py);
        assert_eq!(symbols(CodeLanguage::Python, py), want);
        let rs = "struct S;\nimpl<T> Foo<T> {\n    pub fn new() -> Self { todo!() }\n}\n// %% next\nfn main() {}\n";
        assert_eq!(symbols(CodeLanguage::Rust, rs), crate::line_ops::symbols(rs));
    }
}
