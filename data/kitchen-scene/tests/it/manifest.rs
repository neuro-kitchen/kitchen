use kitchen_contract::Format;
use kitchen_scene::{Archetype, Component, EntityEntry, EntityPath, SCENE_VERSION, Scene, SceneError, Storage};
use kitchen_time::{Alignment, TimeIndex};

fn storage(format: &str, path: &str) -> Storage {
    Storage { format: Format::parse(format).unwrap(), path: path.into(), array: None }
}

fn session() -> Scene {
    let mut s = Scene::new("mouse-12 session 3");
    let ap = EntityEntry::new(
        EntityPath::parse("/ephys/ap").unwrap(),
        Archetype::Series,
        "signal",
        storage("zarr", "ap.zarr"),
    )
    .with_index(TimeIndex::rate(30_000.0, 0.0, 1_350_000).unwrap());
    let kp = EntityEntry::new(
        EntityPath::parse("/behaviour/cam0/keypoints").unwrap(),
        Archetype::Keypoints,
        "table",
        storage("parquet", "cam0.dlc.parquet"),
    )
    .with_component(Component::Instance, "bodypart")
    .with_component(Component::Position2d, "xy")
    .with_index(TimeIndex::rate(100.0, 0.0, 4_500).unwrap())
    .with_alignment(Alignment::offset(1.5));
    s.add(ap).unwrap();
    s.add(kp).unwrap();
    s
}

#[test]
fn a_scene_is_saved_and_read_back() {
    let s = session();
    assert!(s.check().is_empty(), "{:?}", s.check());
    let back = Scene::from_json(&s.to_json()).unwrap();
    assert_eq!(back, s);
    let kp = back.entity(&EntityPath::parse("/behaviour/cam0/keypoints").unwrap()).unwrap();
    assert_eq!(
        kp.aligned_index().unwrap().index_at(1.55),
        Some(5),
        "1.55 s reference = 0.05 s on the camera = frame 5 at 100 Hz"
    );
    assert_eq!(back.matching("/behaviour/**").count(), 1);
    assert_eq!(back.of(Archetype::Series).count(), 1);
    assert_eq!(kp.label(), "keypoints");
}

#[test]
fn mistakes_are_listed() {
    let mut s = session();
    let mut bad = EntityEntry::new(
        EntityPath::parse("/video").unwrap(),
        Archetype::Video,
        "signal",
        storage("mp4", "../cam.mp4"),
    )
    .with_component(Component::Channel, "c")
    .with_index(TimeIndex::timestamps(vec![0.0, 0.1]));
    bad.timeline = "frames".into();
    s.entities.push(bad.clone());
    s.entities.push(bad);
    let problems: Vec<String> = s.check().into_iter().map(|p| p.message).collect();
    let has = |text: &str| problems.iter().any(|m| m.contains(text));
    assert!(has("is read from"), "{problems:?}");
    assert!(has("has no component"));
    assert!(has("is not one of the scene's"));
    assert!(has("relative and inside"));
    assert!(has("path listed twice") && has("listed twice"));
    assert!(
        s.add(EntityEntry::new(
            EntityPath::parse("/ephys/ap").unwrap(),
            Archetype::Table,
            "table",
            storage("parquet", "t.parquet")
        ))
        .is_err()
    );
}

#[test]
fn versions_are_checked() {
    assert!(matches!(Scene::from_json(r#"{"version": 99, "name": "x"}"#), Err(SceneError::Newer { found: 99, .. })));
    assert!(matches!(Scene::from_json(r#"{"name": "x"}"#), Err(SceneError::Invalid(_))));
    let minimal = Scene::from_json(r#"{"version": 1, "name": "x"}"#).unwrap();
    assert_eq!(minimal.version, SCENE_VERSION);
    assert_eq!(minimal.timelines[0].name, "time", "the reference timeline by default");
}
