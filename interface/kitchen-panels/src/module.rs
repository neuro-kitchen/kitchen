//! The module `kitchen`, the one thing a script imports of the app: [`DECLARATIONS`] says what is
//! in it, and [`module`] is it. The engine refuses the two when they name different functions.

use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::{App, ClipboardItem, Hsla};
use gpui_shell::{HostArguments, HostError, HostModule, HostResult, HostValue, with_current_app};
use kitchen_ui::theme::{self, color};
use serde_json::{Value, json};

use crate::convert::{from_json, to_json};
use crate::session::Session;

/// The module's name.
pub(crate) const MODULE: &str = "kitchen";
/// What the module `kitchen` has, in TypeScript.
pub const DECLARATIONS: &str = include_str!("kitchen.d.ts");

/// Tells the user something a panel says.
pub(crate) type Notify = Rc<dyn Fn(String, &mut App)>;

fn given(args: &HostArguments, at: usize) -> Value {
    args.get(at).map_or(Value::Null, to_json)
}

/// The number of a watch or a revision.
fn number(args: &HostArguments, at: usize) -> Result<u64, HostError> {
    u64::try_from(args.integer(at)?).map_err(|_| HostError::new(format!("argument {} is below zero", at + 1)))
}

/// The answer of one of the session's futures, as the engine takes it.
async fn answered(answer: impl Future<Output = Result<Value, String>> + Send) -> HostResult {
    answer.await.map(from_json).map_err(HostError::new)
}

/// The module `kitchen` for one loaded panel.
pub(crate) fn module(session: &Arc<Session>, notify: Notify) -> HostModule {
    // A document's call: its name, and what it takes besides the document
    let of_doc = |module: HostModule, function: &'static str, call: &'static str, more: Value| {
        let session = session.clone();
        module.async_function(function, move |args| {
            let mut body = more.clone();
            body["doc"] = json!(args.string(0)?);
            Ok(answered(session.ask(call, body)?))
        })
    };
    let (s1, s2, s3) = (session.clone(), session.clone(), session.clone());
    let (s4, s5, s6) = (session.clone(), session.clone(), session.clone());
    let (s7, s8, s9) = (session.clone(), session.clone(), session.clone());
    let module = HostModule::new(MODULE)
        .async_function("ask", move |args| Ok(answered(s1.ask(args.string(0)?, given(args, 1))?)))
        .async_function("open_document", move |args| {
            let body = json!({ "kind": args.string(0)?, "path": args.string(1)? });
            Ok(answered(s2.ask("doc.open", body)?))
        })
        .async_function("edit_document", move |args| {
            let mut body = json!({ "doc": args.string(0)?, "edits": given(args, 1) });
            if !body["edits"].is_array() {
                return Err(HostError::new("the edits are a list, also for one"));
            }
            if args.get(2).is_some_and(|v| !v.is_null()) {
                body["if_revision"] = json!(number(args, 2)?);
            }
            Ok(answered(s3.ask("doc.apply", body)?))
        })
        .async_function("watch", move |args| Ok(answered(s4.watch(given(args, 0))?)))
        .async_function("next", move |args| Ok(answered(s5.next(number(args, 0)?)?)))
        .function("unwatch", move |args| {
            s6.unwatch(number(args, 0)?);
            Ok(HostValue::Null)
        })
        .function("values", move |_| {
            let names: Vec<String> = s7.values().names().into_iter().map(|(name, _)| name).collect();
            Ok(from_json(json!(names)))
        })
        .function("value", move |args| {
            let name = args.string(0)?;
            // Asked again for its sentence, which names those there are
            match s8.values().get(name) {
                Some(value) => Ok(from_json(value)),
                None => Err(HostError::new(s8.values().watch(&[name]).err().unwrap_or_default())),
            }
        })
        .function("set_value", move |args| {
            s9.values().set(args.string(0)?, given(args, 1), s9.via())?;
            Ok(HostValue::Null)
        })
        .function("notify", move |args| {
            let (message, notify) = (args.string(0)?.to_string(), notify.clone());
            // After this call: the frame may be drawing
            with_current_app(|cx| cx.defer(move |cx| notify(message, cx)));
            Ok(HostValue::Null)
        })
        .function("colors", |_| Ok(from_json(colors())))
        .function("copy", |args| {
            let text = args.string(0)?.to_string();
            with_current_app(|cx| cx.write_to_clipboard(ClipboardItem::new_string(text)));
            Ok(HostValue::Null)
        });
    let module = of_doc(module, "read_document", "doc.get", json!({}));
    let module = of_doc(module, "undo", "doc.undo", json!({ "redo": false }));
    let module = of_doc(module, "redo", "doc.undo", json!({ "redo": true }));
    let module = of_doc(module, "save", "doc.save", json!({}));
    let module = of_doc(module, "discard", "doc.discard", json!({}));
    let module = of_doc(module, "close_document", "doc.close", json!({}));
    module.declarations(DECLARATIONS)
}

fn colors() -> Value {
    let hex = |c: Hsla| format!("#{:06x}", theme::palette::hsla_rgb(c));
    json!({
        "dark": theme::is_dark(),
        "panel": hex(color::panel()),
        "raised": hex(color::raised()),
        "control": hex(color::control()),
        "border": hex(color::border()),
        "text": hex(color::text()),
        "text_muted": hex(color::text_muted()),
        "accent": hex(color::accent()),
        "on_accent": hex(color::on_accent()),
        "success": hex(color::success()),
        "warning": hex(color::warning()),
        "danger": hex(color::danger()),
        "info": hex(color::info()),
        "data": (0..color::DATA.len()).map(|i| hex(color::data(i))).collect::<Vec<_>>(),
    })
}

/// The functions the module has, by [`DECLARATIONS`].
pub(crate) fn declared() -> Vec<&'static str> {
    let name = |line: &'static str| line.strip_prefix("export function ")?.split('(').next();
    DECLARATIONS.lines().filter_map(name).collect()
}

/// The call a document function makes, which the panel lists.
pub(crate) fn call_of(function: &str) -> Option<&'static str> {
    Some(match function {
        "open_document" => "doc.open",
        "read_document" => "doc.get",
        "edit_document" => "doc.apply",
        "undo" | "redo" => "doc.undo",
        "save" => "doc.save",
        "discard" => "doc.discard",
        "close_document" => "doc.close",
        _ => return None,
    })
}
