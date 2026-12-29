//! Every call and answer survives the wire unchanged; frames refuse what is too large; chunks
//! come back as they went.

use std::collections::BTreeMap;

use kitchen_client::{
    Answer, Caller, Change, DocInfo, DocKind, DocState, Event, Method, OpsFilter, Overview, OverviewState, Processing,
    Request, ResultsFilter, RunState, RuntimeError, Source, SourceView, Target, ViewBlock, ViewedBlock, Watched,
};
use kitchen_contract::{
    CONTRACT_VERSION, ContentId, Format, Margin, OpRef, OpSpec, ParamValue, Pipeline, PortSpec, ResultRecord, RunKey,
    RunRecord, RunStatus, Type, types,
};
use kitchen_wire::chunk::{self, Compression};
use kitchen_wire::{
    MAX_FRAME, decode_answer, decode_request, encode_answer, encode_request, parse_answer, parse_request, pb,
    read_frame, write_frame,
};
use prost::Message;

fn id(c: char) -> ContentId {
    ContentId::parse(&format!("sha256:{}", c.to_string().repeat(64))).unwrap()
}

fn record() -> RunRecord {
    let params: BTreeMap<String, ParamValue> = [("bin_ms".to_string(), ParamValue::Integer(250))].into();
    let inputs: BTreeMap<String, ContentId> = [("unit".to_string(), id('a'))].into();
    RunRecord {
        contract: CONTRACT_VERSION.into(),
        run: "run-1".into(),
        op: OpRef { id: "script:plot".into(), version: "sha256:ab".into() },
        run_key: RunKey::of("script:plot", "sha256:ab", &params, &inputs),
        params,
        inputs,
        outputs: [("figure".to_string(), id('b'))].into(),
        by: "ana".into(),
        via: "page".into(),
        started: "2026-11-27T10:00:00Z".into(),
        ended: Some("2026-11-27T10:00:01Z".into()),
        status: RunStatus::Failed { why: "out of memory".into() },
        environment: [("device".to_string(), serde_json::json!("cuda:0"))].into(),
        metrics: BTreeMap::new(),
    }
}

#[test]
fn every_call_round_trips() {
    let caller = Caller::new("ana", "dsp-kitchen");
    let pipeline = Pipeline::from_json(r#"{"sources":{"a":"image"},"nodes":{"b":{"op":"blur","params":{"sigma":2.0}}},"edges":[["a","b.image"]],"outputs":{"o":"b.image"}}"#).unwrap();
    let filling: BTreeMap<String, Source> = [
        ("unit".to_string(), Source::Result { id: id('c') }),
        (
            "trials".to_string(),
            Source::Path {
                path: "/data/trials.parquet".into(),
                ty: Type::new("events"),
                format: Format::parse("parquet").unwrap(),
            },
        ),
    ]
    .into();
    let (pipeline2, filling2) = (pipeline.clone(), filling.clone());
    let calls = vec![
        Request::Hello { contract: "0.1".into(), capabilities: vec!["recipes".into()] },
        Request::Types,
        Request::Ops { filter: OpsFilter::default() },
        Request::Ops {
            filter: OpsFilter {
                input: Some(Type::new("signal")),
                fillable_by: Some(vec![]),
                family: Some("Plots".into()),
                search: Some("rate".into()),
            },
        },
        Request::Ops {
            filter: OpsFilter {
                fillable_by: Some(vec![Type::new("dspk:unit"), Type::new("events")]),
                ..Default::default()
            },
        },
        Request::PipelineCheck { pipeline: pipeline.clone() },
        Request::Run {
            target: Target::Op {
                op: "script:plot".into(),
                params: [("bin_ms".to_string(), ParamValue::Integer(250))].into(),
            },
            fillings: vec![filling.clone(), BTreeMap::new()],
            options: [("device".to_string(), serde_json::json!("cpu"))].into(),
        },
        Request::Run { target: Target::Pipeline { pipeline }, fillings: vec![filling], options: BTreeMap::new() },
        Request::RunWatch { run: "run-1".into() },
        Request::RunCancel { run: "run-1".into() },
        Request::Results { filter: ResultsFilter::default() },
        Request::Results {
            filter: ResultsFilter {
                ty: Some(Type::new("figure")),
                op: Some("x".into()),
                run: Some("run-1".into()),
                from: Some(id('d')),
            },
        },
        Request::ResultRead { id: id('e') },
        Request::ResultExport { id: id('e'), path: "/out/figure3.svg".into() },
        Request::Lineage { id: id('e') },
        Request::ResultArray { id: id('f'), array: "0".into() },
        Request::ResultRange {
            id: id('f'),
            array: "0".into(),
            start: vec![0, 512, 1024],
            size: vec![1, 256, 256],
            compression: "lz4".into(),
        },
        Request::Sources,
        Request::SourceDescribe { path: "slides/a.ome.zarr".into() },
        Request::SourceRange {
            path: "slides/a.ome.zarr".into(),
            array: "2/0".into(),
            start: vec![0, 512, 1024],
            size: vec![1, 256, 256],
            compression: "".into(),
        },
        Request::Preview {
            target: Target::Pipeline { pipeline: pipeline2 },
            filling: filling2,
            start: vec![0, 10, 20],
            size: vec![1, 64, 64],
            options: [("level".to_string(), serde_json::json!(2))].into(),
        },
        Request::AppCall {
            method: "hist.apply".into(),
            body: serde_json::json!({ "path": "a", "action": { "action": "export" } }),
        },
        Request::AppCall { method: "hist.summary".into(), body: serde_json::Value::Null },
        Request::TableOpen { path: "rates.parquet".into(), steps: serde_json::Value::Null },
        Request::TableOpen { path: "rates.csv".into(), steps: serde_json::json!([{ "drop_nulls": {} }]) },
        Request::TableRange {
            table: "t1".into(),
            columns: vec!["rate".into(), "group".into()],
            start: 1000,
            len: 64,
            view: serde_json::json!({ "sort": "rate" }),
            compression: "lz4".into(),
        },
        Request::TableRange {
            table: "t1".into(),
            columns: vec![],
            start: 0,
            len: 10,
            view: serde_json::Value::Null,
            compression: String::new(),
        },
        Request::TableClose { table: "t1".into() },
        Request::Methods,
        Request::DocOpen { kind: "curation".into(), path: "sorting/curation.json".into() },
        Request::Docs,
        Request::DocGet { doc: "doc-1".into() },
        Request::DocApply {
            doc: "doc-1".into(),
            edits: vec![serde_json::json!({ "merge": [3, 4] }), serde_json::Value::Null],
            if_revision: Some(0),
        },
        Request::DocApply { doc: "doc-1".into(), edits: vec![], if_revision: None },
        Request::DocUndo { doc: "doc-1".into(), redo: false },
        Request::DocUndo { doc: "doc-1".into(), redo: true },
        Request::DocSave { doc: "doc-1".into() },
        Request::DocClose { doc: "doc-1".into() },
        Request::DocDiscard { doc: "doc-1".into() },
        Request::Subscribe {
            watch: Watched { docs: vec!["doc-1".into()], runs: vec!["run-1".into()], ..Default::default() },
        },
        Request::Subscribe {
            watch: Watched {
                overviews: vec![
                    Overview { path: "rec.zarr".into(), ..Default::default() },
                    Overview {
                        path: "rec.zarr".into(),
                        source: "lfp".into(),
                        processing: Some(Processing {
                            rows: vec![0, 1],
                            nodes: vec![serde_json::json!({ "op": "highpass" })],
                        }),
                    },
                ],
                ..Default::default()
            },
        },
        Request::Subscribe { watch: Watched { all_docs: true, ..Default::default() } },
        Request::SourceView {
            view: SourceView {
                path: "rec.zarr".into(),
                source: "lfp".into(),
                rows: vec![3, 0, 7],
                start: 30_000,
                end: 60_000,
                width: 1920,
                processing: Some(Processing {
                    rows: vec![0, 1, 2],
                    nodes: vec![serde_json::json!({ "op": "highpass" })],
                }),
                compression: "lz4".into(),
                blocks: vec![
                    ViewBlock { rows: vec![9, 1], start: 0, end: 100, width: 50 },
                    ViewBlock { rows: vec![3], start: 7, end: 8, width: 1 },
                ],
                focus: Some(0),
                speed: -2.5,
                order: 12,
            },
        },
        Request::SourceView { view: SourceView { path: "rec.bin".into(), ..Default::default() } },
    ];
    for call in calls {
        let bytes = encode_request(&caller, &call).encode_to_vec();
        let (c, back) = parse_request(&bytes).unwrap();
        assert_eq!((c, back), (caller.clone(), call.clone()), "{call:?}");
        assert_eq!(decode_request(pb::Request::decode(bytes.as_slice()).unwrap()).unwrap().1, call);
    }
    // A call without a caller is refused
    let types = Some(pb::request::Call::Types(pb::Types {}));
    assert!(decode_request(pb::Request { caller: None, call: types, session: String::new() }).is_err());
}

#[test]
fn every_answer_round_trips() {
    let op = OpSpec::new("blur", "Blur")
        .input(PortSpec::new("image", "image"))
        .output(PortSpec::new("image", "image"))
        .margin(Margin::around(6, 2));
    let result = ResultRecord {
        id: id('a'),
        ty: Type::new("table"),
        format: Format::parse("parquet").unwrap(),
        size: 42,
        run: Some("run-1".into()),
        incomplete: true,
    };
    let answers: Vec<Result<Answer, RuntimeError>> = vec![
        Ok(Answer::Welcome { contract: "0.1".into(), capabilities: vec!["batches".into()], apps: vec!["dspk".into()] }),
        Ok(Answer::Types { types: types::shared() }),
        Ok(Answer::Ops { ops: vec![op] }),
        Ok(Answer::Checked { order: vec!["b".into()], margin: Margin::time(3, 4), problems: vec![] }),
        Ok(Answer::Checked { order: vec![], margin: Margin::NONE, problems: vec!["b: no operation".into()] }),
        Ok(Answer::Started { batch: "batch-run-1".into(), runs: vec!["run-1".into(), "run-2".into()] }),
        Ok(Answer::Run { state: RunState::Queued }),
        Ok(Answer::Run { state: RunState::Running { done: 3, pieces: 10 } }),
        Ok(Answer::Run { state: RunState::Ended { record: Box::new(record()) } }),
        Ok(Answer::Results { results: vec![result] }),
        Ok(Answer::Bytes { bytes: vec![0, 1, 2, 255] }),
        Ok(Answer::Lineage { runs: vec![record()] }),
        Ok(Answer::Done),
        Ok(Answer::Array { dtype: "u16".into(), shape: vec![3, 4096, 4096], chunks: vec![1, 256, 256] }),
        Ok(Answer::Region {
            dtype: "u16".into(),
            start: vec![0, 2],
            size: vec![2, 3],
            data: (0..12).collect(),
            compression: "none".into(),
        }),
        Ok(Answer::Region {
            dtype: "u16".into(),
            start: vec![0, 2],
            size: vec![2, 3],
            data: (0..12).collect(),
            compression: "zstd".into(),
        }),
        Ok(Answer::Sources {
            sources: vec![kitchen_client::SourceEntry {
                path: "slides/a.ome.zarr".into(),
                ty: Type::new("image"),
                format: Format::parse("ome-zarr").unwrap(),
            }],
        }),
        Ok(Answer::Described { description: serde_json::json!({ "levels": [{ "width": 4096 }] }) }),
        Ok(Answer::AppAnswer { body: serde_json::json!({ "cells": 12 }) }),
        Ok(Answer::Table {
            info: kitchen_client::TableInfo {
                id: "t1".into(),
                name: "rates.parquet".into(),
                rows: 1_000_000,
                columns: vec![kitchen_client::TableColumn {
                    name: "rate".into(),
                    dtype: "Float64".into(),
                    numeric: true,
                    role: "value".into(),
                    unit: Some("Hz".into()),
                    label: None,
                }],
                extra: serde_json::Value::Null,
            },
        }),
        Ok(Answer::Rows {
            rows: kitchen_client::TableRows {
                start: 10,
                total: 500,
                ipc: (0..200).collect(),
                compression: "none".into(),
            },
        }),
        Ok(Answer::Rows {
            rows: kitchen_client::TableRows { start: 0, total: 5, ipc: vec![7; 300], compression: "lz4".into() },
        }),
        Ok(Answer::Previewed {
            outputs: vec![
                kitchen_client::PreviewOutput {
                    name: "cells".into(),
                    ty: Type::new("labels"),
                    dtype: "u32".into(),
                    shape: vec![2, 2],
                    data: (0..16).collect(),
                },
                kitchen_client::PreviewOutput {
                    name: "smooth".into(),
                    ty: Type::new("image"),
                    dtype: "f32".into(),
                    shape: vec![1, 1],
                    data: vec![0, 0, 128, 63],
                },
            ],
        }),
        Ok(Answer::Methods {
            methods: vec![Method {
                name: "hist.summary".into(),
                summary: "What was found".into(),
                changes: false,
                starts_run: true,
                takes: serde_json::json!({ "type": "object" }),
                gives: serde_json::Value::Null,
            }],
            kinds: vec![DocKind {
                kind: "curation".into(),
                summary: "A sorting's curation".into(),
                edit: serde_json::json!({ "oneOf": [] }),
                body: serde_json::json!({ "type": "object" }),
            }],
        }),
        Ok(Answer::Docs { docs: vec![] }),
        Ok(Answer::Docs { docs: vec![info(), DocInfo::default()] }),
        Ok(Answer::Doc { state: DocState { info: info(), body: serde_json::json!({ "units": [1, 2] }) } }),
        Ok(Answer::Applied { info: info(), made: vec![serde_json::json!(12), serde_json::Value::Null] }),
        event(Change::Doc {
            info: info(),
            by: Caller::new("ana", "agent"),
            edits: vec![serde_json::json!({ "merge": [3, 4] }), serde_json::json!({ "remove": 5 })],
            made: vec![serde_json::json!(12), serde_json::Value::Null],
            closed: false,
        }),
        event(Change::Doc { info: info(), by: Caller::new("ana", "app"), edits: vec![], made: vec![], closed: true }),
        event(Change::Run { run: "run-1".into(), state: RunState::Running { done: 1, pieces: 4 } }),
        event(Change::Run { run: "run-1".into(), state: RunState::Ended { record: Box::new(record()) } }),
        event(Change::Overview {
            of: 1,
            state: OverviewState { done: 50, total: 100, built: vec![true, false, true, false] },
        }),
        event(Change::Missed { events: 40 }),
        Ok(Answer::Viewed {
            reduced: false,
            complete: true,
            shape: vec![2, 3],
            values: vec![0.0, -1.5, 2.0, f32::MAX, f32::MIN_POSITIVE, 3.25],
            compression: "none".into(),
            blocks: vec![
                ViewedBlock { reduced: false, complete: true, shape: vec![1, 2], values: vec![4.0, 5.0] },
                ViewedBlock { reduced: true, complete: false, shape: vec![1, 1, 2], values: vec![-1.0, 1.0] },
            ],
        }),
        Ok(Answer::Viewed {
            reduced: true,
            complete: false,
            shape: vec![1, 64, 2],
            values: vec![7.0; 128],
            compression: "zstd".into(),
            blocks: vec![ViewedBlock { reduced: false, complete: true, shape: vec![64], values: vec![2.0; 64] }],
        }),
        Err(RuntimeError::Conflict("at revision 4, not 3".into())),
        Err(RuntimeError::NotFound("no run x".into())),
        Err(RuntimeError::Invalid("bin_ms is at least 10".into())),
        Err(RuntimeError::Unsupported("read by range".into())),
        Err(RuntimeError::Io("disk full".into())),
        Err(RuntimeError::Forbidden("read only".into())),
    ];
    for answer in answers {
        let bytes = encode_answer(&answer).encode_to_vec();
        assert_eq!(parse_answer(&bytes).unwrap(), answer);
        assert_eq!(decode_answer(pb::Answer::decode(bytes.as_slice()).unwrap()).unwrap(), answer);
    }
}

fn info() -> DocInfo {
    DocInfo {
        doc: "doc-1".into(),
        kind: "curation".into(),
        path: "sorting/curation.json".into(),
        revision: 4,
        unsaved: true,
        can_undo: true,
        can_redo: false,
    }
}

fn event(change: Change) -> Result<Answer, RuntimeError> {
    Ok(Answer::Event { event: Event { sequence: 9, change } })
}

#[test]
fn a_views_missing_parts_stay_missing() {
    let answer = Ok(Answer::Viewed {
        reduced: true,
        complete: false,
        shape: vec![1, 1, 2],
        values: vec![f32::NAN, 1.0],
        compression: String::new(),
        blocks: Vec::new(),
    });
    let bytes = encode_answer(&answer).encode_to_vec();
    let Ok(Answer::Viewed { values, .. }) = parse_answer(&bytes).unwrap() else { panic!("not a view") };
    assert!(values[0].is_nan() && values[1] == 1.0);
    // Values of another type are refused, not read as numbers they are not
    let values = chunk::array("view", 0, "i32", &[1], None, 0, &[0; 4], Compression::None, true);
    let viewed = pb::Viewed { reduced: false, complete: true, values: Some(values), blocks: vec![] };
    assert!(decode_answer(pb::Answer { answer: Some(pb::answer::Answer::Viewed(viewed)) }).is_err());
}

#[test]
fn frames_are_length_prefixed_and_bounded() {
    let mut stream = Vec::new();
    let a = encode_request(&Caller::new("a", "b"), &Request::Types);
    let b = encode_answer(&Ok(Answer::Done));
    write_frame(&mut stream, &a).unwrap();
    write_frame(&mut stream, &b).unwrap();
    let mut r = stream.as_slice();
    assert_eq!(read_frame(&mut r, MAX_FRAME).unwrap().unwrap(), a.encode_to_vec());
    assert_eq!(read_frame(&mut r, MAX_FRAME).unwrap().unwrap(), b.encode_to_vec());
    assert_eq!(read_frame(&mut r, MAX_FRAME).unwrap(), None, "a clean end");
    // A length above the limit is refused before anything is allocated
    let huge = [0xff, 0xff, 0xff, 0xff];
    let e = read_frame(&mut huge.as_slice(), 1024).unwrap_err();
    assert!(e.to_string().contains("above the limit"));
}

#[test]
fn chunks_come_back_as_they_went() {
    let samples: Vec<u8> = (0..4096u32).flat_map(|i| ((i % 64) as f32).to_le_bytes()).collect();
    for compression in [Compression::None, Compression::Lz4, Compression::Zstd] {
        let region = pb::Region { start: vec![0, 0, 1024], size: vec![1, 4, 1024] };
        let c = chunk::array("view-1", 7, "f32", &[4, 1024], Some(region.clone()), 2, &samples, compression, false);
        let back = pb::Chunk::decode(c.encode_to_vec().as_slice()).unwrap();
        assert_eq!(chunk::bytes(&back).unwrap(), samples, "{compression:?}");
        assert_eq!((back.region, back.level, back.dtype.as_str()), (Some(region), 2, "f32"));
        if compression != Compression::None {
            assert!(back.data.len() < samples.len() / 2, "{compression:?} shrinks repetitive samples");
        }
    }
    let t = chunk::table("results", 0, b"ARROW1 batch", Compression::Lz4, true);
    assert_eq!(chunk::bytes(&t).unwrap(), b"ARROW1 batch");
    assert!(t.last && t.encoding == "arrow-ipc");
    // A shape that does not match the bytes is refused
    let wrong = chunk::array("v", 0, "f32", &[3], None, 0, &[0u8; 8], Compression::None, true);
    assert!(chunk::bytes(&wrong).is_err());
}
