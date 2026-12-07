use kitchen_time::{ClockState, TimeBinding, TimeMode, TimeQuery, TimeRange};

fn clock(cursor: f64, a: f64, b: f64) -> ClockState {
    ClockState { cursor, visible: TimeRange::new(a, b) }
}

#[test]
fn each_mode_asks_for_its_part_of_time() {
    let now = clock(5.0, 0.0, 10.0);
    let q = |mode| TimeBinding::on_reference(mode).query(&now);
    assert_eq!(q(TimeMode::Static), TimeQuery::All);
    assert_eq!(q(TimeMode::AtCursor), TimeQuery::LatestAt { t: 5.0 });
    assert_eq!(q(TimeMode::Window { before: 2.0, after: 0.5 }), TimeQuery::Range { range: TimeRange::new(3.0, 5.5) });
    assert_eq!(q(TimeMode::Visible), TimeQuery::Range { range: TimeRange::new(0.0, 10.0) });
    assert_eq!(q(TimeMode::Accumulate), TimeQuery::Range { range: TimeRange { start: f64::NEG_INFINITY, end: 5.0 } });
    assert_eq!(TimeBinding::default(), TimeBinding::fixed());
}

#[test]
fn a_view_asks_again_only_when_what_it_follows_moved() {
    let (a, moved, zoomed) = (clock(5.0, 0.0, 10.0), clock(6.0, 0.0, 10.0), clock(5.0, 2.0, 4.0));
    let b = |mode| TimeBinding::on_reference(mode);
    assert!(!b(TimeMode::Static).needs_update(&a, &moved));
    assert!(b(TimeMode::AtCursor).needs_update(&a, &moved));
    assert!(!b(TimeMode::AtCursor).needs_update(&a, &zoomed));
    assert!(!b(TimeMode::Visible).needs_update(&a, &moved));
    assert!(b(TimeMode::Visible).needs_update(&a, &zoomed));
}

#[test]
fn a_binding_is_saved_as_json() {
    let b = TimeBinding::on_reference(TimeMode::Window { before: 2.0, after: 0.0 });
    let json = serde_json::to_string(&b).unwrap();
    assert_eq!(json, r#"{"timeline":"time","mode":{"mode":"window","before":2.0,"after":0.0}}"#);
    assert_eq!(serde_json::from_str::<TimeBinding>(&json).unwrap(), b);
}
