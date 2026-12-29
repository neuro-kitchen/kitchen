//! The chart view.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    AppContext as _, Bounds, Context, EventEmitter, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    Render, RenderImage, SharedString, Styled as _, Task, Window, canvas, div, img, px, relative,
};
use kitchen_ui::theme::color;

use super::element::{hsla, lasso_path, x_axis, y_axis};
use crate::axes::{Margins, labels};
use crate::interact::{Hit, Lasso, PointIndex};
use crate::model::ChartGrid;
use crate::scale::{GridView as _, Range2};

/// What a drag does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Tool {
    #[default]
    Pan,
    /// Draws a lasso (Shift+drag pans).
    Lasso,
}

/// What happened on the chart.
#[derive(Debug, Clone, PartialEq)]
pub enum ChartEvent {
    /// A lasso closed on cell 0: the points inside it, and its polygon in the data's units.
    Lasso { hits: Vec<Hit>, polygon: Vec<(f32, f32)> },
    /// A click at `at` (data units): the point under it (`None`: empty space); `add` with Shift
    /// or Ctrl.
    Picked { hit: Option<Hit>, at: (f32, f32), add: bool },
    /// The visible range changed (zoom, pan, reset).
    Viewed(Range2),
}

/// A drawn image's key: the grid, the range and the size it was drawn for.
pub(super) type DrawKey = (usize, [u32; 4], u32, u32, bool);

pub struct ChartView {
    pub(super) grid: Arc<ChartGrid>,
    /// The points of cell 0, for picks and lassos (built in the background).
    pub(super) index: Option<Arc<PointIndex>>,
    pub(super) view: Option<Range2>,
    pub(super) tool: Tool,
    pub(super) lasso: Option<Lasso>,
    /// A press and the range then: a pan, or a click when it ends where it began.
    pub(super) press: Option<((f32, f32), Range2)>,
    pub(super) plot: Rc<Cell<Bounds<Pixels>>>,
    pub(super) image: Option<Arc<RenderImage>>,
    pub(super) drawn: Option<DrawKey>,
    /// The app's plot colours (`None`: the theme's light or dark).
    pub(super) palette: Option<crate::Palette>,
    pub(super) _draw: Option<Task<()>>,
    pub(super) _index: Option<Task<()>>,
}

impl EventEmitter<ChartEvent> for ChartView {}

impl ChartView {
    pub fn new(grid: Arc<ChartGrid>, cx: &mut Context<Self>) -> Self {
        let mut v = Self {
            grid: Arc::new(ChartGrid::of(Vec::new(), 1)),
            index: None,
            view: None,
            tool: Tool::Pan,
            lasso: None,
            press: None,
            plot: Rc::new(Cell::new(Bounds::default())),
            image: None,
            drawn: None,
            palette: None,
            _draw: None,
            _index: None,
        };
        v.set_chart(grid, false, cx);
        v
    }

    /// Shows `grid`; `keep_view` keeps the visible range (new data in the same units).
    pub fn set_chart(&mut self, grid: Arc<ChartGrid>, keep_view: bool, cx: &mut Context<Self>) {
        if !keep_view {
            self.view = None;
        }
        self.grid = grid.clone();
        self.index = None;
        self._index = Some(cx.spawn(async move |this, cx| {
            let index =
                cx.background_spawn(async move { grid.cells.first().map(|c| Arc::new(PointIndex::of(c))) }).await;
            let _ = this.update(cx, |v, _| v.index = index);
        }));
        cx.notify();
    }

    pub fn chart(&self) -> &Arc<ChartGrid> {
        &self.grid
    }

    pub fn set_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.tool = tool;
        self.lasso = None;
        cx.notify();
    }

    /// Whether its marks were drawn (they are, in the background, once it has a size).
    pub fn is_drawn(&self) -> bool {
        self.image.is_some()
    }

    /// The visible range.
    pub fn range(&self) -> Range2 {
        self.view.unwrap_or_else(|| self.grid.full())
    }

    /// Shows `view` (`None`: everything).
    pub fn set_view(&mut self, view: Option<Range2>, cx: &mut Context<Self>) {
        self.view = view;
        cx.emit(ChartEvent::Viewed(self.range()));
        cx.notify();
    }

    /// Draws in `palette` (an app whose plots stay dark in a light theme); `None`: the theme's.
    pub fn set_palette(&mut self, palette: Option<crate::Palette>, cx: &mut Context<Self>) {
        if self.palette != palette {
            self.palette = palette;
            cx.notify();
        }
    }

    /// Whether a lasso is drawn (being drawn, or kept after it closed).
    pub fn has_lasso(&self) -> bool {
        self.lasso.is_some()
    }

    /// Removes the lasso drawn (after the app used it).
    pub fn clear_lasso(&mut self, cx: &mut Context<Self>) {
        self.lasso = None;
        cx.notify();
    }
}

impl Render for ChartView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.palette.unwrap_or_else(|| crate::Palette::of(kitchen_ui::theme::is_dark()));
        self.request_draw(palette, cx);
        let r = self.range();
        let axes = labels(&self.grid, &r);
        let margins = Margins::for_cells(self.grid.cells.len());
        let (muted, line) = (color::text_muted(), color::accent());
        let cols = self.grid.cols.max(1);
        let rows = self.grid.rows();
        let cell = self.plot.clone();
        let me = cx.entity().downgrade();
        let lasso = self.lasso.as_ref().map(|l| l.path.clone());
        let lasso_tool = self.tool == Tool::Lasso;
        let plot = div()
            .id("kitchen-plot-area")
            .relative()
            .flex_1()
            .min_w_0()
            .h_full()
            .when(lasso_tool, |d| d.cursor_crosshair())
            .on_scroll(cx.listener(Self::on_scroll))
            .on_mouse_down(gpui_kit::MouseButton::Left, cx.listener(Self::on_down))
            .on_mouse_move(cx.listener(Self::on_move))
            .on_mouse_up(gpui_kit::MouseButton::Left, cx.listener(Self::on_up))
            .child(
                // Learns the plot's bounds; a new size draws again
                canvas(
                    move |b, _, cx| {
                        let resized = cell.get().size != b.size;
                        cell.set(b);
                        if resized {
                            // Once this frame is over: a view told to draw again during one is not
                            let me = me.clone();
                            cx.defer(move |cx| {
                                let _ = me.update(cx, |_, cx| cx.notify());
                            });
                        }
                    },
                    |_, _, _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .children(self.image.clone().map(|i| img(i).absolute().top_0().left_0().size_full()))
            .children(axes.titles.into_iter().map(|(i, title)| {
                let (fx, fy) = ((i % cols) as f32 / cols as f32, (i / cols) as f32 / rows as f32);
                div().absolute().left(relative(fx)).top(relative(fy)).px_1().text_xs().text_color(muted).child(title)
            }))
            .children(lasso.map(|p| lasso_path(p, line)));
        let names =
            if axes.y_name.is_empty() { axes.x_name.clone() } else { format!("{} vs {}", axes.y_name, axes.x_name) };
        let hint = if lasso_tool {
            "Drag: lasso · Shift+drag: move · wheel: zoom · double-click: all"
        } else {
            "Wheel: zoom (Shift: x, Alt: y) · drag: move · double-click: all"
        };
        v_flex()
            .size_full()
            .bg(hsla(palette.background))
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .pr(px(margins.right))
                    .pt(px(margins.top))
                    .child(y_axis(axes.y, margins, muted))
                    .child(plot),
            )
            .child(x_axis(axes.x, margins, muted))
            .child(
                h_flex()
                    .h(px(20.))
                    .flex_none()
                    .px_2()
                    .gap_2()
                    .border_t_1()
                    .border_color(color::border())
                    .child(div().flex_none().text_xs().text_color(muted).child(SharedString::from(names)))
                    .child(div().flex_1().min_w_0().truncate().text_xs().text_color(muted).text_right().child(hint)),
            )
    }
}
