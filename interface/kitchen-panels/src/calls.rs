//! The calls a panel makes, by name: the runtime API's own ([`CORE`]: `doc.open`, `sources`) and
//! the app's (`curation.units`). They are the runtime's messages in JSON; nothing is defined again.

use kitchen_client::{Answer, Request};
use serde_json::{Map, Value, json};

/// The runtime's calls a panel may list, named as in the standard (§6).
pub(crate) const CORE: [&str; 23] = [
    "types",
    "ops",
    "pipeline.check",
    "run",
    "run.watch",
    "run.cancel",
    "results",
    "result.array",
    "lineage",
    "sources",
    "source.describe",
    "table.open",
    "table.close",
    "methods",
    "docs",
    "doc.open",
    "doc.get",
    "doc.apply",
    "doc.undo",
    "doc.save",
    "doc.discard",
    "doc.close",
    "subscribe",
];

/// The runtime's calls a panel may not make: their answers are bytes, or they write files.
const NOT_FOR_PANELS: [&str; 8] =
    ["hello", "result.read", "result.range", "result.export", "source.range", "source.view", "preview", "table.range"];

/// What a name in `calls` is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Named {
    /// The runtime's.
    Core,
    /// The runtime's, and not for panels.
    Refused,
    /// Else the app's, if anybody's.
    App,
}

pub(crate) fn named(name: &str) -> Named {
    if name == "app.call" || NOT_FOR_PANELS.contains(&name) {
        // The app's own calls are listed by their own names
        Named::Refused
    } else if CORE.contains(&name) {
        Named::Core
    } else {
        Named::App
    }
}

/// The request of the call `name` with `body`.
///
/// # Errors
///
/// It is not for panels, or the body is not what it takes.
pub(crate) fn request(name: &str, body: Value) -> Result<Request, String> {
    match named(name) {
        Named::App => Ok(Request::AppCall { method: name.into(), body }),
        Named::Refused => Err(why_not(name)),
        Named::Core => {
            let mut fields = match body {
                Value::Null => Map::new(),
                Value::Object(fields) => fields,
                _ => return Err(format!("{name} takes an object")),
            };
            fields.insert("call".into(), json!(name.replace('.', "_")));
            serde_json::from_value(Value::Object(fields)).map_err(|e| format!("{name}: {e}"))
        }
    }
}

pub(crate) fn why_not(name: &str) -> String {
    match name {
        "app.call" => "list the app's calls by their own names (`curation.units`), not `app.call`".into(),
        _ => format!("{name} is not for panels: its answer is bytes, or it writes a file"),
    }
}

/// An answer as a script reads it: what it says, without the name of the message.
pub(crate) fn told(answer: Answer) -> Result<Value, String> {
    Ok(match answer {
        Answer::AppAnswer { body } => body,
        Answer::Described { description } => description,
        Answer::Done => Value::Null,
        other => {
            let mut fields = serde_json::to_value(other).map_err(|e| format!("the answer as JSON: {e}"))?;
            if let Some(fields) = fields.as_object_mut() {
                fields.remove("answer");
            }
            // A document's `info` and `body`, a run's state: not one level down
            match fields.get_mut("state").map(Value::take) {
                Some(state) => state,
                None => fields,
            }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A name listed here that the runtime does not have would only fail when a panel calls it.
    #[test]
    fn every_core_call_is_one_of_the_runtimes() {
        for name in CORE.into_iter().chain(NOT_FOR_PANELS).chain(["app.call"]) {
            let tag = name.replace('.', "_");
            if let Err(e) = serde_json::from_value::<Request>(json!({ "call": tag })) {
                assert!(e.to_string().contains("missing field"), "{name}: {e}");
            }
        }
    }

    #[test]
    fn a_name_is_the_runtimes_or_the_apps() {
        let undo = request("doc.undo", json!({ "doc": "d", "redo": true })).unwrap();
        assert_eq!(undo, Request::DocUndo { doc: "d".into(), redo: true });
        assert_eq!(request("docs", Value::Null).unwrap(), Request::Docs);
        let own = request("list.count", json!({ "of": "x" })).unwrap();
        assert_eq!(own, Request::AppCall { method: "list.count".into(), body: json!({ "of": "x" }) });
        assert!(request("result.export", Value::Null).unwrap_err().contains("not for panels"));
        assert!(request("app.call", Value::Null).unwrap_err().contains("their own names"));
        assert!(request("doc.get", Value::Null).unwrap_err().contains("doc"));
    }

    #[test]
    fn the_guide_names_every_call() {
        let guide = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/src/content/docs/apps/panels.md");
        let guide = std::fs::read_to_string(guide).unwrap();
        for name in CORE {
            assert!(guide.contains(&format!("`{name}`")), "{name} is not in the guide");
        }
    }
}
