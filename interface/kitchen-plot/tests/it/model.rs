use kitchen_plot::model::layer::{Bars, Marker, Points};
use kitchen_plot::{Chart, ChartGrid, Ink, Layer, Rows};

#[test]
fn a_chart_travels_as_json_and_back() {
    let chart = Chart::of(
        vec![
            Layer::Bars(Bars { ink: Ink::instance(3), start: -1.0, width: 0.5, counts: vec![1.0, 2.0] }),
            Layer::Points(Points::new(Ink::Unsorted, vec![(0.0, 1.0)]).with_rows(Rows::of(None, vec![7]))),
            Layer::Marker(Marker { x: 0.0 }),
        ],
        "lag (ms)",
        "pairs",
    )
    .unwrap()
    .fit_y();
    let grid = ChartGrid::one(chart);
    let back: ChartGrid = serde_json::from_str(&serde_json::to_string(&grid).unwrap()).unwrap();
    assert_eq!(back, grid);
    assert_eq!(back.rows(), 1);
}

#[test]
fn a_chart_pads_its_extent_and_needs_a_finite_value() {
    let c = Chart::of(vec![Layer::Points(Points::new(Ink::instance(0), vec![(0.0, 0.0), (10.0, 20.0)]))], "x", "y")
        .unwrap();
    assert!(c.x.0 < 0.0 && c.x.1 > 10.0 && c.y.1 > 20.0);
    assert!(Chart::of(vec![Layer::Points(Points::new(Ink::instance(0), vec![(f32::NAN, 1.0)]))], "", "").is_none());
    assert_eq!(
        Chart::of(vec![Layer::Bars(Bars { ink: Ink::Grid, start: 0.0, width: 1.0, counts: vec![4.0] })], "", "")
            .unwrap()
            .from_zero()
            .y
            .0,
        0.0
    );
}

#[test]
fn a_grid_counts_its_rows() {
    let c = Chart::of(vec![Layer::Points(Points::new(Ink::Grid, vec![(0.0, 0.0)]))], "", "").unwrap();
    assert_eq!(ChartGrid::of(vec![c.clone(); 5], 2).rows(), 3);
    assert_eq!(ChartGrid::of(vec![c], 0).cols, 1);
}
