use kitchen_plot::model::layer::{Area, Axis, Heatmap, Lines, Polygons, Rules};
use kitchen_plot::{Chart, ChartGrid, Ink, Layer, Palette, Range2, draw};

fn render(layer: Layer) -> (kitchen_plot::Frame, Palette) {
    let c = Chart::with_extent(vec![layer], (0.0, 10.0), (0.0, 10.0), "", "");
    let p = Palette::LIGHT;
    (draw(&ChartGrid::one(c), &Range2::new((0.0, 10.0), (0.0, 10.0)), 100, 100, &p, 1.0), p)
}

fn inked(f: &kitchen_plot::Frame, p: &Palette, x: u32, y: u32) -> bool {
    let px = f.at(x, y).unwrap();
    px != p.background && px != p.grid && px.r.abs_diff(p.background.r) > 30
}

#[test]
fn lines_are_drawn_in_both_directions() {
    let (f, p) = render(Layer::Lines(Lines::one(Ink::Text, vec![(9.0, 5.0), (1.0, 5.0)])));
    assert!(inked(&f, &p, 50, 50), "a right-to-left line is drawn");
}

#[test]
fn polygons_and_areas_fill_their_inside_only() {
    let (f, p) = render(Layer::Polygons(Polygons::new(Ink::Text, vec![Polygons::rect(2.0, 2.0, 8.0, 8.0)])));
    assert!(inked(&f, &p, 50, 50) && !inked(&f, &p, 5, 5));
    let area = Area {
        ink: Ink::Text,
        alpha: 1.0,
        along: Axis::Y,
        at: vec![1.0, 9.0],
        lower: vec![4.0, 4.0],
        upper: vec![6.0, 6.0],
    };
    let (f, p) = render(Layer::Area(area));
    assert!(inked(&f, &p, 50, 50) && !inked(&f, &p, 20, 50));
}

#[test]
fn heat_maps_colour_by_value_and_skip_nan() {
    let h = Heatmap {
        x: (0.0, 10.0),
        y: (0.0, 10.0),
        cols: 2,
        rows: 1,
        values: vec![0.0, f32::NAN],
        range: Some((0.0, 1.0)),
    };
    let (f, p) = render(Layer::Heatmap(h));
    assert_eq!(f.at(25, 50).unwrap(), p.heat(0.0));
    assert_ne!(f.at(75, 50).unwrap(), p.heat(1.0));
}

#[test]
fn rules_draw_vertical_segments() {
    let (f, p) = render(Layer::Rules(Rules::new(Ink::Text, vec![[(5.0, 1.0), (5.0, 9.0)]])));
    assert!(inked(&f, &p, 50, 50) && !inked(&f, &p, 20, 50));
}
