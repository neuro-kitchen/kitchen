//! A table given newer values keeps how the user arranged it.

use std::sync::Arc;

use gpui_kit::{AppContext as _, TestAppContext};
use kitchen_ui::table::{Column, Selection, TableData, TableOptions, TableView, Toolbar};

fn data(labels: &[&str], rates: &[f64]) -> Arc<TableData> {
    Arc::new(TableData::new(
        "units",
        vec![
            Column::text("label", labels.iter().map(|l| Some(l.to_string().into())).collect()),
            Column::numbers("rate", rates.iter().map(|r| Some(*r)).collect()),
        ],
    ))
}

#[gpui_kit::test]
fn newer_values_keep_the_sort_the_filter_and_the_selection(cx: &mut TestAppContext) {
    let table = cx.new(|_| {
        TableView::new("t").with_options(
            TableOptions::default().selection(Selection::Multiple).toolbar(Toolbar::new(0).all("All labels")),
        )
    });
    table.update(cx, |t, cx| {
        t.set_data(data(&["good", "mua", "good"], &[1., 2., 3.]), cx);
        t.set_sort(Some((1, false)), cx);
        t.set_selected_rows([2], cx);
    });
    cx.run_until_parked();
    table.read_with(cx, |t, _| assert_eq!(t.shown_rows(), vec![2, 1, 0]));

    // A label changed: still sorted, still selected
    table.update(cx, |t, cx| t.update_data(data(&["good", "mua", "noise"], &[5., 2., 3.]), cx));
    cx.run_until_parked();
    table.read_with(cx, |t, _| {
        assert_eq!(t.sort(), Some((1, false)));
        assert_eq!(t.shown_rows(), vec![0, 2, 1]);
        assert_eq!(t.selected_rows(), vec![2]);
    });

    // A filter whose value is gone clears; a row that is gone leaves the selection
    table.update(cx, |t, cx| {
        t.set_filter(Some("noise".into()), cx);
        t.update_data(data(&["good", "mua"], &[5., 2.]), cx);
    });
    cx.run_until_parked();
    table.read_with(cx, |t, _| {
        assert!(t.filter().is_none());
        assert!(t.selected_rows().is_empty());
        assert_eq!(t.shown_rows(), vec![0, 1]);
    });

    // Other columns: a new table
    table.update(cx, |t, cx| {
        t.update_data(Arc::new(TableData::new("x", vec![Column::numbers("a", vec![Some(1.)])])), cx);
    });
    table.read_with(cx, |t, _| assert_eq!(t.sort(), None));
}
