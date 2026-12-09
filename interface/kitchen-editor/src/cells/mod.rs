//! Cell documents: a script with `%%` lines is cut into cells the Console runs one at a time.
//!
//! ```text
//! # %% Load                      a cell in the file's language, titled "Load"
//! t = kitchen.table("spikes")
//!
//! # %% sql every unit            one cell in another language than the file's
//! SELECT unit, COUNT(*) FROM t GROUP BY unit
//! ```
//!
//! A mark is `%%` at the start of a line, after the file's comment (`#`, `--`, `//`) or bare; a
//! language may follow (`py`, `sql`, `rs`), then the title. Text above the first mark belongs to no
//! cell. Header lines (`kitchen: …`) are never marks.

use kitchen_ui::widgets::CodeLanguage;

/// One cell of a document.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Cell {
    /// The line of its `%%` mark (0-based).
    pub head: usize,
    /// The line after its last one (exclusive): the next mark, or the end of the text.
    pub end: usize,
    /// The language it runs in: the mark's, else the file's.
    pub language: CodeLanguage,
    /// What follows the mark (empty when none).
    pub title: String,
}

impl Cell {
    /// Its code: the lines between its mark and the next, trimmed.
    pub fn body<'t>(&self, text: &'t str) -> &'t str {
        let start = line_start(text, self.head + 1);
        let end = line_start(text, self.end);
        text.get(start..end).unwrap_or("").trim()
    }

    /// Whether `line` is one of its lines (its mark included).
    pub fn contains(&self, line: usize) -> bool {
        (self.head..self.end).contains(&line)
    }
}

/// The cells of `text`, a file in `language`; none when it has no `%%` mark (a plain script).
pub fn parse(text: &str, language: CodeLanguage) -> Vec<Cell> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut cells: Vec<Cell> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some((lang, title)) = mark(line, language) else { continue };
        if let Some(last) = cells.last_mut() {
            last.end = i;
        }
        cells.push(Cell { head: i, end: lines.len(), language: lang.unwrap_or(language), title });
    }
    cells
}

/// The cell `line` is in (none above the first mark).
pub fn at(cells: &[Cell], line: usize) -> Option<&Cell> {
    cells.iter().find(|c| c.contains(line))
}

/// The text with a new cell after the last one, and the line its code goes on: what
/// Shift+Enter makes when it runs the last cell.
pub fn with_new_cell(text: &str, language: CodeLanguage) -> (String, usize) {
    let mut out = text.trim_end_matches('\n').to_string();
    out.push_str("\n\n");
    out.push_str(comment(language));
    out.push_str(" %%\n");
    let line = out.split('\n').count() - 1;
    (out, line)
}

/// The text with a new, empty cell starting at line `at` (the end of the cell before it), and
/// the line its code goes on: what Alt+Enter makes.
pub fn with_cell_at(text: &str, at: usize, language: CodeLanguage) -> (String, usize) {
    let mut lines: Vec<String> = text.split('\n').map(str::to_string).collect();
    let at = at.min(lines.len());
    // A blank line between the cells, unless there is one
    let blank = at > 0 && !lines[at - 1].trim().is_empty();
    let mut new = Vec::new();
    if blank {
        new.push(String::new());
    }
    new.push(format!("{} %%", comment(language)));
    new.push(String::new());
    let code = at + new.len() - 1;
    lines.splice(at..at, new);
    (lines.join("\n"), code)
}

/// The comment a language's marks follow (`#` for Python and plain text).
pub fn comment(language: CodeLanguage) -> &'static str {
    match language {
        CodeLanguage::Rust => "//",
        CodeLanguage::Sql => "--",
        _ => "#",
    }
}

/// The language a mark names (`py`, `sql`, `rs`).
pub fn named(word: &str) -> Option<CodeLanguage> {
    match word {
        "py" => Some(CodeLanguage::Python),
        "sql" => Some(CodeLanguage::Sql),
        "rs" => Some(CodeLanguage::Rust),
        _ => None,
    }
}

/// A `%%` mark in a file in `language`: the language it names, if any, and its title. It is
/// written in the file's own comment (`# %%`, `// %%`, `-- %%`; any of them in plain text), so
/// the file stays valid code; a bare `%%` counts too.
fn mark(line: &str, language: CodeLanguage) -> Option<(Option<CodeLanguage>, String)> {
    let t = line.trim_start();
    let comments: &[&str] = match language {
        CodeLanguage::Python | CodeLanguage::Rust | CodeLanguage::Sql => &[comment(language)],
        _ => &["#", "--", "//"],
    };
    let t = comments.iter().find_map(|c| t.strip_prefix(c)).unwrap_or(t).trim_start();
    let rest = t.strip_prefix("%%")?;
    if !(rest.is_empty() || rest.starts_with(char::is_whitespace)) {
        return None;
    }
    let rest = rest.trim();
    let (first, after) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    Some(match named(first) {
        Some(lang) => (Some(lang), after.trim().to_string()),
        None => (None, rest.to_string()),
    })
}

/// The byte offset line `n` starts at (the text's length past its end).
fn line_start(text: &str, n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    text.match_indices('\n').nth(n - 1).map_or(text.len(), |(i, _)| i + 1)
}

#[cfg(test)]
mod tests;
