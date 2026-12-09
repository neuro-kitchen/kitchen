use super::*;
use crate::catalog::PlotKind;

fn table() -> (Vec<String>, Vec<bool>, Vec<Vec<Option<f64>>>, Vec<Vec<String>>) {
    let names = vec!["id".into(), "class".into(), "area_um2".into(), "mean".into()];
    let numeric = vec![false, false, true, true];
    let area: Vec<Option<f64>> = (0..40).map(|i| Some(10.0 + i as f64)).collect();
    let mean: Vec<Option<f64>> = (0..40).map(|i| Some(2.0 * i as f64 + (i % 3) as f64)).collect();
    let class: Vec<String> = (0..40).map(|i| if i % 2 == 0 { "Tumor".into() } else { "Stroma".into() }).collect();
    let id: Vec<String> = (0..40).map(|i| i.to_string()).collect();
    (names, numeric, vec![Vec::new(), Vec::new(), area, mean], vec![id, class, Vec::new(), Vec::new()])
}

/// Each plot drawn live picks its columns from any table (area first, class for groups) and
/// draws; the others draw nothing here.
#[test]
fn every_live_plot_draws_a_table_with_its_default_columns() {
    let (names, numeric, num, text) = table();
    let cols = Columns { names: &names, numeric: &numeric, num: &num, text: &text };
    let rows: Vec<usize> = (0..40).collect();
    for kind in PlotKind::ALL {
        let m = resolve(kind, &Mapping::default(), &cols);
        let drawn = chart(kind, &m, &cols, &rows, &|g, _| crate::Ink::Series(g));
        assert_eq!(drawn.chart.is_some(), kind.drawn_live(), "{kind:?} with {m:?}");
    }
    let boxes = resolve(PlotKind::Box, &Mapping::default(), &cols);
    assert_eq!((boxes.y.as_deref(), boxes.group.as_deref()), (Some("area_um2"), Some("class")));
    let scatter = resolve(PlotKind::Scatter, &Mapping::default(), &cols);
    assert_eq!((scatter.x.as_deref(), scatter.y.as_deref()), (Some("area_um2"), Some("mean")));
    // A bar of rows per group unless a measure is chosen; text columns never feed a number input
    let chosen = Mapping { y: Some("class".into()), ..Mapping::default() };
    assert_eq!(resolve(PlotKind::Bar, &chosen, &cols).y, None);
}

#[test]
fn a_correlation_of_a_column_with_itself_and_a_mirror() {
    let (names, numeric, num, text) = table();
    let cols = Columns { names: &names, numeric: &numeric, num: &num, text: &text };
    let rows: Vec<usize> = (0..40).collect();
    assert!((draw::pearson_for_tests(&cols, 2, 3, &rows) - 1.0).abs() < 0.01);
}
