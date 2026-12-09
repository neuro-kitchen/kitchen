//! Cells in a [`CodeView`], after VS Code's: the owner finds them (a `# %%` line starts one) and
//! hands their mark lines here. Each mark line gets a ▶ in the gutter, a faint band, a separator
//! across the editor, Run Cell · Run Above · Run Below at its end and its language's chip; the
//! cell holding the caret is framed (a bar in the gutter along it, accent lines above and below).
//! A run asked for is a [`CellRun`].

use std::cell::{Cell as StdCell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::h_flex;
use gpui_kit::component::input::{GutterColumn, InputHitArea, LineDecoration, LineDecorationProvider};
use gpui_kit::{
    AnyElement, App, Bounds, Context, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels, Point,
    SharedString, Styled as _, div, px,
};

use super::CodeView;
use crate::theme::{self, color};

/// A cell's mark line, as the editor shows it.
#[derive(Clone, Debug, PartialEq)]
pub struct CellMark {
    /// The mark line (0-based).
    pub line: usize,
    /// Its language's chip (`Py`, `SQL`, `Rs`).
    pub label: SharedString,
    /// The chip's fill.
    pub color: Hsla,
}

/// A run asked for from the cell whose mark is on `line`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellRun {
    /// The mark line (0-based).
    pub line: usize,
    /// What runs.
    pub what: CellRunKind,
}

/// What a [`CellRun`] runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellRunKind {
    /// The cell (▶, Run Cell).
    Cell,
    /// The cells above it, in order.
    Above,
    /// It and the cells below it, in order.
    Below,
}

/// The cells' marks and where the editor was last painted (the overlay follows it).
#[derive(Default)]
pub(super) struct Cells {
    pub(super) marks: Rc<RefCell<Vec<CellMark>>>,
    pub(super) frame: Rc<StdCell<Option<Bounds<Pixels>>>>,
}

/// The ▶ and the band, painted by the editor with its rows.
pub(super) struct Provider(pub(super) Rc<RefCell<Vec<CellMark>>>);

impl LineDecorationProvider for Provider {
    fn line_decorations(&self, rows: Range<usize>, _: &App) -> Vec<LineDecoration> {
        self.0
            .borrow()
            .iter()
            .filter(|m| rows.contains(&m.line))
            .map(|m| {
                LineDecoration::new(m.line)
                    .with_background(color::accent_mark().opacity(0.06))
                    .with_gutter_icon(IconName::Play.path(), color::accent_mark())
            })
            .collect()
    }

    fn has_gutter_icons(&self) -> bool {
        !self.0.borrow().is_empty()
    }
}

impl CodeView {
    /// Shows these cells' marks (none: a plain script).
    pub fn set_cells(&mut self, marks: Vec<CellMark>, cx: &mut Context<Self>) {
        if *self.cells.marks.borrow() == marks {
            return;
        }
        *self.cells.marks.borrow_mut() = marks;
        self.editor.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    /// The caret's line (0-based).
    pub fn cursor_line(&self, cx: &App) -> usize {
        self.editor.read(cx).cursor_position().line as usize
    }

    /// The caret's line and column (0-based).
    pub fn cursor_point(&self, cx: &App) -> (usize, usize) {
        let p = self.editor.read(cx).cursor_position();
        (p.line as usize, p.character as usize)
    }

    /// The mark line whose ▶ is under `position` (window coordinates).
    pub(super) fn cell_at(&self, position: Point<Pixels>, cx: &App) -> Option<usize> {
        let hit = self.editor.read(cx).hit_test(position)?;
        let InputHitArea::Gutter { column: Some(GutterColumn::Icons), .. } = hit.area else { return None };
        let row = hit.row?;
        self.cells.marks.borrow().iter().any(|m| m.line == row).then_some(row)
    }

    /// The cell holding the caret: its mark line and its end (exclusive), when it is in one.
    fn active_cell(&self, cx: &App) -> Option<(usize, usize)> {
        let caret = self.cursor_line(cx);
        let marks = self.cells.marks.borrow();
        let i = marks.iter().rposition(|m| m.line <= caret)?;
        let end = marks.get(i + 1).map_or_else(|| self.text(cx).split('\n').count(), |m| m.line);
        Some((marks[i].line, end))
    }

    /// Over the editor (placed from its last paint): the separator, actions and chip of each
    /// visible mark, and the active cell's frame.
    pub(super) fn cell_overlay(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let Some(frame) = self.cells.frame.get() else { return Vec::new() };
        let active = self.active_cell(cx);
        let marks = self.cells.marks.borrow().clone();
        let (fh, fy) = (frame.size.height.as_f32(), frame.origin.y);
        let mut out = Vec::new();
        // The active cell's frame: its top and bottom rows, clamped to what shows
        if let Some((head, end)) = active {
            let editor = self.editor.read(cx);
            let top = editor.row_bounds(head).map(|r| (r.origin.y - fy).as_f32());
            let bottom = editor.row_bounds(end.saturating_sub(1)).map(|r| (r.origin.y + r.size.height - fy).as_f32());
            let (y0, y1) = (top.unwrap_or(0.).max(0.), bottom.unwrap_or(fh).min(fh));
            if y1 > y0 {
                out.push(
                    div()
                        .absolute()
                        .left_0()
                        .top(px(y0))
                        .w(px(2.))
                        .h(px(y1 - y0))
                        .bg(color::accent_mark())
                        .into_any_element(),
                );
                if let Some(b) = bottom.filter(|b| *b <= fh && *b >= 0.) {
                    out.push(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(b - 1.))
                            .h(px(1.))
                            .bg(color::accent_mark().opacity(0.5))
                            .into_any_element(),
                    );
                }
            }
        }
        for m in marks {
            let Some(row) = self.editor.read(cx).row_bounds(m.line) else { continue };
            let top = (row.origin.y - fy).as_f32();
            let h = row.size.height.as_f32();
            if top < 0. || top + h > fh {
                continue;
            }
            let is_active = active.is_some_and(|(head, _)| head == m.line);
            let edge = if is_active { color::accent_mark().opacity(0.5) } else { color::border() };
            out.push(div().absolute().left_0().right_0().top(px(top)).h(px(1.)).bg(edge).into_any_element());
            let action = |id: &'static str, text: &'static str, what: CellRunKind, cx: &mut Context<Self>| {
                let line = m.line;
                div()
                    .id(gpui_kit::ElementId::Name(format!("{id}-{line}").into()))
                    .px(px(theme::XS))
                    .rounded(px(theme::RADIUS_SM))
                    .text_color(color::text_muted())
                    .cursor_pointer()
                    .hover(|d| d.bg(color::hover()).text_color(color::text()))
                    .on_mouse_down(
                        gpui_kit::MouseButton::Left,
                        cx.listener(move |_, _, _, cx| {
                            cx.emit(CellRun { line, what });
                            cx.stop_propagation();
                        }),
                    )
                    .child(text)
            };
            let row_el = h_flex()
                .absolute()
                .right(px(theme::SM + 6.))
                .top(px(top + (h - 16.) / 2.))
                .h(px(16.))
                .gap(px(theme::XS))
                .items_center()
                .text_xs()
                .child(action("cell-run", "Run Cell", CellRunKind::Cell, cx))
                .child(action("cell-run-above", "Run Above", CellRunKind::Above, cx))
                .child(action("cell-run-below", "Run Below", CellRunKind::Below, cx))
                .child(
                    div()
                        .h(px(16.))
                        .px(px(5.))
                        .flex()
                        .items_center()
                        .rounded(px(theme::RADIUS_SM))
                        .bg(m.color)
                        .text_color(gpui_kit::white())
                        .child(m.label.clone()),
                );
            out.push(row_el.into_any_element());
        }
        out
    }
}
