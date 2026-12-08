//! Unit tests for `kitchen-table`: dataframe conversions, paging (`Pages` + `DataFrameRows`),
//! sorting/filtering, summaries, selection, color rules, and thumbnail caching.

use std::collections::BTreeSet;
use std::sync::Arc;

use gpui_kit::{Hsla, SharedString};

use crate::colors::{CellStyle, ColorRules, RowColorizer, RowStyle};
use crate::compute::{bar_fraction, bar_range, share};
use crate::source::Pages;
use crate::thumbnails::ThumbnailCache;
use crate::*;

#[test]
fn a_dataframe_becomes_plain_columns_and_matching_summaries() {
    use kitchen_dataframe::{ColumnData, ColumnMeta, Role, Table};
    let t = Table::from_columns(vec![
        ("label", ColumnData::OptText(vec![Some("good".into()), None])),
        ("rate", ColumnData::F64(vec![4.0, f64::NAN])),
    ])
    .unwrap()
    .with_meta("rate", ColumnMeta::role(Role::Measure).unit("Hz"))
    .unwrap();
    let d = TableData::from_table("units", &t);
    assert_eq!(d.rows(), 2);
    let spec = TableSpec::default();
    let theirs = t.summary(&TableData::summary_spec(&spec)).unwrap();
    assert_eq!(TableData::summaries_of(theirs), summarize(&d, &spec));
    assert_eq!(d.columns[0].values, Values::Text(vec![Some("good".into()), None]));
    assert_eq!(d.columns[1].values, Values::Number(vec![Some(4.0), None]));
    assert_eq!(d.columns[1].unit.as_ref().map(|u| u.as_ref()), Some("Hz"));
    assert_eq!(TableData::roles_of(&t), vec![Some("Other".into()), Some("Measure".into())]);
}

#[test]
fn dataframe_rows_pages_in_views_order() {
    let model = Arc::new(kitchen_dataframe::TableView {
        names: vec!["area".into(), "class".into()],
        text: vec![vec!["3".into(), "1".into(), "2".into()], vec!["b".into(), "a".into(), "b".into()]],
        num: vec![vec![Some(3.), Some(1.), Some(2.)], vec![None, None, None]],
        numeric: vec![true, false],
    });
    let rows = DataFrameRows::new(model, Arc::new(vec![0, 1, 2]), "t");
    let page = rows.rows(&RowView { sort: Some((0, true)), only: None }, 0, 10).unwrap();
    assert_eq!(page.rows, vec![1, 2, 0]);
    assert_eq!(page.total, 3);
    let only = rows.rows(&RowView { sort: None, only: Some((1, "b".into())) }, 0, 10).unwrap();
    assert_eq!(only.rows, vec![0, 2]);
}

#[test]
fn pages_are_asked_once_kept_near_and_dropped_with_the_view() {
    struct Numbers(usize);
    impl RowSource for Numbers {
        fn rows(&self, view: &RowView, start: usize, len: usize) -> Result<Page, String> {
            let mut all: Vec<usize> = (0..self.0).collect();
            if view.sort == Some((0, false)) {
                all.reverse();
            }
            let end = (start + len).min(all.len());
            let rows = all[start.min(end)..end].to_vec();
            let data = TableData::new("n", vec![Column::numbers("n", rows.iter().map(|r| Some(*r as f64)).collect())]);
            Ok(Page { start, total: all.len(), data, rows })
        }
    }
    let source = Arc::new(Numbers(10_000));
    let mut pages = Pages::new(source.clone(), 10_000);
    assert_eq!(pages.missing(0..40), vec![0]);
    assert!(pages.missing(0..40).is_empty(), "asked already");
    let g = pages.generation;
    pages.arrived(g, 0, source.rows(&pages.view, 0, PAGE));
    let (p, k) = pages.at(5).unwrap();
    assert_eq!(p.row(k), 5);
    assert_eq!(pages.missing(250..270), vec![1]);
    pages.set_view(RowView { sort: Some((0, false)), only: None });
    pages.arrived(g, 1, source.rows(&RowView::default(), PAGE, PAGE));
    assert!(pages.at(300).is_none());
    let g = pages.generation;
    pages.arrived(g, 0, source.rows(&pages.view, 0, PAGE));
    let (p, k) = pages.at(0).unwrap();
    assert_eq!(p.row(k), 9_999);
    for page in 0..40 {
        let rows = source.rows(&pages.view, page * PAGE, PAGE);
        pages.arrived(g, page, rows);
        pages.missing(page * PAGE..page * PAGE + 1);
    }
    assert!(pages.pages.len() <= KEPT + 1);
    assert!(pages.held_rows().len() <= (KEPT + 1) * PAGE);
}

fn iris_like() -> TableData {
    TableData::new(
        "t",
        vec![
            Column::numbers("x", vec![Some(1.), Some(2.), None, Some(4.), Some(4.)]).unit("cm"),
            Column::text("g", ["a", "b", "a", "c", "a"].iter().map(|s| Some(SharedString::from(*s))).collect()),
        ],
    )
}

#[test]
fn view_order_sorts_and_filters_and_clicks_select() {
    let t = iris_like();
    assert_eq!(view_order(&t, None, None), None);
    assert_eq!(view_order(&t, None, Some((1, "a"))), Some(vec![0, 2, 4]));
    assert_eq!(view_order(&t, Some((0, false)), Some((1, "a"))), Some(vec![4, 0, 2]));
    assert_eq!(view_order(&t, None, Some((0, "a"))), Some(vec![]));
    assert_eq!(distinct_text(&t, 1), vec![SharedString::from("a"), "b".into(), "c".into()]);
    assert!(distinct_text(&t, 0).is_empty());
    let order = [4, 0, 2];
    let none = BTreeSet::new();
    let (s, a) = click_selection(&none, None, &order, 1, Selection::Single, false, false);
    assert_eq!((s.iter().copied().collect::<Vec<_>>(), a), (vec![0], Some(0)));
    assert!(click_selection(&s, a, &order, 1, Selection::Single, false, true).0.is_empty());
    let (s, a) = click_selection(&none, None, &order, 0, Selection::Multiple, false, false);
    let (s, a) = click_selection(&s, a, &order, 2, Selection::Multiple, true, false);
    assert_eq!(s.iter().copied().collect::<Vec<_>>(), vec![0, 2, 4]);
    let (s, a) = click_selection(&s, a, &order, 1, Selection::Multiple, false, true);
    assert_eq!(s.iter().copied().collect::<Vec<_>>(), vec![2, 4]);
    let (s, _) = click_selection(&s, a, &order, 1, Selection::Multiple, false, true);
    assert_eq!(s.len(), 3);
    assert_eq!(click_selection(&s, a, &order, 9, Selection::Multiple, false, false).0, s);
    assert!(click_selection(&none, None, &order, 0, Selection::None, false, false).0.is_empty());
}

#[test]
fn bars_summaries_sorting_and_spec_round_trip() {
    let c = Column::numbers("s", vec![Some(0.5), Some(1.0), None]).bar();
    assert_eq!(bar_range(&c), Some((0., 1.)));
    assert_eq!(bar_range(&Column::numbers("s", vec![Some(-2.), Some(-1.)]).bar()), Some((-2., 0.)));
    assert_eq!(bar_range(&c.clone().bar_range(0., 2.)), Some((0., 2.)));
    assert_eq!(bar_fraction(0.5, (0., 1.)), 0.5);
    let spec = TableSpec { bins: 3, top_values: 2, ..TableSpec::default() };
    let s = summarize(&iris_like(), &spec);
    assert_eq!((s[0].rows, s[0].missing, s[0].unique), (5, 1, 3));
    assert_eq!(s[0].shape, Shape::Histogram { min: 1., max: 4., counts: vec![1, 1, 2] });
    assert_eq!(sort_order(&iris_like(), 0, true), vec![0, 1, 3, 4, 2]);
    assert_eq!(sort_order(&iris_like(), 0, false), vec![3, 4, 1, 0, 2]);
    assert_eq!(share(1, 1000), "<1%");
    let json = serde_json::to_string(&spec).unwrap();
    assert_eq!(serde_json::from_str::<TableSpec>(&json).unwrap(), spec);
}

#[test]
fn color_rules_and_thumbnail_cache_behave_predictably() {
    struct LabelColors;
    impl RowColorizer for LabelColors {
        fn row_style(&self, row: usize) -> RowStyle {
            RowStyle { background: (row == 0).then(Hsla::red), mark: None }
        }
        fn cell_style(&self, _row: usize, col: usize, text: &str, _n: Option<f64>) -> CellStyle {
            CellStyle { text: (col == 1 && text == "good").then(Hsla::green), background: None }
        }
    }
    let rules = ColorRules { row_colors: Arc::new(vec![Some(Hsla::blue())]), colorizer: Some(Arc::new(LabelColors)) };
    assert!(rules.has_marks());
    assert_eq!(rules.row_style(0), RowStyle { background: Some(Hsla::red()), mark: Some(Hsla::blue()) });
    assert_eq!(rules.cell_style(0, 1, "good", None).text, Some(Hsla::green()));

    struct StubProvider;
    impl ThumbnailProvider for StubProvider {
        fn styles(&self) -> Vec<ThumbnailStyle> {
            vec![ThumbnailStyle::new("template", "Template"), ThumbnailStyle::new("sem", "Template with SEM")]
        }
        fn render(&self, req: &ThumbnailRequest) -> Option<ThumbnailPixels> {
            ThumbnailPixels::new(req.width, req.height, vec![255; (req.width * req.height * 4) as usize])
        }
    }
    let mut cache = ThumbnailCache::new(Arc::new(StubProvider), ThumbnailState { enabled: true, ..Default::default() });
    assert_eq!(cache.active_style().as_deref(), Some("template"));
    assert!(cache.request(0));
    assert!(!cache.request(0), "already in flight");
    let g = cache.generation;
    cache.arrived(g, 0, None);
    assert_eq!(cache.len(), 1);
    cache.set_style("sem".into());
    assert_eq!(cache.len(), 0);
    cache.arrived(g, 0, None);
    assert_eq!(cache.len(), 0, "stale generation dropped");
}

#[test]
fn a_dataframe_source_summarises_its_base_rows() {
    use kitchen_dataframe::{ColumnData, Table, TableView as Model};
    let n = 200_000;
    let t = Table::from_columns(vec![
        ("area", ColumnData::F64((0..n).map(|i| (i % 1000) as f64).collect())),
        ("class", ColumnData::OptText((0..n).map(|i| Some(["Tumor", "Stroma"][i % 2].to_string())).collect())),
    ])
    .unwrap();
    // Every other row (a screen filter)
    let base: Vec<usize> = (0..n).step_by(2).collect();
    let rows = crate::DataFrameRows::new(std::sync::Arc::new(Model::of(&t)), std::sync::Arc::new(base), "cells");
    let started = std::time::Instant::now();
    let s = crate::RowSource::summaries(&rows, &TableSpec::default()).unwrap();
    eprintln!("200k rows summarised in {:?}", started.elapsed());
    assert_eq!((s[0].rows, s[0].missing, s[0].unique), (n / 2, 0, 500));
    assert_eq!((s[1].rows, s[1].unique), (n / 2, 1));
    assert!(matches!(&s[1].shape, Shape::Top { values, .. } if values[0].0.as_ref() == "Tumor"));
}
