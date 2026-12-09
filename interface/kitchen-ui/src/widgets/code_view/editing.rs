//! Edits a code view's owner makes (VS Code's line commands, a rename, a format): each goes on
//! the undo stack, and each emits [`CodeChanged`] as typing does.

use std::ops::Range;

use gpui_kit::{Context, Window};

use super::{CodeChanged, CodeView};

impl CodeView {
    /// Replaces the whole text (undoable) and puts the caret at `caret` (0-based line, column).
    pub fn edit_all(&mut self, text: String, caret: (usize, usize), window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |e, cx| {
            e.replace_all(text.clone(), window, cx);
            e.set_cursor_position(
                gpui_kit::component::input::Position::new(caret.0 as u32, caret.1 as u32),
                window,
                cx,
            );
        });
        self.apply_errors(cx);
        cx.emit(CodeChanged(text));
        cx.notify();
    }

    /// The selections (byte ranges; the first is the active one).
    pub fn selections(&self, cx: &gpui_kit::App) -> Vec<Range<usize>> {
        self.editor.read(cx).selections().into_iter().map(|(r, _)| r).collect()
    }

    /// Adds a selection of `range` (Ctrl+D's next match).
    pub fn add_selection(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.editor.update(cx, |e, cx| e.add_selection(range, cx));
    }

    /// Selects `range` alone.
    pub fn select(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        self.editor.update(cx, |e, cx| e.set_selections(vec![(range, false)], cx));
    }

    /// Long lines wrap (View › Word Wrap, Alt+Z).
    pub fn set_wrap(&mut self, wrap: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |e, cx| e.set_soft_wrap(wrap, window, cx));
    }
}

impl CodeView {
    /// Focuses the code.
    pub fn focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.editor.update(cx, |e, cx| e.focus(window, cx));
    }
}
