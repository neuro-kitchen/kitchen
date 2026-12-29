//! When a pipeline's earlier results stand in for a new run: the same pipeline, moved or renamed on
//! the canvas; not once an op's version, a parameter or the wiring changed.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use kitchen_client::{Caller, Job, Local, Produced, Runner, Runtime, Source, Target};
use kitchen_contract::{
    Catalog, Endpoint, Format, Language, Node, OpSource, OpSpec, ParamSpec, ParamValue, Pipeline, PortSpec, RunStatus,
    Type,
};

/// A stand-in for an app's engine: writes the pipeline it was given as its one output.
struct Fake;

impl Runner for Fake {
    fn run(
        &self,
        job: &Job,
        _: &kitchen_client::Cancel,
        _: &mut dyn FnMut(usize, usize),
    ) -> Result<Vec<Produced>, String> {
        let Target::Pipeline { pipeline } = &job.target else { return Err("pipelines only".into()) };
        let path = job.out_dir.join("out.json");
        std::fs::write(&path, pipeline.to_json()).map_err(|e| e.to_string())?;
        Ok(vec![Produced {
            name: "filtered".into(),
            path,
            ty: Type::new("signal"),
            format: Format::parse("json").unwrap(),
        }])
    }
}

fn op(id: &str) -> OpSpec {
    OpSpec::new(id, id).input(PortSpec::new("signal", "signal")).output(PortSpec::new("signal", "signal"))
}

fn highpass() -> OpSpec {
    op("highpass").param(ParamSpec::number("cutoff_hz", 300.0))
}

fn script(hash: &str) -> OpSpec {
    let mut s = op("script:clip");
    s.source = OpSource::Script { path: "clip.py".into(), language: Language::Python, hash: hash.into() };
    s
}

fn runtime(name: &str) -> (Local, PathBuf) {
    let dir = std::env::temp_dir().join(format!("kitchen-client-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let mut catalog = Catalog::new([Type::new("signal")]);
    catalog.add(highpass()).unwrap();
    catalog.add(script("sha256:aa")).unwrap();
    let local = Local::new("dspk", catalog, &dir, Arc::new(Fake), 1).unwrap();
    (local, dir)
}

/// recording → hp (highpass) → clip (a script) → filtered.
fn pipeline() -> Pipeline {
    let e = |s: &str| s.parse::<Endpoint>().unwrap();
    let mut p = Pipeline::new("dspk");
    p.sources.insert("recording".into(), Type::new("signal"));
    p.nodes.insert("hp".into(), Node::new("highpass"));
    p.nodes.insert("clip".into(), Node::new("script:clip"));
    p.connect(e("recording"), e("hp.signal"));
    p.connect(e("hp.signal"), e("clip.signal"));
    p.outputs.insert("filtered".into(), e("clip.signal"));
    p
}

/// Runs `pipeline` on the recording in `dir`; whether an earlier run's outputs stood in.
fn reused(rt: &Local, dir: &Path, pipeline: Pipeline) -> bool {
    let me = Caller::new("ana", "test");
    let path = dir.join("recording.bin");
    std::fs::write(&path, "samples").unwrap();
    let recording = Source::Path { path, ty: Type::new("signal"), format: Format::parse("raw").unwrap() };
    let filling: BTreeMap<String, Source> = [("recording".to_string(), recording)].into();
    let run = rt.run(&me, Target::Pipeline { pipeline }, filling).unwrap();
    let record = rt.wait(&me, &run).unwrap();
    assert_eq!(record.status, RunStatus::Succeeded);
    record.metrics.contains_key("reused")
}

#[test]
fn a_pipeline_is_reused_until_what_changes_its_numbers_changes() {
    let (rt, dir) = runtime("pipeline-reuse");
    assert!(!reused(&rt, &dir, pipeline()), "the first run");
    assert!(reused(&rt, &dir, pipeline()), "the same again");

    // Moved, renamed, a default written out: the same numbers
    let mut drawn = pipeline();
    let hp = drawn.nodes.get_mut("hp").unwrap();
    hp.at = Some([120.0, 40.0]);
    hp.label = Some("Remove drift".into());
    hp.params.insert("cutoff_hz".into(), ParamValue::Number(300.0));
    drawn.layout.sources.insert("recording".into(), [0.0, 40.0]);
    assert!(reused(&rt, &dir, drawn));

    // Another parameter, a node turned off, another wiring
    let mut param = pipeline();
    param.nodes.get_mut("hp").unwrap().params.insert("cutoff_hz".into(), ParamValue::Number(500.0));
    assert!(!reused(&rt, &dir, param));
    let mut off = pipeline();
    off.nodes.get_mut("hp").unwrap().enabled = false;
    assert!(!reused(&rt, &dir, off));
    let mut wiring = pipeline();
    wiring.connect(Endpoint::source("recording"), Endpoint::port("clip", "signal"));
    assert!(!reused(&rt, &dir, wiring));

    // The built-in op gives other numbers now
    rt.add_op(highpass().version(2)).unwrap();
    assert!(!reused(&rt, &dir, pipeline()), "a bumped op runs again");
    assert!(reused(&rt, &dir, pipeline()), "then its new result stands in");

    // The script was edited
    rt.add_op(script("sha256:bb")).unwrap();
    assert!(!reused(&rt, &dir, pipeline()), "an edited script runs again");
    let _ = std::fs::remove_dir_all(&dir);
}
