use kitchen_plot::scale::{nice_step, tick_label, ticks, ticks_with_decimals};

#[test]
fn ticks_are_round_values() {
    assert_eq!(ticks((0.0, 10.0), 5), vec![0.0, 2.0, 4.0, 6.0, 8.0, 10.0]);
    assert_eq!(ticks((-50.0, 50.0), 4), vec![-50.0, 0.0, 50.0]);
    assert!(ticks((1.0, 1.0), 4).is_empty());
}

#[test]
fn steps_follow_one_two_five() {
    assert_eq!(nice_step(0.013), 0.02);
    assert_eq!(nice_step(3.0), 5.0);
    assert_eq!(nice_step(7.0), 10.0);
    assert_eq!(nice_step(0.0), 1.0);
    assert_eq!(nice_step(f64::NAN), 1.0);
}

#[test]
fn ticks_with_decimals_match_the_traces_axis() {
    assert_eq!(ticks_with_decimals(0.03, 0.97, 4), (vec![0.5], 1));
    let (v, d) = ticks_with_decimals(0.0, 1.0, 5);
    assert_eq!((v.len(), d), (6, 1));
    assert_eq!(ticks_with_decimals(-10.0, 10.0, 4), (vec![-10.0, -5.0, 0.0, 5.0, 10.0], 0));
}

#[test]
fn labels_are_short() {
    assert_eq!(tick_label(1500.0), "1500");
    assert_eq!(tick_label(25_000.0), "25k");
    assert_eq!(tick_label(0.25), "0.25");
    assert_eq!(tick_label(2.0), "2");
    assert_eq!(tick_label(0.0), "0");
}
