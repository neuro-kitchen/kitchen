//! Text edits on whole lines (VS Code's line commands) and the outline of a script, as plain
//! functions on its text: the Code workspace applies them to the editor (undoable).

use std::ops::Range;

/// The lines `lines` commented with `comment`, or uncommented when every non-blank one already is.
pub fn toggle_comment(text: &str, lines: Range<usize>, comment: &str) -> String {
    let mut all: Vec<String> = text.split('\n').map(str::to_string).collect();
    let end = lines.end.min(all.len());
    let span = lines.start.min(end)..end;
    let filled: Vec<usize> = span.clone().filter(|i| !all[*i].trim().is_empty()).collect();
    let commented = !filled.is_empty() && filled.iter().all(|i| all[*i].trim_start().starts_with(comment));
    // Comments go at the smallest indent, as editors put them
    let indent = filled.iter().map(|i| all[*i].len() - all[*i].trim_start().len()).min().unwrap_or(0);
    for i in filled {
        let line = &all[i];
        all[i] = if commented {
            let at = line.len() - line.trim_start().len();
            let rest = &line[at + comment.len()..];
            format!("{}{}", &line[..at], rest.strip_prefix(' ').unwrap_or(rest))
        } else {
            format!("{}{comment} {}", &line[..indent], &line[indent..])
        };
    }
    all.join("\n")
}

/// The lines `lines` moved one up (or down), and where they start now; `None` at the edge.
pub fn move_lines(text: &str, lines: Range<usize>, up: bool) -> Option<(String, usize)> {
    let mut all: Vec<&str> = text.split('\n').collect();
    let end = lines.end.min(all.len());
    if lines.start >= end {
        return None;
    }
    if up {
        if lines.start == 0 {
            return None;
        }
        let above = all.remove(lines.start - 1);
        all.insert(end - 1, above);
        Some((all.join("\n"), lines.start - 1))
    } else {
        if end >= all.len() {
            return None;
        }
        let below = all.remove(end);
        all.insert(lines.start, below);
        Some((all.join("\n"), lines.start + 1))
    }
}

/// The lines `lines` written twice, the copy under them.
pub fn duplicate_lines(text: &str, lines: Range<usize>) -> String {
    let mut all: Vec<&str> = text.split('\n').collect();
    let end = lines.end.min(all.len());
    let copy: Vec<&str> = all[lines.start.min(end)..end].to_vec();
    for (k, l) in copy.into_iter().enumerate() {
        all.insert(end + k, l);
    }
    all.join("\n")
}

/// The script's outline: its functions, classes and cells (0-based line, what it is).
pub fn symbols(text: &str) -> Vec<(usize, String)> {
    const HEADS: [(&str, &str); 9] = [
        ("def ", "def"),
        ("async def ", "def"),
        ("class ", "class"),
        ("fn ", "fn"),
        ("pub fn ", "fn"),
        ("pub(crate) fn ", "fn"),
        ("impl ", "impl"),
        ("struct ", "struct"),
        ("pub struct ", "struct"),
    ];
    let mut out = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        let t = line.trim_start();
        let depth = (line.len() - t.len()) / 4;
        if let Some(cell) = crate::languages::cell_markers().iter().find_map(|m| t.strip_prefix(m)) {
            let title = cell.trim();
            out.push((i, format!("%% {}", if title.is_empty() { "cell" } else { title })));
            continue;
        }
        // `impl<T> Foo<T>`: the generics before the name are skipped
        let generic_impl = t.strip_prefix("impl<").map(|r| (r.split_once('>').map_or("", |x| x.1), "impl"));
        if let Some((rest, kind)) =
            generic_impl.or_else(|| HEADS.iter().find_map(|(h, k)| t.strip_prefix(h).map(|r| (r, *k))))
        {
            let name: String = rest.trim_start().chars().take_while(|c| c.is_alphanumeric() || *c == '_').collect();
            if !name.is_empty() {
                out.push((i, format!("{}{kind} {name}", "  ".repeat(depth))));
            }
        }
    }
    out
}

/// `text` with the edits applied: each replaces (line, column)..(line, column), 0-based columns
/// in characters, as a language server sends them.
pub fn apply_edits(text: &str, mut edits: Vec<((usize, usize), (usize, usize), String)>) -> String {
    let offset = |(line, col): (usize, usize)| -> usize {
        let start = text.split('\n').take(line).map(|l| l.len() + 1).sum::<usize>().min(text.len());
        let rest = &text[start..];
        let line_text = rest.split('\n').next().unwrap_or("");
        start + line_text.char_indices().nth(col).map_or(line_text.len(), |(b, _)| b)
    };
    // From the end, so earlier offsets stay right
    edits.sort_by(|a, b| b.0.cmp(&a.0));
    let mut out = text.to_string();
    for (from, to, new) in edits {
        let (a, b) = (offset(from), offset(to));
        if a <= b && b <= out.len() {
            out.replace_range(a..b, &new);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comments_toggle_at_the_smallest_indent() {
        let py = "def f():\n    x = 1\n\n    return x";
        let on = toggle_comment(py, 1..4, "#");
        assert_eq!(on, "def f():\n    # x = 1\n\n    # return x");
        assert_eq!(toggle_comment(&on, 1..4, "#"), py);
        assert_eq!(toggle_comment("let x = 1;", 0..1, "//"), "// let x = 1;");
    }

    #[test]
    fn lines_move_and_duplicate() {
        let t = "a\nb\nc";
        assert_eq!(move_lines(t, 1..2, true), Some(("b\na\nc".into(), 0)));
        assert_eq!(move_lines(t, 1..2, false), Some(("a\nc\nb".into(), 2)));
        assert_eq!(move_lines(t, 0..1, true), None);
        assert_eq!(duplicate_lines(t, 0..2), "a\nb\na\nb\nc");
    }

    #[test]
    fn the_outline_lists_functions_classes_and_cells() {
        let py = "# %% Load\nclass A:\n    def go(self):\n        pass\ndef main():\n    pass";
        let s = symbols(py);
        assert_eq!(s.iter().map(|x| x.0).collect::<Vec<_>>(), vec![0, 1, 2, 4]);
        assert_eq!(s[0].1, "%% Load");
        assert_eq!(s[2].1, "  def go");
        let rs = symbols("impl<T> Foo<T> {\n    pub fn bar() {}\n}");
        assert_eq!(rs, vec![(0, "impl Foo".to_string()), (1, "  fn bar".to_string())]);
    }

    #[test]
    fn edits_apply_from_the_end() {
        let t = "x = 1\nprint(x)";
        let out = apply_edits(t, vec![((0, 0), (0, 1), "y".into()), ((1, 6), (1, 7), "y".into())]);
        assert_eq!(out, "y = 1\nprint(y)");
    }
}
