use kitchen_plot::charts::{Group, XyGroup, series, spatial2d, stat, xy};
use kitchen_plot::{Ink, Layer, Rows};

fn groups() -> Vec<Group> {
    vec![
        Group::new("a", Ink::instance(0), (0..200).map(|i| (i as f64 * 0.37).sin()).collect()),
        Group::new("b", Ink::instance(1), (0..200).map(|i| 1.0 + (i as f64 * 0.11).cos()).collect()),
    ]
}

#[test]
fn statistics_charts_have_their_layers_and_categories() {
    let g = groups();
    let h = stat::histogram(&g, 20, None, "v").unwrap();
    assert!(h.y_fit && h.y.0 == 0.0 && h.layers.len() == 2);
    let st = stat::histogram_stacked(&g, 20, None, "v").unwrap();
    let (Layer::Bars(top), Layer::Bars(first)) = (&st.layers[0], &st.layers[1]) else { panic!("bars") };
    assert_eq!(top.counts.iter().sum::<f32>(), 400.0, "the top layer is every value's total");
    assert_eq!(first.counts.iter().sum::<f32>(), 200.0);
    assert_eq!(top.ink, Ink::instance(1));
    let k = stat::kde(&g, "v").unwrap();
    assert_eq!(k.layers.len(), 4);
    let e = stat::ecdf(&g, "v").unwrap();
    assert_eq!(e.y, (0.0, 1.02));
    let b = stat::box_plot(&g, "v").unwrap();
    assert_eq!(b.x_categories, vec!["a", "b"]);
    let v = stat::violin(&g, "v").unwrap();
    assert!(v.layers.iter().any(|l| matches!(l, Layer::Area(_))));
    let eb = stat::error_bars(&g, stat::Spread::Sem, "v").unwrap();
    assert_eq!(eb.layers.len(), 4);
    let bars = stat::bar(&[("x".into(), 3.0, Ink::Grid), ("y".into(), -1.0, Ink::Grid)], "n").unwrap();
    assert!(bars.y.0 < -1.0);
    let m = stat::matrix(&[1.0, 0.5, 0.5, 1.0], 2, 2, vec!["u1".into(), "u2".into()], Some((0.0, 1.0)), "").unwrap();
    assert_eq!(m.x, (-0.5, 1.5));
    assert!(stat::histogram(&[Group::new("e", Ink::Grid, vec![f64::NAN])], 10, None, "").is_none());
}

#[test]
fn xy_charts_keep_rows_and_bin_points() {
    let pts: Vec<(f32, f32)> = (0..500).map(|i| ((i as f32 * 0.1).sin(), (i as f32 * 0.07).cos())).collect();
    let s = xy::scatter(
        vec![
            XyGroup::new(Ink::instance(2), pts.clone()).with_rows(Rows::of(None, (0..500).collect())),
            XyGroup::new(Ink::Unsorted, vec![(0.0, 0.0)]),
        ],
        1.5,
        "x",
        "y",
    )
    .unwrap();
    assert!(matches!(&s.layers[0], Layer::Points(p) if p.ink == Ink::Unsorted), "unsorted under");
    assert!(xy::line(vec![(Ink::Text, pts.clone())], "x", "y").is_some());
    assert!(
        xy::area(Ink::Grid, vec![0.0, 1.0], vec![0.0, 0.0], vec![1.0, 2.0], Some(vec![0.5, 1.0]), "", "").is_some()
    );
    let h = xy::hexbin(&pts, 20, "x", "y").unwrap();
    assert!(matches!(&h.layers[0], Layer::Polygons(p) if !p.values.is_empty()));
    let c = xy::contour(&pts, &[0.2, 0.5, 0.8], "x", "y").unwrap();
    assert_eq!(c.layers.len(), 3);
}

#[test]
fn series_charts_place_events_in_time() {
    let r = series::raster(
        &[("u1".into(), Ink::instance(1), vec![0.1, 0.5]), ("u2".into(), Ink::instance(2), vec![0.3])],
        Some((0.0, 1.0)),
        "time (s)",
    )
    .unwrap();
    assert_eq!(r.x, (0.0, 1.0));
    // Mid-way between bin edges: an event on an edge falls either side by rounding
    let events: Vec<f64> = (0..1000).map(|i| i as f64 * 0.01 + 0.005).collect();
    let p = series::psth(&events, &[2.0, 5.0], (-0.5, 0.5), 0.1, Ink::Grid).unwrap();
    let Layer::Bars(b) = &p.layers[0] else { panic!("bars") };
    assert!(b.counts.iter().all(|&c| (c - 100.0).abs() < 1.0), "100 Hz everywhere: {:?}", b.counts);
    assert!(series::amplitude(vec![XyGroup::new(Ink::instance(0), vec![(1.0, -80.0)])], "amplitude (µV)").is_some());
}

#[test]
fn spatial_charts_keep_the_whole_extent() {
    let path: Vec<(f32, f32)> = (0..100).map(|i| (i as f32, (i as f32 * 0.1).sin() * 10.0)).collect();
    let t = spatial2d::trajectory(&path, 0..10, Ink::Series(0), "cm").unwrap();
    assert!(t.x.1 > 99.0, "the range is the whole path's");
    assert!(spatial2d::trajectory(&path, 0..0, Ink::Series(0), "cm").unwrap().layers.is_empty());
    let occupancy = spatial2d::place_map(&path, 0.01, 10, None, "cm").unwrap();
    let Layer::Heatmap(h) = &occupancy.layers[0] else { panic!("heat map") };
    let total: f32 = h.values.iter().filter(|v| v.is_finite()).sum();
    assert!((total - 1.0).abs() < 1e-4, "100 samples of 10 ms: {total}");
    let probe = spatial2d::probe_layout(&[(0.0, 0.0), (16.0, 20.0)], &[(1, Ink::instance(3))]).unwrap();
    assert_eq!(probe.layers.len(), 2);
}
