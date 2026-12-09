use std::sync::Arc;

use kitchen_contract::Format;
use kitchen_dataframe::Table;
use kitchen_dataframe::arrow::array::{ArrayRef, Float64Array, Int64Array};
use kitchen_scene::{
    Archetype, Component, EntityEntry, EntityPath, Resolution, Scene, SceneQuery, Storage, TimeSource,
};
use kitchen_scene_store::{Answer, DenseSource, MemorySignal, Store};
use kitchen_time::{Alignment, TimeIndex, TimeQuery, TimeRange};

fn storage(format: &str, path: &str) -> Storage {
    Storage { format: Format::parse(format).unwrap(), path: path.into(), array: None }
}

/// A scene folder of its own (`name`: tests run in parallel): a 4-channel signal at 1 kHz (raw .bin), spikes in Parquet on a clock 2 s
/// behind, a video of 10 frames at 10 fps.
fn session(name: &str) -> (std::path::PathBuf, Scene, Vec<f32>) {
    let dir = crate::scratch(name);
    let (channels, samples) = (4usize, 20_000usize);
    let data: Vec<f32> = (0..channels * samples)
        .map(|k| ((k * 7919) % 1001) as f32 - 500.0 + if k % 4 == 1 && (k / 4) % 5000 == 77 { 9000.0 } else { 0.0 })
        .collect();
    let bytes: Vec<u8> = data.iter().flat_map(|v| v.to_le_bytes()).collect();
    std::fs::write(dir.join("ap.bin"), bytes).unwrap();
    std::fs::write(
        dir.join("ap.meta"),
        r#"{"channels": 4, "sample_rate_hz": 1000.0, "format": "float32", "order": "time_major"}"#,
    )
    .unwrap();
    let spikes = Table::from_arrays(vec![
        ("t", Arc::new(Float64Array::from(vec![0.5, 1.0, 3.0, 9.0])) as ArrayRef),
        ("unit", Arc::new(Int64Array::from(vec![1, 2, 1, 3])) as ArrayRef),
    ])
    .unwrap();
    kitchen_dataframe::parquet::write_parquet_file(&spikes, &dir.join("spikes.parquet"), Default::default()).unwrap();

    let mut scene = Scene::new("test session");
    scene
        .add(EntityEntry::new(
            EntityPath::parse("/ephys/ap").unwrap(),
            Archetype::Series,
            "signal",
            storage("raw", "ap.bin"),
        ))
        .unwrap();
    let mut sp = EntityEntry::new(
        EntityPath::parse("/ephys/spikes").unwrap(),
        Archetype::Events,
        "events",
        storage("parquet", "spikes.parquet"),
    )
    .with_component(Component::Instance, "unit")
    .with_alignment(Alignment::offset(2.0));
    sp.time = TimeSource::Column { column: "t".into() };
    scene.add(sp).unwrap();
    scene
        .add(
            EntityEntry::new(
                EntityPath::parse("/cam0").unwrap(),
                Archetype::Video,
                "video",
                storage("mp4", "cam0.mp4"),
            )
            .with_index(TimeIndex::rate(10.0, 0.0, 10).unwrap()),
        )
        .unwrap();
    std::fs::write(dir.join("scene.json"), scene.to_json()).unwrap();
    (dir, scene, data)
}

#[test]
fn envelopes_are_exact_and_never_blank() {
    let (dir, _, data) = session("envelopes");
    let store = Store::open(&dir).unwrap();
    let mut q = SceneQuery::all(EntityPath::parse("/ephys/ap").unwrap());
    q.time = TimeQuery::Range { range: TimeRange::new(1.0, 17.999) };
    q.resolution = Resolution::Columns { columns: 100 };
    q.channels = vec![1, 3];
    let Answer::Envelope(e) = store.answer(&q).unwrap() else { panic!("an envelope") };
    assert!(e.complete, "small windows are folded straight from the samples");
    assert_eq!(e.samples, 1000..18_000);
    for (r, &c) in e.channels.iter().enumerate() {
        let row: Vec<f32> = (1000..18_000).map(|t| data[t * 4 + c]).collect();
        let lo = row.iter().copied().fold(f32::INFINITY, f32::min);
        let hi = row.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let got = &e.values[r * 100..(r + 1) * 100];
        assert_eq!(got.iter().map(|v| v[0]).fold(f32::INFINITY, f32::min), lo);
        assert_eq!(got.iter().map(|v| v[1]).fold(f32::NEG_INFINITY, f32::max), hi, "every spike shows");
    }
    // Latest at a time: one sample per channel
    q.time = TimeQuery::LatestAt { t: 2.0005 };
    let Answer::Samples(s) = store.answer(&q).unwrap() else { panic!("samples") };
    assert_eq!((s.samples, s.values), (2000..2001, vec![data[2000 * 4 + 1], data[2000 * 4 + 3]]));
    let _ = store.scene();
    let _ = MemorySignal::new(vec![0.0; 4], 2, 1.0).unwrap().shape();
}

#[test]
fn rows_and_frames_answer_in_reference_time() {
    let (dir, _, _) = session("rows");
    let store = Store::open(&dir).unwrap();
    let mut q = SceneQuery::all(EntityPath::parse("/ephys/spikes").unwrap());
    // The spikes' clock is 2 s behind: 0.5 s on it is 2.5 s here
    q.time = TimeQuery::Range { range: TimeRange::new(2.0, 5.5) };
    let Answer::Rows(r) = store.answer(&q).unwrap() else { panic!("rows") };
    assert_eq!((r.rows, r.times), (vec![0, 1, 2], vec![2.5, 3.0, 5.0]));
    q.time = TimeQuery::LatestAt { t: 4.0 };
    let Answer::Rows(r) = store.answer(&q).unwrap() else { panic!("rows") };
    assert_eq!(r.rows, vec![1]);
    q.time = TimeQuery::Range { range: TimeRange::new(20.0, 30.0) };
    assert!(matches!(store.answer(&q).unwrap(), Answer::Nothing));

    let mut v = SceneQuery::all(EntityPath::parse("/cam0").unwrap());
    v.time = TimeQuery::LatestAt { t: 0.35 };
    let Answer::Frames(f) = store.answer(&v).unwrap() else { panic!("frames") };
    assert_eq!((f.frames, f.times), (3..4, vec![0.3]));
    v.time = TimeQuery::Range { range: TimeRange::new(0.15, 0.45) };
    let Answer::Frames(f) = store.answer(&v).unwrap() else { panic!("frames") };
    assert_eq!(f.frames, 2..5);
    assert!(store.answer(&SceneQuery::all(EntityPath::parse("/nope").unwrap())).is_err());
}

#[test]
fn an_apps_own_source_is_used_and_a_bad_scene_refused() {
    let (dir, mut scene, _) = session("own_source");
    let store = Store::new(&dir, scene.clone()).unwrap();
    let id = scene.entity(&EntityPath::parse("/ephys/ap").unwrap()).unwrap().id;
    let mine: Arc<dyn DenseSource> = Arc::new(MemorySignal::new(vec![7.0; 4 * 20_000], 4, 1000.0).unwrap());
    store.give_source(id, mine);
    let mut q = SceneQuery::all(EntityPath::parse("/ephys/ap").unwrap());
    q.time = TimeQuery::LatestAt { t: 1.0 };
    let Answer::Samples(s) = store.answer(&q).unwrap() else { panic!("samples") };
    assert!(s.values.iter().all(|v| *v == 7.0));
    scene.entities[0].kind = kitchen_contract::Type::new("video");
    assert!(Store::new(&dir, scene).is_err());
}
