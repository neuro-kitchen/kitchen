use kitchen_plot::time::{needs_rebuild, range_of, rows_in, visible_rows};
use kitchen_time::{ClockState, TimeBinding, TimeMode, TimeRange};

fn clock(t: f64) -> ClockState {
    ClockState { cursor: t, visible: TimeRange::new(0.0, 10.0) }
}

#[test]
fn bindings_pick_their_rows() {
    let times = [0.0, 1.0, 2.0, 3.0, 4.0];
    assert_eq!(visible_rows(&times, &TimeBinding::fixed(), &clock(2.5)), 0..5);
    assert_eq!(visible_rows(&times, &TimeBinding::on_reference(TimeMode::AtCursor), &clock(2.5)), 2..3);
    assert_eq!(visible_rows(&times, &TimeBinding::on_reference(TimeMode::Accumulate), &clock(2.5)), 0..3);
    let window = TimeBinding::on_reference(TimeMode::Window { before: 1.0, after: 1.0 });
    assert_eq!(visible_rows(&times, &window, &clock(2.0)), 1..4);
    assert_eq!(rows_in(&times, TimeRange::new(10.0, 20.0)), 5..5);
    assert!(range_of(&TimeBinding::fixed(), &clock(1.0)).is_none());
}

#[test]
fn static_charts_are_never_rebuilt() {
    assert!(!needs_rebuild(&TimeBinding::fixed(), &clock(1.0), &clock(2.0)));
    assert!(needs_rebuild(&TimeBinding::on_reference(TimeMode::AtCursor), &clock(1.0), &clock(2.0)));
}
