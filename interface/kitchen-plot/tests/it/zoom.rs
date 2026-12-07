use kitchen_plot::model::layer::Bars;
use kitchen_plot::scale::{GridView as _, Range2, Transform, cell_rects, pan, zoom, zoom_view};
use kitchen_plot::{Chart, ChartGrid, Ink, Layer};

#[test]
fn zoom_keeps_the_point_under_the_pointer() {
    assert_eq!(zoom((0.0, 10.0), 0.5, 0.5), (2.5, 7.5));
    assert_eq!(zoom((0.0, 10.0), 0.5, 0.0), (0.0, 5.0));
    let v = zoom_view(Range2::new((0.0, 10.0), (0.0, 10.0)), 0.5, (0.5, 0.5), true, false);
    assert_eq!(v, Range2::new((2.5, 7.5), (0.0, 10.0)));
}

#[test]
fn pan_moves_the_data_with_the_pointer() {
    let r = pan(Range2::new((0.0, 10.0), (0.0, 10.0)), (0.5, 0.5), (0.6, 0.4));
    assert!((r.x.0 + 1.0).abs() < 1e-5 && (r.y.0 + 1.0).abs() < 1e-5, "{r:?}");
}

#[test]
fn transforms_go_both_ways() {
    let grid = ChartGrid::of(vec![], 2);
    assert!(cell_rects(&grid, 100.0, 100.0, 0.0).is_empty());
    let rect = cell_rects(&ChartGrid::one(chart()), 200.0, 100.0, 6.0)[0];
    let t = Transform::new(rect, (0.0, 10.0), (0.0, 5.0));
    let p = t.to_px((2.5, 1.0));
    let back = t.to_data(p);
    assert!((back.0 - 2.5).abs() < 1e-4 && (back.1 - 1.0).abs() < 1e-4);
    assert_eq!(t.py(5.0), 0.0);
}

#[test]
fn histograms_fit_the_visible_bars() {
    let g = ChartGrid::one(chart());
    let (lo, hi) = g.cell_y(0, &Range2::new((2.0, 3.0), (0.0, 1.0)));
    assert!(lo == 0.0 && (hi - 3.3).abs() < 1e-4, "only the visible bar (3) counts: {hi}");
}

fn chart() -> Chart {
    Chart::of(vec![Layer::Bars(Bars { ink: Ink::Grid, start: 0.0, width: 1.0, counts: vec![1.0, 10.0, 3.0] })], "", "")
        .unwrap()
        .fit_y()
}
