//! The messages of documents, events and views (`doc.*`, `methods`, `subscribe`, `source.view`),
//! to and from the client's types.

use kitchen_client::{
    Caller, Change, DocInfo, DocKind, Event, Method, Overview, OverviewState, Processing, SourceView, ViewBlock,
    ViewedBlock, Watched,
};
use serde_json::Value;

use crate::chunk::{self, Compression};
use crate::{WireError, decode_state, encode_state, err, from_json, json, pb};

/// JSON in a field that may be left out.
fn json_or_null(bytes: &[u8]) -> Result<Value, WireError> {
    if bytes.is_empty() { Ok(Value::Null) } else { from_json(bytes) }
}

fn encode_processing(processing: &Processing) -> pb::Processing {
    pb::Processing { rows: processing.rows.clone(), nodes: processing.nodes.iter().map(json).collect() }
}

fn decode_processing(processing: pb::Processing) -> Result<Processing, WireError> {
    let nodes = processing.nodes.iter().map(|n| from_json(n)).collect::<Result<_, _>>()?;
    Ok(Processing { rows: processing.rows, nodes })
}

pub(crate) fn encode_watch(watch: &Watched) -> pb::Subscribe {
    let overview = |o: &Overview| pb::Overview {
        path: o.path.clone(),
        source: o.source.clone(),
        processing: o.processing.as_ref().map(encode_processing),
    };
    pb::Subscribe {
        docs: watch.docs.clone(),
        all_docs: watch.all_docs,
        runs: watch.runs.clone(),
        overviews: watch.overviews.iter().map(overview).collect(),
    }
}

pub(crate) fn decode_watch(watch: pb::Subscribe) -> Result<Watched, WireError> {
    let overview = |o: pb::Overview| -> Result<Overview, WireError> {
        let processing = o.processing.map(decode_processing).transpose()?;
        Ok(Overview { path: o.path, source: o.source, processing })
    };
    Ok(Watched {
        docs: watch.docs,
        all_docs: watch.all_docs,
        runs: watch.runs,
        overviews: watch.overviews.into_iter().map(overview).collect::<Result<_, WireError>>()?,
    })
}

/// A block of a view: its values as one chunk.
pub(crate) fn encode_values(index: u64, shape: &[u64], values: &[f32], compression: Compression) -> pb::Chunk {
    let mut data = Vec::with_capacity(4 * values.len());
    for value in values {
        data.extend_from_slice(&value.to_le_bytes());
    }
    chunk::owned_array("view", index, "f32", shape, data, compression)
}

/// The shape, the values and the compression of a block of a view.
pub(crate) fn decode_values(chunk: Option<pb::Chunk>) -> Result<(Vec<u64>, Vec<f32>, String), WireError> {
    let mut chunk = chunk.ok_or_else(|| err("a view without values"))?;
    if chunk.dtype != "f32" {
        return Err(err(format!("a view's values are f32, not {}", chunk.dtype)));
    }
    let data = chunk::take_bytes(&mut chunk)?;
    let values = data.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes(*b)).collect();
    Ok((chunk.shape, values, chunk.compression))
}

pub(crate) fn encode_blocks(blocks: &[ViewedBlock], compression: Compression) -> Vec<pb::ViewedBlock> {
    let block = |(index, b): (u64, &ViewedBlock)| pb::ViewedBlock {
        reduced: b.reduced,
        complete: b.complete,
        values: Some(encode_values(index, &b.shape, &b.values, compression)),
    };
    (1..).zip(blocks).map(block).collect()
}

pub(crate) fn decode_blocks(blocks: Vec<pb::ViewedBlock>) -> Result<Vec<ViewedBlock>, WireError> {
    let block = |b: pb::ViewedBlock| -> Result<ViewedBlock, WireError> {
        let (shape, values, _) = decode_values(b.values)?;
        Ok(ViewedBlock { reduced: b.reduced, complete: b.complete, shape, values })
    };
    blocks.into_iter().map(block).collect()
}

pub(crate) fn encode_view(view: &SourceView) -> pb::SourceView {
    let block = |b: &ViewBlock| pb::ViewBlock { rows: b.rows.clone(), start: b.start, end: b.end, width: b.width };
    pb::SourceView {
        path: view.path.clone(),
        source: view.source.clone(),
        rows: view.rows.clone(),
        start: view.start,
        end: view.end,
        width: view.width,
        processing: view.processing.as_ref().map(encode_processing),
        compression: view.compression.clone(),
        blocks: view.blocks.iter().map(block).collect(),
        focus: view.focus,
        speed: view.speed,
        order: view.order,
    }
}

pub(crate) fn decode_view(view: pb::SourceView) -> Result<SourceView, WireError> {
    let processing = view.processing.map(decode_processing).transpose()?;
    let block = |b: pb::ViewBlock| ViewBlock { rows: b.rows, start: b.start, end: b.end, width: b.width };
    Ok(SourceView {
        path: view.path,
        source: view.source,
        rows: view.rows,
        start: view.start,
        end: view.end,
        width: view.width,
        processing,
        compression: view.compression,
        blocks: view.blocks.into_iter().map(block).collect(),
        focus: view.focus,
        speed: view.speed,
        order: view.order,
    })
}

pub(crate) fn encode_methods(methods: &[Method], kinds: &[DocKind]) -> pb::MethodList {
    let method = |m: &Method| pb::Method {
        name: m.name.clone(),
        summary: m.summary.clone(),
        changes: m.changes,
        starts_run: m.starts_run,
        takes: json(&m.takes),
        gives: json(&m.gives),
    };
    let kind = |k: &DocKind| pb::DocKind {
        kind: k.kind.clone(),
        summary: k.summary.clone(),
        edit: json(&k.edit),
        body: json(&k.body),
    };
    pb::MethodList { methods: methods.iter().map(method).collect(), kinds: kinds.iter().map(kind).collect() }
}

pub(crate) fn decode_methods(list: pb::MethodList) -> Result<(Vec<Method>, Vec<DocKind>), WireError> {
    let mut methods = Vec::new();
    for m in list.methods {
        let (takes, gives) = (json_or_null(&m.takes)?, json_or_null(&m.gives)?);
        let (changes, starts_run) = (m.changes, m.starts_run);
        methods.push(Method { name: m.name, summary: m.summary, changes, starts_run, takes, gives });
    }
    let mut kinds = Vec::new();
    for k in list.kinds {
        let (edit, body) = (json_or_null(&k.edit)?, json_or_null(&k.body)?);
        kinds.push(DocKind { kind: k.kind, summary: k.summary, edit, body });
    }
    Ok((methods, kinds))
}

pub(crate) fn encode_info(info: &DocInfo) -> pb::DocInfo {
    pb::DocInfo {
        doc: info.doc.clone(),
        kind: info.kind.clone(),
        path: info.path.clone(),
        revision: info.revision,
        unsaved: info.unsaved,
        can_undo: info.can_undo,
        can_redo: info.can_redo,
    }
}

pub(crate) fn decode_info(info: pb::DocInfo) -> DocInfo {
    DocInfo {
        doc: info.doc,
        kind: info.kind,
        path: info.path,
        revision: info.revision,
        unsaved: info.unsaved,
        can_undo: info.can_undo,
        can_redo: info.can_redo,
    }
}

pub(crate) fn required_info(info: Option<pb::DocInfo>) -> Result<DocInfo, WireError> {
    info.map(decode_info).ok_or_else(|| err("a document without its place"))
}

pub(crate) fn encode_event(event: &Event) -> pb::Event {
    use pb::event::Event as E;
    pb::Event {
        sequence: event.sequence,
        event: Some(match &event.change {
            Change::Doc { info, by, edits, made, closed } => E::Doc(pb::DocChanged {
                info: Some(encode_info(info)),
                by: Some(pb::Caller { by: by.by.clone(), via: by.via.clone() }),
                edits: edits.iter().map(json).collect(),
                closed: *closed,
                made: made.iter().map(json).collect(),
            }),
            Change::Run { run, state } => E::Run(pb::RunChanged { run: run.clone(), state: Some(encode_state(state)) }),
            Change::Overview { of, state } => E::Overview(pb::OverviewChanged {
                of: *of,
                done: state.done,
                total: state.total,
                built: state.built.clone(),
            }),
            Change::Missed { events } => E::Missed(pb::Missed { events: *events }),
        }),
    }
}

pub(crate) fn decode_event(event: pb::Event) -> Result<Event, WireError> {
    use pb::event::Event as E;
    let change = match event.event.ok_or_else(|| err("an empty event"))? {
        E::Doc(d) => Change::Doc {
            info: required_info(d.info)?,
            by: d.by.map(|c| Caller { by: c.by, via: c.via }).ok_or_else(|| err("a change names who made it"))?,
            edits: d.edits.iter().map(|e| from_json(e)).collect::<Result<_, _>>()?,
            made: d.made.iter().map(|m| from_json(m)).collect::<Result<_, _>>()?,
            closed: d.closed,
        },
        E::Run(r) => {
            Change::Run { run: r.run, state: decode_state(r.state.ok_or_else(|| err("an empty run state"))?)? }
        }
        E::Overview(o) => {
            Change::Overview { of: o.of, state: OverviewState { done: o.done, total: o.total, built: o.built } }
        }
        E::Missed(m) => Change::Missed { events: m.events },
    };
    Ok(Event { sequence: event.sequence, change })
}
