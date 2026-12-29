//! The chart view in a test window.

use std::sync::Arc;

use gpui_kit::{AppContext as _, TestAppContext, WindowOptions};
use kitchen_plot::gpui::ChartView;
use kitchen_plot::model::layer::Bars;
use kitchen_plot::{Chart, ChartGrid, Ink, Layer};

/// Shown once and left alone: no pointer, no click, nothing else that draws it again.
#[gpui_kit::test]
fn a_chart_is_drawn_as_soon_as_it_is_shown(cx: &mut TestAppContext) {
    let bars = Bars { ink: Ink::Grid, start: 0.0, width: 1.0, counts: vec![1.0, 10.0, 3.0] };
    let grid = Arc::new(ChartGrid::one(Chart::of(vec![Layer::Bars(bars)], "", "").unwrap()));
    let opening = cx.update(|cx| {
        gpui_kit::init(cx);
        cx.open_window(WindowOptions::default(), |_, cx| cx.new(|cx| ChartView::new(grid, cx)))
    });
    cx.run_until_parked();
    let window = kitchen_ui::window::ready(opening).expect("a window");
    cx.run_until_parked();
    assert!(window.read_with(cx, |chart, _| chart.is_drawn()).unwrap());
}
