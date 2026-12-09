use crate::time_panel::events::{Edge, EventTrack};

#[test]
fn intervals_are_added_in_order_moved_and_removed() {
    let mut t = EventTrack::new("groom");
    t.add(5.0, 6.0);
    let i = t.add(1.0, 2.0);
    assert_eq!(i, 0, "kept in time order");
    assert_eq!(t.intervals[0].label, "groom");
    assert_eq!(t.hit(5.02, 0.05), Some((1, Edge::Start)));
    assert_eq!(t.hit(1.5, 0.05), Some((0, Edge::Body)));
    assert_eq!(t.hit(3.0, 0.05), None);
    // Moving the first past the second reorders the track and keeps it selected
    t.selected = Some(0);
    let j = t.drag(0, Edge::Body, 6.0);
    assert_eq!((j, t.selected), (1, Some(1)));
    assert_eq!((t.intervals[1].start, t.intervals[1].end), (7.0, 8.0));
    // An edge never passes the other
    t.drag(0, Edge::End, 4.0);
    assert_eq!(t.intervals[0].end, 5.0);
    assert!(t.remove_selected());
    assert_eq!(t.intervals.len(), 1);
    assert!(!t.remove_selected());
    assert_eq!(t.within(0.0, 4.0).count(), 0);
}
