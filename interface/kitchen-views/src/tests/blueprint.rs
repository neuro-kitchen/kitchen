use kitchen_time::{TimeBinding, TimeMode};

use crate::blueprint::{BLUEPRINT_VERSION, Blueprint, ViewKind, ViewSpec};

#[test]
fn a_blueprint_is_saved_and_opened_again() {
    let mut b = Blueprint::default();
    b.put(ViewSpec {
        id: "traces".into(),
        kind: ViewKind::TimePanel,
        title: "Traces".into(),
        entities: vec!["/ephys/**".into()],
        time: TimeBinding::on_reference(TimeMode::Visible),
        settings: serde_json::json!({ "channels": [0, 1, 2] }),
    });
    b.put(ViewSpec {
        id: "speed".into(),
        kind: ViewKind::Plot("histogram".into()),
        title: "Speed".into(),
        entities: vec![],
        time: TimeBinding::fixed(),
        settings: serde_json::Value::Null,
    });
    b.visible = Some((1.0, 5.0));
    let back = Blueprint::from_json(&b.to_json()).unwrap();
    assert_eq!(back, b);
    assert_eq!(back.view("speed").unwrap().kind, ViewKind::Plot("histogram".into()));
    let mut newer = b.clone();
    newer.version = BLUEPRINT_VERSION + 1;
    assert!(Blueprint::from_json(&newer.to_json()).is_err());
}
