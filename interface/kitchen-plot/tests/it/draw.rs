use kitchen_plot::model::layer::Points;
use kitchen_plot::{Chart, ChartGrid, Ink, Layer, Palette, Range2, draw};

#[test]
fn a_point_is_drawn_where_it_is_and_in_its_colour() {
    let c = Chart::with_extent(
        vec![Layer::Points(Points::new(Ink::instance(2), vec![(5.0, 5.0)]))],
        (0.0, 10.0),
        (0.0, 10.0),
        "",
        "",
    );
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

/// Moved from dsp-kitchen's palette with it.
#[test]
fn instance_colours_are_less_colourful_on_dark_plots() {
    use kitchen_plot::Pixel;
    use kitchen_plot::raster::palette::INSTANCE_COLORS;
    let spread = |c: Pixel| c.r.max(c.g).max(c.b) as f32 - c.r.min(c.g).min(c.b) as f32;
    let top = |c: Pixel| {
        if c.r >= c.g && c.r >= c.b {
            0
        } else if c.g >= c.b {
            1
        } else {
            2
        }
    };
    for (i, &want) in INSTANCE_COLORS.iter().enumerate() {
        let (light, dark) = (Palette::LIGHT.instance(i as u64), Palette::DARK.instance(i as u64));
        assert_eq!(light, want, "light plots keep the colours as they are");
        if spread(light) > 8.0 {
            let ratio = spread(dark) / spread(light);
            assert!((0.70..=0.80).contains(&ratio), "instance {i}: chroma ×{ratio}");
            assert_eq!(top(dark), top(light), "instance {i}: hue kept");
        }
    }
}

#[test]
fn heat_ends_are_its_stops() {
    for p in [Palette::DARK, Palette::LIGHT] {
        assert_eq!(p.heat(0.0), p.heat[0].1);
        assert_eq!(p.heat(1.0), p.heat[4].1);
        assert_eq!(p.heat(2.0), p.heat(1.0));
        assert_eq!(p.heat_table()[255], p.heat(1.0));
    }
    assert_eq!(Palette::DARK.heat(0.0), Palette::DARK.background, "quiet reads as background");
}

#[test]
fn rgb_ink_is_its_exact_colour() {
    assert_eq!(Palette::DARK.ink(Ink::Rgb(0x123456)), kitchen_plot::Pixel::rgb(0x12, 0x34, 0x56));
}
