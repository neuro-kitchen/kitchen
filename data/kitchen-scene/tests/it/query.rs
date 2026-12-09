use kitchen_scene::{EntityId, EntityPath, InstanceKey, Resolution, SceneQuery, Selected, Selection};
use kitchen_time::{ClockState, TimeBinding, TimeMode, TimeQuery, TimeRange};

#[test]
fn a_view_asks_for_what_its_binding_says() {
    let clock = ClockState { cursor: 5.0, visible: TimeRange::new(0.0, 10.0) };
    let q = SceneQuery::for_view(
        EntityPath::parse("/ephys/ap").unwrap(),
        &TimeBinding::on_reference(TimeMode::Visible),
        &clock,
        Some(800),
    );
    assert_eq!(q.time, TimeQuery::Range { range: TimeRange::new(0.0, 10.0) });
    assert_eq!(q.resolution, Resolution::Columns { columns: 800 });
    let back: SceneQuery = serde_json::from_str(&serde_json::to_string(&q).unwrap()).unwrap();
    assert_eq!(back, q);
}

#[test]
fn one_selection_is_shared_and_toggled() {
    let (sorting, video) = (EntityId::new(), EntityId::new());
    let unit = |k| Selected { entity: sorting, instance: Some(InstanceKey(k)) };
    let mut s = Selection::default();
    s.set(unit(3));
    s.toggle(unit(7));
    s.extend([unit(7), unit(9)]);
    assert_eq!(s.instances_of(sorting).into_iter().map(|k| k.0).collect::<Vec<_>>(), vec![3, 7, 9]);
    assert_eq!(s.focus(), Some(unit(9)));
    s.toggle(unit(3));
    assert_eq!(s.items().len(), 2);
    assert!(s.touches(sorting) && !s.touches(video));
    s.clear();
    assert!(s.is_empty());
}
