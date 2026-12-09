//! The code view: gpui-kit's code editor (tree-sitter highlighting, line numbers, current line,
//! selection and copy), read-only or editable, with errors and changed lines (git style) marked,
//! and cells ([`cells`]: ▶ in the gutter, a line above each, its language's chip).

use gpui_kit::assets::IconName;
use gpui_kit::component::highlighter::{Diagnostic, DiagnosticSeverity};
use gpui_kit::component::input::{
    Editor, EditorMode, EditorState, Enter, GutterDecoration, GutterDecorationCollection, GutterStyle, IndentInline,
    InputEvent, InputModeKind as _, LineDecorationCollection, Position,
};
use gpui_kit::component::{ActiveTheme as _, Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, FontWeight, InteractiveElement as _, IntoElement,
    ParentElement as _, Pixels, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Subscription,
    TestSupportExt as _, Window, div, px,
};

use std::rc::Rc;

use crate::diff::{ChangeMark, LineChange};
use crate::theme::{self, color};

mod cells;
mod editing;

pub use cells::{CellMark, CellRun, CellRunKind};

/// The languages a [`CodeView`] highlights.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum CodeLanguage {
    /// Rust.
    Rust,
    /// Python.
    Python,
    /// JSON.
    Json,
    /// SQL (DataFusion's dialect, for table steps).
    Sql,
    /// No highlighting.
    #[default]
    Plain,
}

impl CodeLanguage {
    /// The grammar name gpui-kit knows it by.
    pub fn name(self) -> &'static str {
        match self {
            CodeLanguage::Rust => "rust",
            CodeLanguage::Python => "python",
            CodeLanguage::Json => "json",
            CodeLanguage::Sql => "sql",
            CodeLanguage::Plain => "text",
        }
    }

    /// The language of a name or file extension (`"rs"`, `"py"`, `"json"`, …); anything else is
    /// [`CodeLanguage::Plain`].
    pub fn from_name(name: &str) -> Self {
        match name.trim().to_ascii_lowercase().as_str() {
            "rust" | "rs" => CodeLanguage::Rust,
            "python" | "py" | "pyi" => CodeLanguage::Python,
            "json" | "jsonc" => CodeLanguage::Json,
            "sql" => CodeLanguage::Sql,
            _ => CodeLanguage::Plain,
        }
    }
}

/// What an editable [`CodeView`] reports when the user changes the text: the whole text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeChanged(pub String);

/// The code font's zoom, for every [`CodeView`] (View › Zoom In / Out / Reset): 1 is the theme's
/// size. Apps redraw their windows after setting it.
pub fn set_code_zoom(zoom: f32) {
    ZOOM.store(zoom.clamp(0.5, 3.0).to_bits(), std::sync::atomic::Ordering::Relaxed);
}

/// See [`set_code_zoom`].
pub fn code_zoom() -> f32 {
    f32::from_bits(ZOOM.load(std::sync::atomic::Ordering::Relaxed))
}

static ZOOM: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0x3f80_0000);

/// Code in a monospace editor: line numbers in a gutter, syntax highlighting (Rust, Python, JSON),
/// the current line highlighted, selection and copy (read-only too). Errors ([`CodeView::errors`],
/// 1-based line numbers as compilers report them) get a red mark in the gutter and a red
/// underline on their line, their message on hover, and are listed under the code: each entry
/// moves the cursor to its line.
///
/// Wraps gpui-kit's `EditorState` (its tree-sitter grammars), so the look follows the theme
/// ([`theme::apply`] sets the code colours). An editable view emits [`CodeChanged`].
///
/// ```ignore
/// let code = cx.new(|cx| CodeView::new(CodeLanguage::Rust, source, window, cx).errors(vec![(6, "mismatched types".into())]).editable(true));
/// cx.subscribe(&code, |this, _, CodeChanged(text), cx| { /* … */ }).detach();
/// ```
pub struct CodeView {
    editor: Entity<EditorState>,
    language: CodeLanguage,
    errors: Vec<(usize, String)>,
    editable: bool,
    max_lines: Option<usize>,
    /// An input with line numbers ([`CodeView::line_numbers`]): a gap after them.
    numbered_input: bool,
    /// Its own frame (off where a panel frames it).
    bordered: bool,
    /// A one-box input (no gutter gap).
    input: bool,
    /// The error list under the editor (off where a Problems panel lists them).
    error_list: bool,
    /// Line numbers, and the hint shown while empty: handed to the editor at the next frame.
    setup: Option<(bool, Option<SharedString>)>,
    marks: GutterDecorationCollection,
    /// Lines changed against a baseline (git-style gutter marks), shown while on.
    changes: Vec<ChangeMark>,
    change_marks: GutterDecorationCollection,
    /// The cells' marks (`cells`), and the editor's collection that paints their ▶ and band.
    cells: cells::Cells,
    _cell_marks: LineDecorationCollection,
    /// Errors or editability set by a builder, handed to the editor on the next draw.
    pending: bool,
    _subs: Vec<Subscription>,
}

impl EventEmitter<CodeChanged> for CodeView {}
impl EventEmitter<CellRun> for CodeView {}

impl CodeView {
    /// A read-only view of `text` highlighted as `language`.
    pub fn new(
        language: CodeLanguage,
        text: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let text: SharedString = text.into();
        let editor = cx.new(|cx| {
            let mut state = EditorState::new(window, cx)
                // Ctrl+F finds, Ctrl+H replaces (an input turns it off)
                .searchable(true)
                .language(language.name())
                .default_value(text)
                .gutter_decorations_width(px(4.));
            state.set_readonly(true, cx);
            state
        });
        let marks = editor.update(cx, |state, cx| state.create_gutter_decorations_collection(Vec::new(), cx));
        let change_marks = editor.update(cx, |state, cx| state.create_gutter_decorations_collection(Vec::new(), cx));
        let cells = cells::Cells::default();
        let provider = Rc::new(cells::Provider(cells.marks.clone()));
        let cell_marks = editor.update(cx, |state, cx| state.create_line_decorations_collection(provider, cx));
        // The cells' overlay follows the editor's scrolling
        let follow = cx.observe(&editor, |this: &mut Self, _, cx| {
            if !this.cells.marks.borrow().is_empty() {
                cx.notify();
            }
        });
        let sub = cx.subscribe(&editor, |this: &mut Self, editor, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) && this.editable {
                let text = editor.read(cx).value().to_string();
                // A problem's box shows on a squiggle under the pointer, not while typing over it
                editor.update(cx, |e, cx| e.clear_diagnostic_popover(cx));
                // Marks follow the lines they were on; the owner sends new errors when it has them
                cx.emit(CodeChanged(text));
            }
        });
        Self {
            editor,
            language,
            errors: Vec::new(),
            editable: false,
            max_lines: None,
            numbered_input: false,
            bordered: true,
            input: false,
            error_list: true,
            setup: None,
            marks,
            changes: Vec::new(),
            change_marks,
            pending: false,
            cells,
            _cell_marks: cell_marks,
            _subs: vec![sub, follow],
        }
    }

    /// Marks these errors: `(line, message)`, lines 1-based.
    pub fn errors(mut self, errors: Vec<(usize, String)>) -> Self {
        self.errors = errors;
        self.pending = true;
        self
    }

    /// Editable (`true`) or read-only (the default).
    pub fn editable(mut self, editable: bool) -> Self {
        self.editable = editable;
        self.pending = true;
        self
    }

    /// Without its own frame: a panel or a box around it frames it.
    pub fn borderless(mut self) -> Self {
        self.bordered = false;
        self
    }

    /// Without the error list under the editor (a Problems panel lists them; the gutter and
    /// underlines stay).
    pub fn without_error_list(mut self) -> Self {
        self.error_list = false;
        self
    }

    /// A one-box input: no line numbers, `hint` shown while empty.
    pub fn input(mut self, hint: impl Into<SharedString>) -> Self {
        self.setup = Some((false, Some(hint.into())));
        self.input = true;
        self
    }

    /// An input with line numbers, set apart from the code (the Console's input); long lines
    /// still wrap. Call after [`CodeView::input`].
    pub fn line_numbers(mut self, on: bool) -> Self {
        if let Some((numbers, _)) = self.setup.as_mut() {
            *numbers = on;
        }
        self.numbered_input = on;
        self
    }

    /// As tall as its text up to `lines` lines, then it scrolls (by default it fills the height
    /// its parent gives it).
    pub fn max_lines(mut self, lines: usize) -> Self {
        self.max_lines = Some(lines.max(1));
        self
    }

    /// Changes [`CodeView::max_lines`]: `None` fills the height its parent gives it (a box the
    /// person resized), `Some` grows with its text up to that many lines.
    pub fn set_max_lines(&mut self, lines: Option<usize>, cx: &mut Context<Self>) {
        self.max_lines = lines.map(|l| l.max(1));
        cx.notify();
    }

    /// Marks these errors instead of the ones shown: `(line, message)`, lines 1-based.
    pub fn set_errors(&mut self, errors: Vec<(usize, String)>, cx: &mut Context<Self>) {
        self.errors = errors;
        self.apply_errors(cx);
        cx.notify();
    }

    /// The errors shown.
    pub fn error_list(&self) -> &[(usize, String)] {
        &self.errors
    }

    /// Marks these changed lines in the gutter, git style: added green, modified in the accent,
    /// removed as a red notch where the lines were (`crate::diff::line_changes` computes them).
    /// An empty list clears the marks: the owner turns them off that way.
    pub fn set_changes(&mut self, changes: Vec<ChangeMark>, cx: &mut Context<Self>) {
        self.changes = changes;
        self.apply_changes(cx);
        cx.notify();
    }

    /// The changed lines marked.
    pub fn changes(&self) -> &[ChangeMark] {
        &self.changes
    }

    /// Makes the view editable or read-only.
    pub fn set_editable(&mut self, editable: bool, cx: &mut Context<Self>) {
        self.editable = editable;
        self.editor.update(cx, |state, cx| state.set_readonly(!editable, cx));
        cx.notify();
    }

    /// Whether the user can edit the text.
    pub fn is_editable(&self) -> bool {
        self.editable
    }

    /// Replaces the text (no [`CodeChanged`]); the errors shown are kept on their line numbers.
    pub fn set_text(&mut self, text: impl Into<SharedString>, window: &mut Window, cx: &mut Context<Self>) {
        let text: SharedString = text.into();
        self.editor.update(cx, |state, cx| state.set_value(text, window, cx));
        self.apply_errors(cx);
        self.apply_changes(cx);
        cx.notify();
    }

    /// The text.
    pub fn text(&self, cx: &gpui_kit::App) -> String {
        self.editor.read(cx).value().to_string()
    }

    /// Highlights the text as `language`.
    pub fn set_language(&mut self, language: CodeLanguage, cx: &mut Context<Self>) {
        self.language = language;
        self.editor.update(cx, |state, cx| state.set_highlighter(language.name(), cx));
        cx.notify();
    }

    /// The language highlighted.
    pub fn language(&self) -> CodeLanguage {
        self.language
    }

    /// The editor underneath (for its focus handle, cursor, search).
    pub fn editor(&self) -> &Entity<EditorState> {
        &self.editor
    }

    /// Whether the completion (or code action) menu is open: Enter and Tab are its then.
    pub fn menu_open(&self, cx: &gpui_kit::App) -> bool {
        EditorMode::is_context_menu_open(self.editor.read(cx), cx)
    }

    /// Moves the cursor to the start of `line` (1-based) and focuses the code.
    pub fn go_to_line(&mut self, line: usize, window: &mut Window, cx: &mut Context<Self>) {
        let row = line.saturating_sub(1) as u32;
        self.editor.update(cx, |state, cx| {
            state.set_cursor_position(Position::new(row, 0), window, cx);
            state.focus(window, cx);
        });
    }

    /// Hands the errors to the editor: diagnostics (underline, hover) and gutter marks.
    fn apply_errors(&mut self, cx: &mut Context<Self>) {
        let danger = color::danger();
        let errors = self.errors.clone();
        let marks = self.editor.update(cx, |state, cx| {
            let text = state.value().to_string();
            let starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect();
            let mut marks = Vec::new();
            if let Some(set) = state.diagnostics_mut() {
                set.clear();
                for (line, message) in &errors {
                    let Some(&start) = starts.get(line.saturating_sub(1)) else { continue };
                    let end = text[start..].find('\n').map_or(text.len(), |i| start + i);
                    let row = line.saturating_sub(1) as u32;
                    let chars = text[start..end].encode_utf16().count() as u32;
                    set.push(
                        Diagnostic::new(Position::new(row, 0)..Position::new(row, chars.max(1)), message.clone())
                            .with_severity(DiagnosticSeverity::Error),
                    );
                    // A whole line; an empty line by its newline
                    let range = if end > start { start..end } else { start..(start + 1).min(text.len()) };
                    marks.push(GutterDecoration::new(range).with_color(danger));
                }
            }
            cx.notify();
            marks
        });
        self.marks.set(marks, cx);
    }

    /// Hands the change marks to the editor's gutter, on whole lines.
    fn apply_changes(&mut self, cx: &mut Context<Self>) {
        let (added, modified, removed) = (color::diff_added(), color::accent_mark(), color::diff_removed());
        let changes = self.changes.clone();
        let text = self.editor.read(cx).value().to_string();
        let starts: Vec<usize> = std::iter::once(0).chain(text.match_indices('\n').map(|(i, _)| i + 1)).collect();
        let line_end = |line: usize| starts.get(line).map_or(text.len(), |&s| s.saturating_sub(1));
        let mut marks = Vec::new();
        for c in &changes {
            let first = c.line.saturating_sub(1);
            match c.change {
                LineChange::Removed => {
                    // A notch at the start of the line after the removed ones (or the last line)
                    let at = starts.get(first).copied().unwrap_or_else(|| starts.last().copied().unwrap_or(0));
                    marks.push(GutterDecoration::new(at..(at + 1).min(text.len().max(1))).with_color(removed));
                }
                LineChange::Added | LineChange::Modified => {
                    let Some(&start) = starts.get(first) else { continue };
                    let end = line_end(first + c.lines.max(1)).max(start + 1).min(text.len().max(start + 1));
                    let colour = if c.change == LineChange::Added { added } else { modified };
                    marks.push(GutterDecoration::new(start..end).with_color(colour));
                }
            }
        }
        self.change_marks.set(marks, cx);
    }

    fn height(&self, cx: &gpui_kit::App) -> Option<Pixels> {
        let max = self.max_lines?;
        let lines = (self.editor.read(cx).value().matches('\n').count() + 1).clamp(1, max);
        let row = cx.theme().mono_font_size * 1.5;
        Some(row * lines as f32 + px(theme::MD + 2.))
    }
}

impl Render for CodeView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((numbers, hint)) = self.setup.take() {
            let input = self.input;
            self.editor.update(cx, |state, cx| {
                state.set_line_number(numbers, window, cx);
                if input && numbers {
                    // A numbered input: still no fold arrows nor search; its line lit only
                    // while typing in it
                    state.set_folding(false, window, cx);
                    state.set_searchable(false, cx);
                    state.set_active_line_only_when_focused(true, window, cx);
                }
                if !numbers {
                    // An input: no fold arrows either, the text starts at the box's edge
                    state.set_folding(false, window, cx);
                    state.set_searchable(false, cx);
                    // Nor a scrollbar: it grows to its lines and a wheel scrolls past them (the
                    // bar ran past the box's rounded edge)
                    state.set_scrollbar_renderer(Some(std::rc::Rc::new(|_, _, _| {
                        gpui_kit::IntoElement::into_any_element(gpui_kit::div())
                    })));
                }
            });
            if !numbers {
                // Nor the strip of gutter marks: the editor keeps its width while a collection is there
                self.marks.dispose(cx);
                self.change_marks.dispose(cx);
            }
            self.editor.update(cx, |state, cx| {
                if let Some(hint) = hint {
                    state.set_placeholder(hint, window, cx);
                }
            });
        }
        if std::mem::take(&mut self.pending) {
            let editable = self.editable;
            self.editor.update(cx, |state, cx| state.set_readonly(!editable, cx));
            self.apply_errors(cx);
        }
        let height = self.height(cx);
        let zoom = code_zoom();
        let editor = Editor::new(&self.editor)
            .when(zoom != 1.0, |e| e.text_size(cx.theme().mono_font_size * zoom))
            .readonly(!self.editable)
            .bordered(self.bordered)
            // An input: the box around it is its frame and background
            // A numbered input keeps a gap between its numbers and its text
            .when(self.input, |e| {
                let gap = if self.numbered_input { px(theme::SM) } else { px(0.) };
                e.gutter_style(GutterStyle::default().with_gap(gap)).appearance(false)
            })
            .when_some(height, |e, h| e.h(h))
            .when(height.is_none(), |e| e.h_full());
        let id = cx.entity_id();
        // Before the borrows below: the overlay's actions need the context
        let overlay = if self.cells.marks.borrow().is_empty() { Vec::new() } else { self.cell_overlay(cx) };
        let list = self.errors.iter().enumerate().map(|(i, (line, message))| {
            let line = *line;
            h_flex()
                .id(SharedString::from(format!("code-{id}-error-{i}")))
                .w_full()
                .min_h(px(theme::TARGET_MIN))
                .px(px(theme::SM))
                .gap(px(theme::SM))
                .items_start()
                .rounded(px(theme::RADIUS))
                .cursor_pointer()
                .hover(|d| d.bg(color::hover()))
                .child(div().flex_none().mt(px(5.)).w(px(3.)).h(px(14.)).rounded(px(1.)).bg(color::danger()))
                .child(
                    div()
                        .flex_none()
                        .py(px(3.))
                        .text_sm()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(color::danger())
                        .child(format!("Line {line}")),
                )
                .child(div().flex_1().min_w_0().py(px(3.)).text_sm().child(message.clone()))
                .on_click(cx.listener(move |this, _, window, cx| this.go_to_line(line, window, cx)))
                .test_support()
        });
        let has_errors = self.error_list && !self.errors.is_empty();
        v_flex()
            .w_full()
            .when(height.is_none(), |d| d.h_full())
            .gap(px(theme::XS))
            .child({
                // Tab takes the completion the menu shows (as Enter does); with no menu, it indents
                let state = self.editor.clone();
                let frame = self.cells.frame.clone();
                let has_cells = !self.cells.marks.borrow().is_empty();
                div()
                    .relative()
                    .w_full()
                    // A ▶ in the gutter runs its cell (before the editor takes the click)
                    .when(has_cells, |d| {
                        d.capture_any_mouse_down(cx.listener(|this, e: &gpui_kit::MouseDownEvent, _, cx| {
                            if e.button == gpui_kit::MouseButton::Left
                                && let Some(line) = this.cell_at(e.position, cx)
                            {
                                cx.emit(CellRun { line, what: cells::CellRunKind::Cell });
                                cx.stop_propagation();
                            }
                        }))
                    })
                    .min_h_0()
                    .when(height.is_none(), |d| d.flex_1())
                    .capture_action(move |_: &IndentInline, window, cx| {
                        let taken = state.update(cx, |s, cx| {
                            EditorMode::is_context_menu_open(s, cx)
                                && EditorMode::handle_context_menu_action(
                                    s,
                                    Box::new(Enter { secondary: false, shift: false }),
                                    window,
                                    cx,
                                )
                        });
                        if taken {
                            cx.stop_propagation();
                        }
                    })
                    .child(editor)
                    .when(has_cells, |d| {
                        d.child(
                            gpui_kit::canvas(move |bounds, _, _| frame.set(Some(bounds)), |_, _, _, _| {})
                                .absolute()
                                .size_full(),
                        )
                        .children(overlay)
                    })
            })
            .when(has_errors, |d| {
                d.child(
                    v_flex()
                        .flex_none()
                        .w_full()
                        .child(
                            h_flex()
                                .gap(px(theme::XS))
                                .px(px(theme::SM))
                                .text_xs()
                                .text_color(color::text_muted())
                                .child(Icon::new(IconName::CircleAlert).size(px(12.)).text_color(color::danger()))
                                .child(if self.errors.len() == 1 {
                                    "1 error".to_string()
                                } else {
                                    format!("{} errors", self.errors.len())
                                }),
                        )
                        .children(list),
                )
            })
    }
}
