use kitchen_plot::model::layer::Points;
use kitchen_plot::{Chart, ChartGrid, Ink, Layer, Palette, Range2, draw};

#[test]
fn a_point_is_drawn_where_it_is_and_in_its_colour() {
    let c = Chart::with_extent(vec![Layer::Points(Points::new(Ink::instance(2), vec![(5.0, 5.0)]))], (0.0, 10.0), (0.0, 10.0), "", "");
    let p = Palette::LIGHT;
    let f = draw(&ChartGrid::one(c), &Range2::new((0.0, 10.0), (0.0, 10.0)), 101, 101, &p, 1.0);
    let centre = f.at(50, 50).unwrap();
    assert_ne!(centre, p.background, "the point is drawn");
    // Blended toward instance 2's colour
    let want = p.instance(2);
    assert!(centre.r.abs_diff(want.r) < 80 && centre.b.abs_diff(want.b) < 80, "{centre:?} vs {want:?}");
    assert_eq!(f.at(5, 95).unwrap(), p.background, "far from the point: background");
}

#[test]
fn frames_hand_over_their_bytes() {
    let f = draw(&ChartGrid::of(vec![], 1), &Range2::new((0.0, 1.0), (0.0, 1.0)), 4, 3, &Palette::DARK, 1.0);
    assert_eq!(f.to_rgba().len(), 4 * 3 * 4);
    assert_eq!(f.into_bgra().len(), 48);
}
