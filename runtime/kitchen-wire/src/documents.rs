//! The messages of documents, events and views (`doc.*`, `methods`, `subscribe`, `source.view`),
//! to and from the client's types.

use kitchen_client::{Caller, Change, DocInfo, DocKind, Event, Method, Processing, SourceView};
use serde_json::Value;

use crate::{WireError, decode_state, encode_state, err, from_json, json, pb};

/// JSON in a field that may be left out.
fn json_or_null(bytes: &[u8]) -> Result<Value, WireError> {
    if bytes.is_empty() { Ok(Value::Null) } else { from_json(bytes) }
}

pub(crate) fn encode_view(view: &SourceView) -> pb::SourceView {
    pb::SourceView {
        path: view.path.clone(),
        source: view.source.clone(),
        rows: view.rows.clone(),
        start: view.start,
        end: view.end,
        width: view.width,
        processing: view
            .processing
            .as_ref()
            .map(|p| pb::Processing { rows: p.rows.clone(), nodes: p.nodes.iter().map(json).collect() }),
        compression: view.compression.clone(),
    }
}

pub(crate) fn decode_view(view: pb::SourceView) -> Result<SourceView, WireError> {
    let processing = match view.processing {
        Some(p) => {
            let nodes = p.nodes.iter().map(|n| from_json(n)).collect::<Result<_, _>>()?;
            Some(Processing { rows: p.rows, nodes })
        }
        None => None,
    };
    Ok(SourceView {
        path: view.path,
        source: view.source,
        rows: view.rows,
        start: view.start,
        end: view.end,
        width: view.width,
        processing,
        compression: view.compression,
    })
}

pub(crate) fn encode_methods(methods: &[Method], kinds: &[DocKind]) -> pb::MethodList {
    let method = |m: &Method| pb::Method {
        name: m.name.clone(),
        summary: m.summary.clone(),
        changes: m.changes,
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
        methods.push(Method { name: m.name, summary: m.summary, changes: m.changes, takes, gives });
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
        E::Missed(m) => Change::Missed { events: m.events },
    };
    Ok(Event { sequence: event.sequence, change })
}
