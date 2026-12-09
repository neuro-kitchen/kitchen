//! Cell documents: a script with `# %%` marks is cut into cells ([`crate::cells`]); the editor
//! shows them (▶ in the gutter, a line above each, its language's chip) and each runs in the
//! Console, which says where it came from. ▶, Run Cell or Ctrl+Enter runs the cell at the caret;
//! Shift+Enter runs it and moves to the next (a new one after the last); Alt+Enter runs it and
//! puts a new cell under it; Run Above / Run Below and Run all run them in order.

use kitchen_ui::widgets::{CellMark, CellRun, CellRunKind};

use super::layout::Part;
use super::*;
use crate::cells::{self, Cell};
use crate::console::{Source, language_label};

impl CodeWorkspace {
    /// Finds the open script's cells again and hands their marks to the editor.
    pub(super) fn refresh_cells(&mut self, cx: &mut Context<Self>) {
        let (Some(editor), Some(language)) = (self.editor(), self.selected().map(|s| s.language)) else {
            self.cells.clear();
            return;
        };
        let found = cells::parse(&editor.read(cx).text(cx), language);
        let marks = found
            .iter()
            .map(|c| {
                let (label, color) = language_label(c.language);
                CellMark { line: c.head, label: label.into(), color }
            })
            .collect();
        editor.update(cx, |e, cx| e.set_cells(marks, cx));
        self.cells = found;
    }

    /// The open script is a cell document.
    pub fn has_cells(&self) -> bool {
        !self.cells.is_empty()
    }

    /// A ▶ in `editor`'s gutter runs its cell.
    pub(super) fn watch_cells(editor: &Entity<CodeView>, cx: &mut Context<Self>) -> Subscription {
        cx.subscribe(editor, |w, _, e: &CellRun, cx| {
            let heads: Vec<usize> = w.cells.iter().map(|c| c.head).collect();
            let ran = match e.what {
                CellRunKind::Cell => w.run_cell_at(e.line, cx),
                CellRunKind::Above => heads.into_iter().filter(|h| *h < e.line).try_for_each(|h| w.run_cell_at(h, cx)),
                CellRunKind::Below => heads.into_iter().filter(|h| *h >= e.line).try_for_each(|h| w.run_cell_at(h, cx)),
            };
            if let Err(e) = ran {
                w.message = Some((true, e));
            }
        })
    }

    /// Runs the cell `line` is in, in the Console (shown).
    pub fn run_cell_at(&mut self, line: usize, cx: &mut Context<Self>) -> Result<(), String> {
        let console = self.repl.clone().ok_or("This app has no Console to run cells in")?;
        let editor = self.editor().ok_or("No script is open")?;
        let file = self.selected().map(|s| s.path.clone()).ok_or("No script is open")?;
        let (index, cell): (usize, Cell) = self
            .cells
            .iter()
            .enumerate()
            .find(|(_, c)| c.contains(line))
            // Above the first mark (the file's head): the first cell, as VS Code runs it
            .or_else(|| self.cells.first().filter(|c| line < c.head).map(|c| (0, c)))
            .map(|(i, c)| (i, c.clone()))
            .ok_or("The script has no cells")?;
        let text = editor.read(cx).text(cx);
        let code = cell.body(&text).to_string();
        let title = (!cell.title.is_empty()).then(|| cell.title.clone());
        let source = Source::Cell { file, line: cell.head, index: index + 1 };
        console.update(cx, |c, cx| c.run_code(&code, cell.language, title, source, cx));
        self.reveal = Some(Part::Console);
        cx.notify();
        Ok(())
    }

    /// Runs the cell at the caret.
    pub fn run_cell(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let line = self.editor().map(|e| e.read(cx).cursor_line(cx)).ok_or("No script is open")?;
        self.run_cell_at(line, cx)
    }

    /// Runs the cell at the caret and puts the caret in the next one.
    pub fn run_cell_and_move(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let line = self.editor().map(|e| e.read(cx).cursor_line(cx)).ok_or("No script is open")?;
        self.run_cell_at(line, cx)?;
        let Some(editor) = self.editor() else { return Ok(()) };
        match self.cells.iter().find(|c| c.head > line) {
            // Its first line under the mark (go_to_line counts from 1)
            Some(next) => {
                let to = next.head + 2;
                editor.update(cx, |e, cx| e.go_to_line(to, window, cx));
            }
            // After the last cell: a new one, as a notebook does
            None => self.insert_cell(usize::MAX, window, cx),
        }
        Ok(())
    }

    /// Runs the cell at the caret and puts a new cell under it, the caret in it (Alt+Enter).
    pub fn run_cell_and_insert(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Result<(), String> {
        let line = self.editor().map(|e| e.read(cx).cursor_line(cx)).ok_or("No script is open")?;
        self.run_cell_at(line, cx)?;
        let end = cells::at(&self.cells, line).or(self.cells.first()).map_or(usize::MAX, |c| c.end);
        self.insert_cell(end, window, cx);
        Ok(())
    }

    /// A new empty cell starting at line `at`, the caret on its code line.
    fn insert_cell(&mut self, at: usize, window: &mut Window, cx: &mut Context<Self>) {
        let (Some(editor), Some(language)) = (self.editor(), self.selected().map(|s| s.language)) else { return };
        let text = editor.read(cx).text(cx);
        let (text, line) = cells::with_cell_at(&text, at, language);
        editor.update(cx, |e, cx| {
            e.set_text(text, window, cx);
            e.go_to_line(line + 1, window, cx);
        });
        self.dirty = true;
        self.refresh_cells(cx);
    }

    /// Runs every cell in order (the Console queues them).
    pub fn run_all_cells(&mut self, cx: &mut Context<Self>) -> Result<(), String> {
        let heads: Vec<usize> = self.cells.iter().map(|c| c.head).collect();
        if heads.is_empty() {
            return Err("This script has no cells (a `# %%` line starts one)".into());
        }
        heads.into_iter().try_for_each(|h| self.run_cell_at(h, cx))
    }
}
