//! The rules of the runtime API ([standard §6.1, §6.5 to §6.7](../../../../standard/spec/06-runtime-api.md))
//! as functions, one per rule, for whoever carries the API to run: the same rules hold in process
//! and across a network. A rule makes a [`Local`] with a small app and one kind of document (a list
//! of texts), asks the given [`Way`] how to reach it, and panics when the rule does not hold.
//!
//! ```ignore
//! fn over_my_transport(local: Arc<Local>) -> Reached { /* serve it, connect ana, ben and cyd */ }
//! kitchen_client::conformance_tests!(over_my_transport);
//! ```

mod stage;

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::Instant;

use kitchen_contract::{CONTRACT_VERSION, Format, ParamValue, Pipeline, RunStatus, Type};
use serde_json::{Value, json};

use crate::{
    Answer, Cancel, Change, EVENTS_WAITING, Local, OpsFilter, Overview, Request, RunState, Runtime, RuntimeError,
    Source, SourceView, Target, ViewBlock, Watched,
};
use stage::{Desk, PATIENCE, add, ana, ben, cyd, next, overview_after, remove, texts, until, watch_docs};

/// The ways into one runtime.
pub struct Reached {
    /// As `ana`, who may control.
    pub ana: Arc<dyn Runtime>,
    /// As `ben`, who may control: a connection of his own.
    pub ben: Arc<dyn Runtime>,
    /// As `cyd`, a paired client who may only read; `None` in process, where nobody is a client.
    pub cyd: Option<Arc<dyn Runtime>>,
}

/// Reaches a runtime: serves it and connects, or gives it as it is ([`in_process`]).
pub type Way = dyn Fn(Arc<Local>) -> Reached;

/// The runtime called directly.
pub fn in_process(local: Arc<Local>) -> Reached {
    Reached { ana: local.clone(), ben: local, cyd: None }
}

/// A test per rule, reaching the runtime with the function named (a [`Way`]).
#[macro_export]
macro_rules! conformance_tests {
    (@rules $way:path => $($rule:ident)*) => {
        $(
            #[test]
            fn $rule() {
                $crate::conformance::$rule(&$way);
            }
        )*
    };
    ($way:path) => {
        $crate::conformance_tests!(@rules $way =>
            hello_says_what_the_runtime_can_do
            methods_and_kinds_describe_themselves
            types_ops_and_pipelines_are_told
            a_run_goes_from_start_to_result
            a_run_is_cancelled
            a_method_that_starts_a_run_is_watched_and_cancelled
            sources_are_read_inside_the_folder
            tables_app_calls_and_previews_are_the_apps
            everyone_opens_the_same_document
            edits_are_applied_together_or_not_at_all
            an_edit_for_an_older_revision_conflicts_when_asked
            the_document_numbers_what_an_edit_makes
            undo_takes_back_the_last_apply_whoever_made_it
            a_closed_document_is_kept_while_unsaved
            nobody_closes_a_document_for_somebody_else
            a_save_over_somebody_elses_file_conflicts
            a_discard_goes_back_to_what_is_saved
            a_discard_lets_a_closed_document_go
            a_subscription_starts_with_where_things_are
            callers_hear_of_each_others_edits_in_order
            an_event_says_what_the_edits_made
            watching_every_document_includes_later_ones
            a_run_is_followed_to_its_end
            a_slow_subscriber_is_told_what_it_missed
            a_view_is_what_a_screen_shows
            a_view_has_several_blocks
            an_overview_is_told_of_until_it_is_whole
            a_view_nobody_wants_any_more_is_stopped
            the_apps_calls_find_an_open_document
            a_reader_changes_nothing
            a_client_names_only_what_is_served
        );
    };
}

// ---- §6.1 Calls ----

/// `hello` gives the contract, the app and what this runtime can do; another contract is refused.
pub fn hello_says_what_the_runtime_can_do(way: &Way) {
    let desk = Desk::new(way);
    let hello = |contract: &str| {
        desk.reached.ana.call(&ana(), Request::Hello { contract: contract.into(), capabilities: vec![] })
    };
    let Answer::Welcome { contract, capabilities, apps } = hello(CONTRACT_VERSION).unwrap() else {
        panic!("not a welcome")
    };
    assert_eq!((contract.as_str(), apps), (CONTRACT_VERSION, vec!["conform".to_string()]));
    for capability in ["documents", "events", "methods", "views"] {
        assert!(capabilities.iter().any(|c| c == capability), "{capability} of {capabilities:?}");
    }
    assert!(matches!(hello("99.0"), Err(RuntimeError::Unsupported(_))));
}

/// `methods` lists the app's calls and its kinds of document, with their schemas.
pub fn methods_and_kinds_describe_themselves(way: &Way) {
    let desk = Desk::new(way);
    let (methods, kinds) = desk.reached.ana.methods(&ana()).unwrap();
    let changes: Vec<(&str, bool)> = methods.iter().map(|m| (m.name.as_str(), m.changes)).collect();
    assert_eq!(changes, [("echo", false), ("poke", true), ("linger", true)]);
    let start: Vec<&str> = methods.iter().filter(|m| m.starts_run).map(|m| m.name.as_str()).collect();
    assert_eq!(start, ["linger"]);
    assert_eq!(kinds.len(), 1);
    assert_eq!(kinds[0].kind, "list");
    assert!(kinds[0].edit["properties"]["add"].is_object() && kinds[0].body.is_object());
}

/// `types`, `ops` and `pipeline.check` answer for this app.
pub fn types_ops_and_pipelines_are_told(way: &Way) {
    let desk = Desk::new(way);
    let ana_at = &desk.reached.ana;
    assert!(ana_at.types(&ana()).unwrap().iter().any(|t| t.name == Type::new("note")));
    let filter = OpsFilter { input: Some(Type::new("note")), ..Default::default() };
    let ops: Vec<String> = ana_at.ops(&ana(), filter).unwrap().into_iter().map(|o| o.id).collect();
    assert_eq!(ops, ["conform:copy"]);
    let check = Request::PipelineCheck { pipeline: Pipeline::new("conform") };
    assert!(matches!(ana_at.call(&ana(), check), Ok(Answer::Checked { .. })));
}

fn copy(desk: &Desk) -> (Target, BTreeMap<String, Source>) {
    let format = Format::parse("raw").unwrap();
    let note = Source::Path { path: desk.folder.join("note.raw"), ty: Type::new("note"), format };
    let target = Target::Op { op: "conform:copy".into(), params: BTreeMap::new() };
    (target, BTreeMap::from([("note".to_string(), note)]))
}

fn wait() -> Target {
    Target::Op { op: "conform:wait".into(), params: BTreeMap::new() }
}

/// `run`, `run.watch`, `results`, `result.read`, `lineage` and `result.export`; the run records who
/// asked, through what.
pub fn a_run_goes_from_start_to_result(way: &Way) {
    let desk = Desk::new(way);
    let ana_at = &desk.reached.ana;
    let (target, filling) = copy(&desk);
    let run = ana_at.run(&ana(), target, filling).unwrap();
    let record = ana_at.wait(&ana(), &run).unwrap();
    assert_eq!(record.status, RunStatus::Succeeded);
    assert_eq!((record.by.as_str(), record.via.as_str()), ("ana", "app"));
    let copy = &record.outputs["copy"];
    assert_eq!(ana_at.read(&ana(), copy).unwrap(), b"a note");
    assert!(ana_at.results(&ana(), Default::default()).unwrap().iter().any(|r| &r.id == copy));
    assert_eq!(ana_at.lineage(&ana(), copy).unwrap()[0].run, run);
    ana_at.export(&ana(), copy, "copy-out.raw".as_ref()).unwrap();
    assert_eq!(std::fs::read(desk.folder.join("copy-out.raw")).unwrap(), b"a note");
    assert!(matches!(ana_at.watch(&ana(), "run-0"), Err(RuntimeError::NotFound(_))));
}

/// `run.cancel` stops a run, also somebody else's.
pub fn a_run_is_cancelled(way: &Way) {
    let desk = Desk::new(way);
    let run = desk.reached.ana.run(&ana(), wait(), BTreeMap::new()).unwrap();
    desk.reached.ben.cancel(&ben(), &run).unwrap();
    assert_eq!(desk.reached.ana.wait(&ana(), &run).unwrap().status, RunStatus::Cancelled);
}

/// `app.call` of a method that starts a run is refused at once, or answers the run's id; the run
/// is followed, cancelled and recorded like an op's. One that panics fails, and the next goes on.
pub fn a_method_that_starts_a_run_is_watched_and_cancelled(way: &Way) {
    let desk = Desk::new(way);
    let ana_at = &desk.reached.ana;
    let start = |body: Value| match ana_at.call(&ana(), Request::AppCall { method: "linger".into(), body })? {
        Answer::AppAnswer { body } => Ok(body["run"].as_str().expect("a run's id").to_string()),
        other => panic!("{other:?}"),
    };
    assert!(matches!(start(json!([1])), Err(RuntimeError::Invalid(_))));

    // As many failures as there are workers: none of them is lost to a panic
    for _ in 0..2 {
        let failed = ana_at.wait(&ana(), &start(json!("trip")).unwrap()).unwrap();
        assert!(matches!(&failed.status, RunStatus::Failed { why } if why.contains("tripped")), "{failed:?}");
    }

    let run = start(json!(3)).unwrap();
    let record = ana_at.wait(&ana(), &run).unwrap();
    assert_eq!((&record.status, record.op.id.as_str()), (&RunStatus::Succeeded, "linger"));
    assert_eq!((record.by.as_str(), &record.metrics["counted"]), ("ana", &json!(3)));
    assert_eq!(record.params["to"], ParamValue::Integer(3));

    let run = start(Value::Null).unwrap();
    let events = desk.reached.ben.subscribe(&ben(), Watched { runs: vec![run.clone()], ..Default::default() }).unwrap();
    desk.reached.ben.cancel(&ben(), &run).unwrap();
    let ended = loop {
        if let Change::Run { state: RunState::Ended { record }, .. } = next(&events).change {
            break record;
        }
    };
    assert_eq!((ended.run, ended.status), (run, RunStatus::Cancelled));
}

/// `sources`, `source.describe` and `source.range`; a path that leads out of the folder is refused.
pub fn sources_are_read_inside_the_folder(way: &Way) {
    let desk = Desk::new(way);
    let call = |request| desk.reached.ana.call(&ana(), request);
    assert!(matches!(call(Request::Sources), Ok(Answer::Sources { sources }) if sources[0].path == "note.raw"));
    let describe = |path: &str| call(Request::SourceDescribe { path: path.into() });
    assert_eq!(describe("note.raw").unwrap(), Answer::Described { description: json!({ "bytes": 6 }) });
    for outside in ["../note.raw", "/etc/hostname"] {
        assert!(matches!(describe(outside), Err(RuntimeError::Forbidden(_))), "{outside}");
    }
    let range = Request::SourceRange {
        path: "note.raw".into(),
        array: String::new(),
        start: vec![2],
        size: vec![4],
        compression: String::new(),
    };
    assert!(matches!(call(range), Ok(Answer::Region { data, .. }) if data == b"note"));
}

/// `table.open`, `table.range`, `table.close`, `app.call` and `preview` give what the app gives.
pub fn tables_app_calls_and_previews_are_the_apps(way: &Way) {
    let desk = Desk::new(way);
    let ana_at = &desk.reached.ana;
    let table = ana_at.open_table(&ana(), "note.raw", Value::Null).unwrap();
    assert_eq!((table.name.as_str(), table.rows), ("note.raw", 3));
    let rows = ana_at.table_rows(&ana(), &table.id, &[], 1, 2, Value::Null).unwrap();
    assert_eq!((rows.total, rows.ipc), (3, vec![1, 2]));
    ana_at.close_table(&ana(), &table.id).unwrap();
    let echo = Request::AppCall { method: "echo".into(), body: json!({ "a": 1 }) };
    assert_eq!(ana_at.call(&ana(), echo).unwrap(), Answer::AppAnswer { body: json!({ "a": 1 }) });
    let (target, filling) = copy(&desk);
    let preview = Request::Preview { target, filling, start: vec![0], size: vec![3], options: BTreeMap::new() };
    assert!(matches!(ana_at.call(&ana(), preview), Ok(Answer::Previewed { outputs }) if outputs[0].data == [7; 3]));
}

// ---- §6.5 Documents ----

/// Opening a document that is open gives the same one, and the edits made since.
pub fn everyone_opens_the_same_document(way: &Way) {
    let desk = Desk::new(way);
    let first = desk.fruit();
    assert_eq!(texts(&first), ["apple", "pear"]);
    assert_eq!((first.info.revision, first.info.unsaved, first.info.can_undo), (0, false, false));
    assert_eq!((first.info.kind.as_str(), first.info.path.as_str()), ("list", "fruit.list"));
    desk.reached.ana.apply_edits(&ana(), &first.info.doc, vec![add("fig")], None).unwrap();

    // Another spelling of the same file, by somebody else
    let ben_at = &desk.reached.ben;
    let second = ben_at.open_doc(&ben(), "list", "./fruit.list").unwrap();
    assert_eq!((&second.info.doc, second.info.revision), (&first.info.doc, 1));
    assert_eq!(texts(&second), ["apple", "pear", "fig"]);
    assert_eq!(ben_at.docs(&ben()).unwrap(), [second.info]);

    let missing = |kind: &str, path: &str| ben_at.open_doc(&ben(), kind, path);
    assert!(matches!(missing("list", "none.list"), Err(RuntimeError::NotFound(_))));
    assert!(matches!(missing("poem", "fruit.list"), Err(RuntimeError::NotFound(_))));
    assert!(matches!(ben_at.get_doc(&ben(), "doc-999"), Err(RuntimeError::NotFound(_))));
}

/// One edit that makes no sense any more refuses the whole apply: nothing changes, nobody is told.
pub fn edits_are_applied_together_or_not_at_all(way: &Way) {
    let desk = Desk::new(way);
    let (ana_at, ben_at) = (&desk.reached.ana, &desk.reached.ben);
    let doc = desk.fruit().info;
    let events = ben_at.subscribe(&ben(), watch_docs(&[&doc])).unwrap();
    next(&events);
    ana_at.apply_edits(&ana(), &doc.doc, vec![remove(1)], None).unwrap();

    // Ben has not seen that the apple is gone
    let late = ben_at.apply_edits(&ben(), &doc.doc, vec![add("fig"), remove(1)], None);
    assert!(matches!(&late, Err(RuntimeError::Invalid(why)) if why.contains("no item 1")), "{late:?}");
    let now = ben_at.get_doc(&ben(), &doc.doc).unwrap();
    assert_eq!((now.info.revision, texts(&now)), (1, vec!["pear".to_string()]));

    // An edit that still makes sense goes in, though the document moved on
    let (info, made) = ben_at.apply_edits(&ben(), &doc.doc, vec![add("fig"), remove(2)], None).unwrap();
    assert_eq!((info.revision, made.len()), (2, 2));
    let told: Vec<u64> = (0..2)
        .map(|_| match next(&events).change {
            Change::Doc { info, .. } => info.revision,
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(told, [1, 2], "the refused apply was not told");
}

/// `if_revision`: refused with `conflict` when the document moved on.
pub fn an_edit_for_an_older_revision_conflicts_when_asked(way: &Way) {
    let desk = Desk::new(way);
    let (ana_at, ben_at) = (&desk.reached.ana, &desk.reached.ben);
    let doc = desk.fruit().info.doc;
    ana_at.apply_edits(&ana(), &doc, vec![add("fig")], Some(0)).unwrap();
    let late = ben_at.apply_edits(&ben(), &doc, vec![add("plum")], Some(0));
    assert!(matches!(late, Err(RuntimeError::Conflict(_))), "{late:?}");
    let now = ben_at.get_doc(&ben(), &doc).unwrap();
    assert_eq!(texts(&now), ["apple", "pear", "fig"]);
    ben_at.apply_edits(&ben(), &doc, vec![add("plum")], Some(now.info.revision)).unwrap();
}

/// What an edit makes is numbered by the document; each edit records who made it, through what.
pub fn the_document_numbers_what_an_edit_makes(way: &Way) {
    let desk = Desk::new(way);
    let doc = desk.fruit().info.doc;
    let (_, made) = desk.reached.ana.apply_edits(&ana(), &doc, vec![add("fig"), remove(1), add("plum")], None).unwrap();
    assert_eq!(made, [json!(3), Value::Null, json!(4)]);
    let (_, made) = desk.reached.ben.apply_edits(&ben(), &doc, vec![add("lime")], None).unwrap();
    assert_eq!(made, [json!(5)]);
    let log = desk.reached.ben.get_doc(&ben(), &doc).unwrap().body["log"].clone();
    let who = |i: usize| (log[i]["by"].as_str().unwrap(), log[i]["via"].as_str().unwrap());
    assert_eq!((who(0), who(3)), (("ana", "app"), ("ben", "agent")));
    assert!(log[0]["at"].is_u64());
}

/// Undo takes the last apply back whole, whoever made it; redo puts it again.
pub fn undo_takes_back_the_last_apply_whoever_made_it(way: &Way) {
    let desk = Desk::new(way);
    let (ana_at, ben_at) = (&desk.reached.ana, &desk.reached.ben);
    let doc = desk.fruit().info.doc;
    ana_at.apply_edits(&ana(), &doc, vec![add("fig"), add("plum")], None).unwrap();
    let undone = ben_at.undo_doc(&ben(), &doc).unwrap();
    assert_eq!(texts(&undone), ["apple", "pear"]);
    assert_eq!((undone.info.revision, undone.info.can_undo, undone.info.can_redo), (2, false, true));
    assert!(matches!(ben_at.undo_doc(&ben(), &doc), Err(RuntimeError::Invalid(_))));
    let redone = ana_at.redo_doc(&ana(), &doc).unwrap();
    assert_eq!((texts(&redone).len(), redone.info.revision, redone.info.can_redo), (4, 3, false));
}

/// Closed by everyone it is let go, unless it has unsaved edits: then it waits for whoever opens
/// it next.
pub fn a_closed_document_is_kept_while_unsaved(way: &Way) {
    let desk = Desk::new(way);
    let (ana_at, ben_at) = (&desk.reached.ana, &desk.reached.ben);
    let doc = desk.fruit().info.doc;
    ana_at.apply_edits(&ana(), &doc, vec![add("fig")], None).unwrap();
    ana_at.close_doc(&ana(), &doc).unwrap();

    let kept = ben_at.open_doc(&ben(), "list", "fruit.list").unwrap();
    assert_eq!((&kept.info.doc, kept.info.unsaved), (&doc, true));
    assert_eq!(texts(&kept), ["apple", "pear", "fig"]);
    let saved = ben_at.save_doc(&ben(), &doc).unwrap();
    assert_eq!((saved.info.revision, saved.info.unsaved), (1, false), "a save is no revision");
    assert_eq!(std::fs::read_to_string(desk.folder.join("fruit.list")).unwrap(), "apple\npear\nfig\n");
    ben_at.close_doc(&ben(), &doc).unwrap();
    assert!(matches!(ben_at.get_doc(&ben(), &doc), Err(RuntimeError::NotFound(_))));
    assert!(ben_at.docs(&ben()).unwrap().is_empty());
}

/// A document stays while somebody who opened it has not closed it.
pub fn nobody_closes_a_document_for_somebody_else(way: &Way) {
    let desk = Desk::new(way);
    let (ana_at, ben_at) = (&desk.reached.ana, &desk.reached.ben);
    let doc = desk.fruit().info.doc;
    desk.fruit();
    ben_at.close_doc(&ben(), &doc).unwrap();
    ana_at.close_doc(&ana(), &doc).unwrap();
    assert!(ana_at.get_doc(&ana(), &doc).is_ok(), "opened twice, closed once");
    ana_at.close_doc(&ana(), &doc).unwrap();
    assert!(matches!(ana_at.get_doc(&ana(), &doc), Err(RuntimeError::NotFound(_))));
}

/// A save over a file something else wrote is refused with `conflict`, and nothing is lost.
pub fn a_save_over_somebody_elses_file_conflicts(way: &Way) {
    let desk = Desk::new(way);
    let ana_at = &desk.reached.ana;
    let doc = desk.fruit().info.doc;
    ana_at.apply_edits(&ana(), &doc, vec![add("fig")], None).unwrap();
    std::fs::write(desk.folder.join("fruit.list"), "somebody else's\n").unwrap();
    let save = ana_at.save_doc(&ana(), &doc);
    assert!(matches!(save, Err(RuntimeError::Conflict(_))), "{save:?}");
    assert_eq!(std::fs::read_to_string(desk.folder.join("fruit.list")).unwrap(), "somebody else's\n");
    let now = ana_at.get_doc(&ana(), &doc).unwrap();
    assert_eq!((texts(&now).len(), now.info.unsaved), (3, true));
}

/// A discard throws away everybody's unsaved edits: the file's own text, nothing to undo, one
/// revision more, told without edits. Without unsaved edits nothing happens.
pub fn a_discard_goes_back_to_what_is_saved(way: &Way) {
    let desk = Desk::new(way);
    let (ana_at, ben_at) = (&desk.reached.ana, &desk.reached.ben);
    let doc = desk.fruit().info;
    ana_at.apply_edits(&ana(), &doc.doc, vec![add("fig")], None).unwrap();
    ana_at.save_doc(&ana(), &doc.doc).unwrap();
    ana_at.apply_edits(&ana(), &doc.doc, vec![add("plum")], None).unwrap();
    ben_at.apply_edits(&ben(), &doc.doc, vec![remove(1)], None).unwrap();
    let events = ana_at.subscribe(&ana(), watch_docs(&[&doc])).unwrap();
    next(&events);

    let now = ben_at.discard_doc(&ben(), &doc.doc).unwrap();
    assert_eq!(texts(&now), ["apple", "pear", "fig"]);
    assert_eq!(now.info.revision, 4);
    assert_eq!((now.info.unsaved, now.info.can_undo, now.info.can_redo), (false, false, false));
    let Change::Doc { info, by, edits, made, closed } = next(&events).change else { panic!("not a document's") };
    assert_eq!((info, by.by.as_str(), edits.len(), made.len(), closed), (now.info.clone(), "ben", 0, 0, false));
    assert!(matches!(ana_at.undo_doc(&ana(), &doc.doc), Err(RuntimeError::Invalid(_))));

    assert_eq!(ana_at.discard_doc(&ana(), &doc.doc).unwrap(), now, "nothing to throw away");
    assert!(matches!(ana_at.discard_doc(&ana(), "doc-999"), Err(RuntimeError::NotFound(_))));
}

/// A document that waited for its unsaved edits, closed by everyone, is let go once they are
/// thrown away.
pub fn a_discard_lets_a_closed_document_go(way: &Way) {
    let desk = Desk::new(way);
    let (ana_at, ben_at) = (&desk.reached.ana, &desk.reached.ben);
    let doc = desk.fruit().info.doc;
    ana_at.apply_edits(&ana(), &doc, vec![add("fig")], None).unwrap();
    ana_at.close_doc(&ana(), &doc).unwrap();
    assert_eq!(ben_at.docs(&ben()).unwrap().len(), 1);
    ben_at.discard_doc(&ben(), &doc).unwrap();
    assert!(matches!(ben_at.get_doc(&ben(), &doc), Err(RuntimeError::NotFound(_))));
    let again = ben_at.open_doc(&ben(), "list", "fruit.list").unwrap();
    assert_eq!(texts(&again), ["apple", "pear"]);
    assert_ne!(again.info.doc, doc, "an id is never given again");
}

// ---- §6.6 Events ----

/// One event per thing watched, saying where it is now; what is not there is refused.
pub fn a_subscription_starts_with_where_things_are(way: &Way) {
    let desk = Desk::new(way);
    let ben_at = &desk.reached.ben;
    let doc = desk.fruit().info;
    desk.reached.ana.apply_edits(&ana(), &doc.doc, vec![add("fig")], None).unwrap();
    let events = ben_at.subscribe(&ben(), watch_docs(&[&doc])).unwrap();
    let first = next(&events);
    assert_eq!(first.sequence, 1);
    let Change::Doc { info, edits, closed, .. } = first.change else { panic!("not a document's") };
    assert_eq!((info.doc, info.revision, edits.len(), closed), (doc.doc, 1, 0, false));

    let none = Watched { docs: vec!["doc-999".into()], ..Default::default() };
    assert!(matches!(ben_at.subscribe(&ben(), none), Err(RuntimeError::NotFound(_))));
    let none = Watched { runs: vec!["run-0".into()], ..Default::default() };
    assert!(matches!(ben_at.subscribe(&ben(), none), Err(RuntimeError::NotFound(_))));
    assert!(matches!(ben_at.subscribe(&ben(), Watched::default()), Err(RuntimeError::Invalid(_))));
}

/// Each change is told with its edits and who made it, in the order of the revisions.
pub fn callers_hear_of_each_others_edits_in_order(way: &Way) {
    let desk = Desk::new(way);
    let (ana_at, ben_at) = (&desk.reached.ana, &desk.reached.ben);
    let doc = desk.fruit().info;
    let hears = |events: &crate::Events| match next(events).change {
        Change::Doc { info, by, edits, .. } => (info.revision, by.by, edits),
        other => panic!("{other:?}"),
    };
    let of_ana = ana_at.subscribe(&ana(), watch_docs(&[&doc])).unwrap();
    let of_ben = ben_at.subscribe(&ben(), watch_docs(&[&doc])).unwrap();
    hears(&of_ana);
    hears(&of_ben);
    ana_at.apply_edits(&ana(), &doc.doc, vec![add("fig")], None).unwrap();
    ben_at.apply_edits(&ben(), &doc.doc, vec![remove(3)], None).unwrap();
    ben_at.undo_doc(&ben(), &doc.doc).unwrap();
    ana_at.save_doc(&ana(), &doc.doc).unwrap();
    for events in [&of_ana, &of_ben] {
        assert_eq!(hears(events), (1, "ana".into(), vec![add("fig")]));
        assert_eq!(hears(events), (2, "ben".into(), vec![remove(3)]));
        assert_eq!(hears(events), (3, "ben".into(), vec![]));
        assert_eq!(hears(events), (3, "ana".into(), vec![]), "the save");
    }

    // Both at once: everybody hears every revision once, in order
    std::thread::scope(|s| {
        for (runtime, caller) in [(ana_at, ana()), (ben_at, ben())] {
            let doc = &doc.doc;
            s.spawn(move || {
                for _ in 0..20 {
                    runtime.apply_edits(&caller, doc, vec![add("more")], None).unwrap();
                }
            });
        }
    });
    for events in [&of_ana, &of_ben] {
        let revisions: Vec<u64> = (0..40).map(|_| hears(events).0).collect();
        assert_eq!(revisions, (4..44).collect::<Vec<u64>>());
    }
}

/// A subscriber learns the number of what somebody else's edit made without reading the document.
pub fn an_event_says_what_the_edits_made(way: &Way) {
    let desk = Desk::new(way);
    let (ana_at, ben_at) = (&desk.reached.ana, &desk.reached.ben);
    let doc = desk.fruit().info;
    let events = ben_at.subscribe(&ben(), watch_docs(&[&doc])).unwrap();
    next(&events);
    let (_, answered) = ana_at.apply_edits(&ana(), &doc.doc, vec![add("fig"), remove(1)], None).unwrap();
    let Change::Doc { made, .. } = next(&events).change else { panic!("not a document's") };
    assert_eq!((made.len(), &made), (2, &answered));
    let fig = made[0].as_u64().expect("the fig's number");
    ben_at.apply_edits(&ben(), &doc.doc, vec![remove(fig)], None).unwrap();
    next(&events);
    ben_at.undo_doc(&ben(), &doc.doc).unwrap();
    let Change::Doc { edits, made, .. } = next(&events).change else { panic!("not a document's") };
    assert!(edits.is_empty() && made.is_empty());
}

/// `all_docs`: a document opened later is told too, and when it is let go.
pub fn watching_every_document_includes_later_ones(way: &Way) {
    let desk = Desk::new(way);
    std::fs::write(desk.folder.join("nuts.list"), "almond\n").unwrap();
    let fruit = desk.fruit().info;
    let watch = Watched { all_docs: true, ..Default::default() };
    let events = desk.reached.ben.subscribe(&ben(), watch).unwrap();
    let hears = || match next(&events).change {
        Change::Doc { info, closed, .. } => (info.doc, closed),
        other => panic!("{other:?}"),
    };
    assert_eq!(hears(), (fruit.doc, false));
    let nuts = desk.reached.ana.open_doc(&ana(), "list", "nuts.list").unwrap().info;
    assert_eq!(hears(), (nuts.doc.clone(), false));
    desk.reached.ana.close_doc(&ana(), &nuts.doc).unwrap();
    assert_eq!(hears(), (nuts.doc, true));
}

/// `runs`: where the run is, then each change until it ended.
pub fn a_run_is_followed_to_its_end(way: &Way) {
    let desk = Desk::new(way);
    let run = desk.reached.ana.run(&ana(), wait(), BTreeMap::new()).unwrap();
    let watch = Watched { runs: vec![run.clone()], ..Default::default() };
    let events = desk.reached.ben.subscribe(&ben(), watch.clone()).unwrap();
    let state = |events: &crate::Events| match next(events).change {
        Change::Run { run: told, state } => {
            assert_eq!(told, run);
            state
        }
        other => panic!("{other:?}"),
    };
    assert!(!matches!(state(&events), RunState::Ended { .. }));
    desk.app.go.store(true, Ordering::Relaxed);
    let record = loop {
        if let RunState::Ended { record } = state(&events) {
            break record;
        }
    };
    assert_eq!(record.status, RunStatus::Succeeded);

    // One that ended is told as ended
    let events = desk.reached.ben.subscribe(&ben(), watch).unwrap();
    assert!(matches!(state(&events), RunState::Ended { .. }));
}

/// A subscriber that does not read holds nobody up, and is told how many events were left out.
pub fn a_slow_subscriber_is_told_what_it_missed(way: &Way) {
    let desk = Desk::new(way);
    let ana_at = &desk.reached.ana;
    let doc = desk.fruit().info;
    let events = desk.reached.ben.subscribe(&ben(), watch_docs(&[&doc])).unwrap();
    let edits = 2 * EVENTS_WAITING as u64 + 50;
    for i in 0..edits {
        // Added and removed in turn, so the list stays short
        let edit = if i % 2 == 0 { add("fig") } else { remove(3 + i / 2) };
        ana_at.apply_edits(&ana(), &doc.doc, vec![edit], None).unwrap();
    }
    let (mut told, mut missed, mut sequence) = (0, 0, 0);
    while told + missed < edits + 1 {
        let event = next(&events);
        sequence += 1;
        assert_eq!(event.sequence, sequence);
        match event.change {
            Change::Doc { .. } => told += 1,
            Change::Missed { events } => missed += events,
            other => panic!("{other:?}"),
        }
    }
    assert!(missed > 0, "{told} told");
    assert_eq!(told + missed, edits + 1);
    assert_eq!(ana_at.get_doc(&ana(), &doc.doc).unwrap().info.revision, edits);
}

// ---- §6.7 Views and cancelling ----

/// `source.view`: the samples when they are few, else the least and greatest per column.
pub fn a_view_is_what_a_screen_shows(way: &Way) {
    let desk = Desk::new(way);
    let view = |view: SourceView| desk.reached.ana.view_source(&ana(), view, &Cancel::default());
    let of = |rows: &[u32], start, end, width| SourceView {
        path: "note.raw".into(),
        rows: rows.to_vec(),
        start,
        end,
        width,
        ..Default::default()
    };
    let few = view(of(&[2, 0], 10, 13, 100)).unwrap();
    assert_eq!((few.reduced, few.complete, few.shape), (false, true, vec![2, 3]));
    assert_eq!(few.values, [2010.0, 2011.0, 2012.0, 10.0, 11.0, 12.0]);
    let many = view(SourceView { compression: "lz4".into(), ..of(&[1], 0, 1000, 4) }).unwrap();
    assert_eq!((many.reduced, many.shape), (true, vec![1, 4, 2]));
    assert_eq!(many.values, [1000.0, 1249.0, 1250.0, 1499.0, 1500.0, 1749.0, 1750.0, 1999.0]);

    assert!(matches!(view(of(&[0], 0, 10, 0)), Err(RuntimeError::Invalid(_))));
    let outside = SourceView { path: "../note.raw".into(), ..of(&[0], 0, 10, 10) };
    assert!(matches!(view(outside), Err(RuntimeError::Forbidden(_))));
}

/// Several blocks of one signal come in one answer, in the order asked for.
pub fn a_view_has_several_blocks(way: &Way) {
    let desk = Desk::new(way);
    let block = |rows: &[u32], start, end, width| ViewBlock { rows: rows.to_vec(), start, end, width };
    let view = SourceView {
        path: "note.raw".into(),
        rows: vec![1],
        start: 0,
        end: 2,
        width: 10,
        blocks: vec![block(&[3, 0], 5, 7, 10), block(&[2], 0, 100, 2)],
        order: 7,
        ..Default::default()
    };
    let seen = desk.reached.ana.view_source(&ana(), view.clone(), &Cancel::default()).unwrap();
    assert_eq!((seen.shape, seen.values), (vec![1, 2], vec![1000.0, 1001.0]));
    let [few, many] = seen.blocks.as_slice() else { panic!("{} blocks", seen.blocks.len()) };
    assert_eq!((few.reduced, few.shape.as_slice()), (false, [2, 2].as_slice()));
    assert_eq!(few.values, [3005.0, 3006.0, 5.0, 6.0]);
    assert_eq!((many.reduced, many.shape.as_slice()), (true, [1, 2, 2].as_slice()));
    assert_eq!(many.values, [2000.0, 2049.0, 2050.0, 2099.0]);

    let empty = SourceView { blocks: vec![block(&[], 0, 1, 1)], ..view };
    let refused = desk.reached.ana.view_source(&ana(), empty, &Cancel::default());
    assert!(matches!(refused, Err(RuntimeError::Invalid(_))));
}

/// A subscription to an overview starts with how far it is, and hears of every part after.
pub fn an_overview_is_told_of_until_it_is_whole(way: &Way) {
    let desk = Desk::new(way);
    let of = |path: &str| Overview { path: path.into(), ..Default::default() };
    let watch = |path: &str| Watched { overviews: vec![of(path)], ..Default::default() };
    let events = desk.reached.ana.subscribe(&ana(), watch("note.raw")).unwrap();
    assert_eq!(next(&events).change, Change::Overview { of: 0, state: overview_after(2) });
    for parts in [3, 4] {
        let poke = Request::AppCall { method: "poke".into(), body: json!(null) };
        desk.reached.ana.call(&ana(), poke).unwrap();
        assert_eq!(next(&events).change, Change::Overview { of: 0, state: overview_after(parts) });
    }
    assert!(desk.app.overviews.lock().unwrap().is_empty(), "nobody is told any more");
    assert!(desk.reached.ana.subscribe(&ana(), watch("fruit.list")).is_err());
    let hidden = desk.reached.ben.subscribe(&ben(), watch("../note.raw"));
    assert!(matches!(hidden, Err(RuntimeError::Forbidden(_))));
}

/// Cancelling a call stops the work on it, and its caller waits no longer.
pub fn a_view_nobody_wants_any_more_is_stopped(way: &Way) {
    let desk = Desk::new(way);
    std::fs::write(desk.folder.join("slow.raw"), "").unwrap();
    let view = SourceView { path: "slow.raw".into(), rows: vec![0], end: 10, width: 10, ..Default::default() };
    let cancel = Cancel::default();
    std::thread::scope(|s| {
        let waiting = s.spawn(|| desk.reached.ana.view_source(&ana(), view, &cancel));
        until("the view begins", || desk.app.viewing.load(Ordering::SeqCst) == 1);
        let asked = Instant::now();
        cancel.cancel();
        assert!(waiting.join().unwrap().is_err());
        assert!(asked.elapsed() < PATIENCE);
    });
    until("the runtime stops working on it", || desk.app.stopped.load(Ordering::SeqCst) == 1);
}

// ---- What a paired client may do ----

/// An app's own call given a document's id finds the document, and is told when a client asks.
pub fn the_apps_calls_find_an_open_document(way: &Way) {
    let desk = Desk::new(way);
    let doc = desk.fruit().info.doc;
    let find = |id: &str| desk.reached.ben.call(&ben(), Request::AppCall { method: "where".into(), body: json!(id) });
    let there = json!({
        "path": desk.folder.join("fruit.list").to_string_lossy(),
        "revision": 0,
        "client": desk.reached.cyd.is_some(),
        "by": "ben",
    });
    assert_eq!(find(&doc).unwrap(), Answer::AppAnswer { body: there });
    assert!(matches!(find("doc-999"), Err(RuntimeError::NotFound(_))));
}

/// A client that may only read is refused every call that changes something, and no other.
pub fn a_reader_changes_nothing(way: &Way) {
    let desk = Desk::new(way);
    let Some(cyd_at) = &desk.reached.cyd else { return };
    let doc = desk.fruit().info;
    let run = desk.reached.ana.run(&ana(), wait(), BTreeMap::new()).unwrap();
    let (target, filling) = copy(&desk);
    let done = desk.reached.ana.run(&ana(), target.clone(), filling.clone()).unwrap();
    let id = desk.reached.ana.wait(&ana(), &done).unwrap().outputs["copy"].clone();
    let app = |method: &str| Request::AppCall { method: method.into(), body: json!(1) };
    let changing = [
        Request::Run { target, fillings: vec![filling], options: BTreeMap::new() },
        Request::RunCancel { run },
        Request::ResultExport { id, path: "out.raw".into() },
        app("poke"),
        // Not told by `methods`, so nobody knows that it changes nothing
        app("whisper"),
        Request::DocApply { doc: doc.doc.clone(), edits: vec![add("fig")], if_revision: None },
        Request::DocUndo { doc: doc.doc.clone(), redo: false },
        Request::DocSave { doc: doc.doc.clone() },
        Request::DocDiscard { doc: doc.doc.clone() },
    ];
    for request in changing {
        assert!(request.changes(), "{request:?}");
        let answer = cyd_at.call(&cyd(), request.clone());
        assert!(matches!(answer, Err(RuntimeError::Forbidden(_))), "{request:?}: {answer:?}");
    }
    assert_eq!(desk.app.poked.load(Ordering::SeqCst), 0);
    assert_eq!(cyd_at.call(&cyd(), app("echo")).unwrap(), Answer::AppAnswer { body: json!(1) });
    assert_eq!(cyd_at.open_doc(&cyd(), "list", "fruit.list").unwrap().info, doc);
    let events = cyd_at.subscribe(&cyd(), watch_docs(&[&doc])).unwrap();
    next(&events);
    cyd_at.close_doc(&cyd(), &doc.doc).unwrap();
    desk.app.go.store(true, Ordering::Relaxed);
}

/// A document the runtime's own process opened outside the served folder is not there for a client.
pub fn a_client_names_only_what_is_served(way: &Way) {
    let desk = Desk::new(way);
    let ana_at = &desk.reached.ana;
    let up = ana_at.open_doc(&ana(), "list", "../fruit.list");
    assert!(matches!(up, Err(RuntimeError::Forbidden(_))), "{up:?}");
    if desk.reached.cyd.is_none() {
        return;
    }
    let elsewhere = desk.folder.with_extension("elsewhere");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let path = elsewhere.join("own.list");
    std::fs::write(&path, "mine\n").unwrap();
    let path = path.to_string_lossy();
    let own = desk.local.open_doc(&ana(), "list", &path).unwrap().info;
    let _ = std::fs::remove_dir_all(&elsewhere);

    assert!(matches!(ana_at.open_doc(&ana(), "list", &path), Err(RuntimeError::Forbidden(_))));
    assert!(matches!(ana_at.get_doc(&ana(), &own.doc), Err(RuntimeError::NotFound(_))));
    assert!(matches!(ana_at.save_doc(&ana(), &own.doc), Err(RuntimeError::NotFound(_))));
    assert!(matches!(ana_at.subscribe(&ana(), watch_docs(&[&own])), Err(RuntimeError::NotFound(_))));
    assert!(ana_at.docs(&ana()).unwrap().is_empty());
    let everything = Watched { all_docs: true, ..Default::default() };
    let events = ana_at.subscribe(&ana(), everything).unwrap();
    let fruit = desk.fruit().info;
    let Change::Doc { info, .. } = next(&events).change else { panic!("not a document's") };
    assert_eq!(info.doc, fruit.doc, "only what is served is told");
}
