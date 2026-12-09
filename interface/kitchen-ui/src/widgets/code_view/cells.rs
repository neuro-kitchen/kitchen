//! Cells in a [`CodeView`]: the owner finds them (a `# %%` line starts one) and hands their mark
//! lines here. Each mark line gets a ▶ in the gutter (a click runs the cell: [`CellRun`]), a faint
//! band, a line above it across the editor, and its language's chip at the line's end.

use std::cell::{Cell as StdCell, RefCell};
use std::ops::Range;
use std::rc::Rc;

use gpui_kit::assets::IconName;
use gpui_kit::component::input::{GutterColumn, InputHitArea, LineDecoration, LineDecorationProvider};
use gpui_kit::{
    AnyElement, App, Bounds, Context, Hsla, IntoElement, ParentElement as _, Pixels, Point, SharedString, Styled as _,
    div, px,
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

/// The ▶ of the cell whose mark is on `line` was clicked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CellRun {
    /// The mark line (0-based).
    pub line: usize,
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

    /// The mark line whose ▶ is under `position` (window coordinates).
    pub(super) fn cell_at(&self, position: Point<Pixels>, cx: &App) -> Option<usize> {
        let hit = self.editor.read(cx).hit_test(position)?;
        let InputHitArea::Gutter { column: Some(GutterColumn::Icons), .. } = hit.area else { return None };
        let row = hit.row?;
        self.cells.marks.borrow().iter().any(|m| m.line == row).then_some(row)
    }

    /// The line above each visible cell and its chip, over the editor (placed from its last paint).
    pub(super) fn cell_overlay(&self, cx: &App) -> Vec<AnyElement> {
        let Some(frame) = self.cells.frame.get() else { return Vec::new() };
        let editor = self.editor.read(cx);
        self.cells
            .marks
            .borrow()
            .iter()
            .filter_map(|m| {
                let row = editor.row_bounds(m.line)?;
                let top = (row.origin.y - frame.origin.y).as_f32();
                let h = row.size.height.as_f32();
                if top < 0. || top + h > frame.size.height.as_f32() {
                    return None;
                }
                let line =
                    div().absolute().left_0().right_0().top(px(top)).h(px(1.)).bg(color::accent_mark().opacity(0.5));
                let chip = div()
                    .absolute()
                    .right(px(theme::SM + 6.))
                    .top(px(top + (h - 16.) / 2.))
                    .h(px(16.))
                    .px(px(5.))
                    .flex()
                    .items_center()
                    .rounded(px(theme::RADIUS_SM))
                    .bg(m.color)
                    .text_xs()
                    .text_color(gpui_kit::white())
                    .child(m.label.clone());
                Some([line.into_any_element(), chip.into_any_element()])
            })
            .flatten()
            .collect()
    }
}
