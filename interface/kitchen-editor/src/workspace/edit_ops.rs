//! VS Code's editing commands on the open script: toggle comment (Ctrl+/), move lines
//! (Alt+↑/↓), duplicate lines, select the next match (Ctrl+D), format (Shift+Alt+F), word wrap
//! (Alt+Z), and the next or previous problem (F8 / Shift+F8). Each edit is undoable.

use super::*;
use crate::line_ops;

impl CodeWorkspace {
    /// The open script's text, its caret, and the lines its selection covers.
    fn lines_at_caret(&self, cx: &App) -> Option<(Entity<CodeView>, String, (usize, usize), std::ops::Range<usize>)> {
        let editor = self.editor()?;
        let e = editor.read(cx);
        let text = e.text(cx);
        let caret = e.cursor_point(cx);
        let sel = e.selections(cx).first().cloned().unwrap_or(0..0);
        let line_of = |b: usize| text[..b.min(text.len())].matches('\n').count();
        let (a, mut b) = (line_of(sel.start), line_of(sel.end));
        // A selection ending at a line's start leaves that line out
        if b > a && text[..sel.end.min(text.len())].ends_with('\n') {
            b -= 1;
        }
        Some((editor, text, caret, a..b + 1))
    }

    /// Ctrl+/: comments the lines, or uncomments them.
    pub(super) fn toggle_comment(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((editor, text, caret, lines)) = self.lines_at_caret(cx) else { return };
        let comment = crate::cells::comment(self.selected().map_or(CodeLanguage::Python, |s| s.language));
        let new = line_ops::toggle_comment(&text, lines, comment);
        editor.update(cx, |e, cx| e.edit_all(new, caret, window, cx));
    }

    /// Alt+↑ / Alt+↓: the lines move one up or down, the caret with them.
    pub(super) fn move_lines(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some((editor, text, caret, lines)) = self.lines_at_caret(cx) else { return };
        if let Some((new, _)) = line_ops::move_lines(&text, lines, up) {
            let line = if up { caret.0 - 1 } else { caret.0 + 1 };
            editor.update(cx, |e, cx| e.edit_all(new, (line, caret.1), window, cx));
        }
    }

    /// Ctrl+Shift+D: the lines again under them, the caret on the copy.
    pub(super) fn duplicate_lines(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((editor, text, caret, lines)) = self.lines_at_caret(cx) else { return };
        let n = lines.len();
        let new = line_ops::duplicate_lines(&text, lines);
        editor.update(cx, |e, cx| e.edit_all(new, (caret.0 + n, caret.1), window, cx));
    }

    /// Ctrl+D: selects the word at the caret, then each next match of the selection too (a caret
    /// in each, typing edits them all).
    pub(super) fn select_next_match(&mut self, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let text = editor.read(cx).text(cx);
        let sels = editor.read(cx).selections(cx);
        let Some(first) = sels.first().cloned() else { return };
        if first.is_empty() {
            let is_word = |c: char| c.is_alphanumeric() || c == '_';
            let start = text[..first.start].rfind(|c| !is_word(c)).map_or(0, |i| i + 1);
            let end = text[first.start..].find(|c| !is_word(c)).map_or(text.len(), |i| first.start + i);
            if start < end {
                editor.update(cx, |e, cx| e.select(start..end, cx));
            }
            return;
        }
        let needle = &text[first.clone()];
        let after = sels.iter().map(|r| r.end).max().unwrap_or(first.end);
        let next = text[after..]
            .find(needle)
            .map(|i| after + i)
            .or_else(|| text.find(needle).filter(|i| !sels.iter().any(|r| r.start == *i)));
        if let Some(at) = next {
            editor.update(cx, |e, cx| e.add_selection(at..at + needle.len(), cx));
        }
    }

    /// Shift+Alt+F: formats the script (ruff for Python), undoable.
    pub(super) fn format_script(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(s), Some(editor)) = (self.selected().cloned(), self.editor()) else { return };
        if s.language != CodeLanguage::Python || cfg!(target_family = "wasm") {
            self.message = Some((false, "Formatting is for Python scripts (ruff)".into()));
            cx.notify();
            return;
        }
        let text = editor.read(cx).text(cx);
        match crate::python_check::format(&s.path, &text) {
            Some(f) if f != text => {
                let caret = editor.read(cx).cursor_point(cx);
                editor.update(cx, |e, cx| e.edit_all(f, caret, window, cx));
            }
            Some(_) => self.message = Some((false, "Already formatted".into())),
            None => self.message = Some((true, "ruff is not installed (Settings › Python tools)".into())),
        }
        cx.notify();
    }

    /// Alt+Z: long lines wrap, or not, in every script.
    pub(super) fn toggle_wrap(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.wrap = !self.wrap;
        let wrap = self.wrap;
        for e in self.editor().into_iter().chain(self.buffers.values().map(|b| b.0.clone())) {
            e.update(cx, |e, cx| e.set_wrap(wrap, window, cx));
        }
        cx.notify();
    }

    /// F8 / Shift+F8: the caret to the next (or previous) problem, around the end.
    pub(super) fn next_problem(&mut self, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor() else { return };
        let here = editor.read(cx).cursor_line(cx) + 1;
        let mut lines: Vec<usize> = self.problems(cx).into_iter().map(|p| p.0).collect();
        lines.sort();
        lines.dedup();
        let pick = if back {
            lines.iter().rev().find(|l| **l < here).or(lines.last())
        } else {
            lines.iter().find(|l| **l > here).or(lines.first())
        };
        match pick.copied() {
            Some(line) => {
                editor.update(cx, |e, cx| e.go_to_line(line, window, cx));
                if let Some(m) = self.problems(cx).into_iter().find(|p| p.0 == line) {
                    self.message = Some((true, format!("Line {line}: {}", m.1)));
                }
            }
            None => self.message = Some((false, "No problems".into())),
        }
        cx.notify();
    }
}
