//! A chart in a view, following the workspace: built again when the clock moves (as its time
//! binding asks) or the selection changes, its lasso and clicks turned into the selection.
//! The chart itself is kitchen-plot's ([`ChartView`]); what to draw is the app's builder.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{
    AppContext as _, Context, Entity, EventEmitter, IntoElement, ParentElement as _, Render, Styled as _, Subscription,
    Window, div,
};
use kitchen_plot::gpui::{ChartEvent, ChartView, Tool};
use kitchen_plot::interact::{rows_of, selected_of};
use kitchen_plot::{ChartGrid, Hit, Ink, Layer};
use kitchen_scene::{EntityId, Selected, Selection};
use kitchen_time::{ClockState, TimeBinding};

use crate::clock::Clock;
use crate::selection::SelectionModel;

/// Builds the chart for the clock's state and the selection (`None`: nothing to show yet).
pub type BuildChart = Rc<dyn Fn(&ClockState, &Selection) -> Option<ChartGrid>>;

/// What a plot view tells the app.
#[derive(Clone, Debug, PartialEq)]
pub enum PlotEvent {
    /// A lasso closed: the rows inside it (by entity) and its polygon in the data's units.
    Lasso { rows: Vec<(Option<EntityId>, u64)>, polygon: Vec<(f32, f32)> },
}

pub struct PlotView {
    chart: Entity<ChartView>,
    build: BuildChart,
    binding: TimeBinding,
    /// The entity the chart's instances belong to (what a click or a lasso selects).
    entity: Option<EntityId>,
    clock: Entity<Clock>,
    selection: Entity<SelectionModel>,
    last: ClockState,
    _subs: Vec<Subscription>,
}

impl EventEmitter<PlotEvent> for PlotView {}

impl PlotView {
    pub fn new(
        build: BuildChart,
        binding: TimeBinding,
        entity: Option<EntityId>,
        clock: Entity<Clock>,
        selection: Entity<SelectionModel>,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = clock.read(cx).state();
        let grid = build(&state, selection.read(cx).get()).unwrap_or_else(|| ChartGrid::of(Vec::new(), 1));
        let chart = cx.new(|cx| ChartView::new(Arc::new(grid), cx));
        let subs = vec![
            cx.observe(&clock, |this: &mut Self, clock, cx| {
                let now = clock.read(cx).state();
                if this.binding.needs_update(&this.last, &now) {
                    this.rebuild(cx);
                }
                this.last = now;
            }),
            cx.subscribe(&selection, |this: &mut Self, _, _, cx| this.rebuild(cx)),
            cx.subscribe(&chart, |this: &mut Self, _, e: &ChartEvent, cx| this.on_chart(e, cx)),
        ];
        Self { chart, build, binding, entity, clock, selection, last: state, _subs: subs }
    }

    pub fn chart(&self) -> &Entity<ChartView> {
        &self.chart
    }

    /// What a drag does (a lasso, or moving the view).
    pub fn set_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        self.chart.update(cx, |c, cx| c.set_tool(tool, cx));
    }

    /// Builds the chart again (new data, new settings), keeping the visible range.
    pub fn rebuild(&mut self, cx: &mut Context<Self>) {
        let state = self.clock.read(cx).state();
        if let Some(grid) = (self.build)(&state, self.selection.read(cx).get()) {
            self.chart.update(cx, |c, cx| c.set_chart(Arc::new(grid), true, cx));
        }
    }

    fn on_chart(&mut self, e: &ChartEvent, cx: &mut Context<Self>) {
        let grid = self.chart.read(cx).chart().clone();
        let Some(chart) = grid.cells.first() else { return };
        match e {
            ChartEvent::Lasso { hits, polygon } => {
                if let Some(entity) = self.entity {
                    let items = selected_of(chart, hits, entity);
                    self.selection.update(cx, |s, cx| s.replace(items, cx));
                }
                cx.emit(PlotEvent::Lasso { rows: rows_of(chart, hits), polygon: polygon.clone() });
            }
            ChartEvent::Picked { hit, add, .. } => {
                let Some(entity) = self.entity else { return };
                match hit.and_then(|h| instance_of(chart, h)) {
                    Some(k) => {
                        let item = Selected { entity, instance: Some(k) };
                        self.selection.update(cx, |s, cx| if *add { s.toggle(item, cx) } else { s.set(item, cx) });
                    }
                    None if !add => self.selection.update(cx, |s, cx| s.clear(cx)),
                    None => {}
                }
            }
            ChartEvent::Viewed(_) => {}
        }
    }
}

/// The instance a hit point belongs to, by its layer's ink.
fn instance_of(chart: &kitchen_plot::Chart, hit: Hit) -> Option<kitchen_scene::InstanceKey> {
    match chart.layers.get(hit.layer)? {
        Layer::Points(p) => match p.ink {
            Ink::Instance(k) => Some(k),
            _ => None,
        },
        _ => None,
    }
}

impl Render for PlotView {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(self.chart.clone())
    }
}
