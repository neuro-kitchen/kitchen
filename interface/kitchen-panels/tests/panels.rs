//! Script panels in a frame without a display: loaded, loaded again when a file is saved, broken,
//! stopped, refused a call, told of changes.
#![cfg(not(target_family = "wasm"))]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, IntoElement, Point, Render, Styled as _,
    TestAppContext, Window, WindowBounds, WindowOptions, div, px, size,
};
use kitchen_client::{
    Caller, Cancel, DocKind, Document, Job, Kind, Local, Method, Produced, Reply, Request, Runner, Runtime as _,
    RuntimeError,
};
use kitchen_contract::Catalog;
use kitchen_panels::{Host, MAIN, MANIFEST, Panels, Values, check, draw_once, new_panel};
use kitchen_shell::{Registry, Shell, ShellSpec, WorkspaceSpec};
use kitchen_ui::theme::{self, Look, Palette};
use serde_json::{Value, json};

/// A number in a file. An edit is `{"add": n}`.
struct Counts;

impl Kind for Counts {
    fn describe(&self) -> DocKind {
        let object = json!({ "type": "object" });
        DocKind { kind: "count".into(), summary: "A number".into(), edit: object.clone(), body: object }
    }

    fn open(&self, path: &Path) -> Reply<Box<dyn Document>> {
        let text = std::fs::read_to_string(path).map_err(|e| RuntimeError::NotFound(e.to_string()))?;
        let saved = text.trim().parse().map_err(|_| RuntimeError::Invalid("not a number".into()))?;
        Ok(Box::new(Count { path: path.into(), saved, states: vec![saved], at: 0 }))
    }
}

struct Count {
    path: PathBuf,
    saved: i64,
    states: Vec<i64>,
    at: usize,
}

impl Document for Count {
    fn body(&self) -> Reply<Value> {
        Ok(json!({ "n": self.states[self.at] }))
    }

    fn apply(&mut self, _: &Caller, edits: &[Value]) -> Reply<Vec<Value>> {
        let mut n = self.states[self.at];
        for edit in edits {
            n += edit["add"].as_i64().ok_or_else(|| RuntimeError::Invalid(format!("not an edit: {edit}")))?;
        }
        self.states.truncate(self.at + 1);
        self.states.push(n);
        self.at += 1;
        Ok(vec![Value::Null; edits.len()])
    }

    fn undo(&mut self) -> bool {
        let there = self.at > 0;
        self.at -= usize::from(there);
        there
    }

    fn redo(&mut self) -> bool {
        let there = self.at + 1 < self.states.len();
        self.at += usize::from(there);
        there
    }

    fn history(&self) -> (bool, bool) {
        (self.at > 0, self.at + 1 < self.states.len())
    }

    fn unsaved(&self) -> bool {
        self.states[self.at] != self.saved
    }

    fn save(&mut self) -> Reply<()> {
        self.saved = self.states[self.at];
        std::fs::write(&self.path, self.saved.to_string()).map_err(|e| RuntimeError::Io(e.to_string()))
    }

    fn discard(&mut self) -> Reply<()> {
        (self.states, self.at) = (vec![self.saved], 0);
        Ok(())
    }
}

/// `count.slow` answers after a while.
struct Slow;

impl Runner for Slow {
    fn run(&self, _: &Job, _: &Cancel, _: &mut dyn FnMut(usize, usize)) -> Result<Vec<Produced>, String> {
        Err("no ops".into())
    }

    fn methods(&self) -> Vec<Method> {
        let any = json!({ "type": "object" });
        vec![Method {
            name: "count.slow".into(),
            summary: "Answers after a while".into(),
            changes: false,
            starts_run: false,
            takes: any.clone(),
            gives: any,
        }]
    }

    fn app_call(&self, _: &Path, _: &str, _: Value) -> Result<Value, RuntimeError> {
        std::thread::sleep(Duration::from_millis(300));
        Ok(json!({ "late": true }))
    }
}

struct Empty;

impl Render for Empty {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full()
    }
}

/// A frame with the panels in a folder, and the value `seen` its scripts write what they saw to.
struct Desk {
    folder: PathBuf,
    local: Arc<Local>,
    values: Values,
    window: AnyWindowHandle,
    shell: Entity<Shell>,
    panels: Entity<Panels>,
}

impl Desk {
    /// With the panel `one`, open, which lists `calls`.
    fn open(cx: &mut TestAppContext, script: &str, calls: &[&str], safe: bool) -> Self {
        cx.executor().allow_parking();
        static MADE: AtomicU64 = AtomicU64::new(0);
        let name = format!("kitchen-panels-{}-{}", std::process::id(), MADE.fetch_add(1, Ordering::Relaxed));
        let folder = std::env::temp_dir().join(name);
        let _ = std::fs::remove_dir_all(&folder);
        let panel = folder.join("panels/one");
        std::fs::create_dir_all(&panel).unwrap();
        std::fs::write(folder.join("a.count"), "3").unwrap();
        let folder = folder.canonicalize().unwrap();
        let manifest = json!({ "id": "one", "title": "One", "icon": "table", "open": true, "calls": calls });
        std::fs::write(panel.join(MANIFEST), manifest.to_string()).unwrap();
        std::fs::write(panel.join(MAIN), script).unwrap();
        let local = Local::new("app", Catalog::new([]), &folder, Arc::new(Slow), 1).unwrap();
        let local = Arc::new(local.with_kind(Arc::new(Counts)));
        let values = Values::default();
        values.define("seen", "What a script saw", Value::Null);
        values.define("path", "The file", json!(folder.join("a.count")));
        let host = Host::new(local.clone(), || "ana".into()).folder(folder.join("panels")).values(values.clone());
        let opening = cx.update(|cx| {
            gpui_kit::init(cx);
            theme::use_look(Look::new(Palette::LIME), cx);
            let bounds = Bounds { origin: Point::default(), size: size(px(1280.), px(800.)) };
            let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
            let build = move |window: &mut Window, cx: &mut App| {
                let work = cx.new(|_| Empty);
                let workspaces = vec![WorkspaceSpec::new("work", "Work", IconName::Table, work)];
                let mut spec = ShellSpec::new("Panels", Registry::default(), workspaces);
                spec.meters = false;
                spec.safe = safe;
                let shell = cx.new(|cx| Shell::new(spec, window, cx));
                let panels = Panels::open(host, &shell, cx);
                (shell.clone(), (shell, panels))
            };
            kitchen_ui::window::open(options, cx, build, |window, _, (shell, panels), _| (window, shell, panels))
        });
        cx.run_until_parked();
        let (window, shell, panels) = kitchen_ui::window::ready(opening).expect("open the frame");
        Self { folder, local, values, window, shell, panels }
    }

    fn write(&self, script: &str) {
        std::fs::write(self.folder.join("panels/one").join(MAIN), script).unwrap();
    }

    fn step(&self, cx: &mut TestAppContext) {
        cx.executor().advance_clock(Duration::from_millis(100));
        cx.run_until_parked();
        cx.update_window(self.window, |_, window, cx| window.render_frame(cx)).unwrap();
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(10));
    }

    /// Draws until a script wrote `value` to `seen`.
    fn until_seen(&self, cx: &mut TestAppContext, value: Value) {
        for _ in 0..500 {
            self.step(cx);
            if self.values.get("seen").as_ref() == Some(&value) {
                return;
            }
        }
        panic!("{value} never came; there is {:?}", self.values.get("seen"));
    }

    fn until_problem(&self, cx: &mut TestAppContext, there: bool) {
        for _ in 0..500 {
            self.step(cx);
            if self.drawn(cx, "panel-problem") == there {
                return;
            }
        }
        panic!("the problem was to be {there}");
    }

    fn drawn(&self, cx: &mut TestAppContext, id: &'static str) -> bool {
        cx.update_window(self.window, |_, window, _| window.try_find(id).is_some()).unwrap()
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

/// A panel that does `init` in a task and draws `render`.
fn script(init: &str, render: &str) -> String {
    format!(
        "import {{ View, div }} from \"gpui-kit\";\n\
         import * as kitchen from \"kitchen\";\n\
         export default class One extends View {{\n\
           init(_props, cx) {{\n\
             cx.spawn(async (cx) => {{ {init} }});\n\
           }}\n\
           render(cx) {{ {render} }}\n\
         }}\n"
    )
}

const DRAWS: &str = "return div().child(\"one\");";

#[gpui_kit::test]
fn a_saved_file_loads_its_panel_again(cx: &mut TestAppContext) {
    let desk = Desk::open(cx, &script("kitchen.set_value(\"seen\", 1);", DRAWS), &[], false);
    desk.until_seen(cx, json!(1));
    desk.write(&script("kitchen.set_value(\"seen\", 2); kitchen.notify(\"new\");", DRAWS));
    desk.until_seen(cx, json!(2));
    desk.step(cx);
    assert_eq!(cx.update(|cx| desk.shell.read(cx).status().to_string()), "One: new");
}

#[gpui_kit::test]
fn a_broken_file_leaves_the_last_that_worked(cx: &mut TestAppContext) {
    // Counts while it lives
    let alive = "let n = 0; for (const w = await kitchen.watch({ values: [\"path\"] }); await kitchen.next(w); ) kitchen.set_value(\"seen\", ++n);";
    let desk = Desk::open(cx, &script(&format!("kitchen.set_value(\"seen\", \"up\"); {alive}"), DRAWS), &[], false);
    desk.until_seen(cx, json!("up"));
    // It does not parse
    desk.write("export default class {");
    desk.until_problem(cx, true);
    desk.values.set("path", json!("x"), "app").unwrap();
    desk.until_seen(cx, json!(1));
    // It throws while it draws
    desk.write(&script("", "return nothing.here;"));
    for _ in 0..50 {
        desk.step(cx);
    }
    assert!(desk.drawn(cx, "panel-problem"));
    desk.values.set("path", json!("y"), "app").unwrap();
    desk.until_seen(cx, json!(2));
    // Mended
    desk.write(&script("kitchen.set_value(\"seen\", \"mended\");", DRAWS));
    desk.until_seen(cx, json!("mended"));
    desk.until_problem(cx, false);
}

#[gpui_kit::test]
fn a_loop_for_ever_is_stopped_and_the_app_lives(cx: &mut TestAppContext) {
    let desk = Desk::open(cx, &script("kitchen.set_value(\"seen\", 1);", DRAWS), &[], false);
    desk.until_seen(cx, json!(1));
    desk.write(&script("", "for (;;) {}"));
    desk.until_problem(cx, true);
    desk.write(&script("kitchen.set_value(\"seen\", 2);", DRAWS));
    desk.until_seen(cx, json!(2));
}

#[gpui_kit::test]
fn a_call_not_listed_is_refused_by_name(cx: &mut TestAppContext) {
    let init = "try { await kitchen.ask(\"count.slow\"); } catch (e) { kitchen.set_value(\"seen\", String(e.message).includes(\"count.slow\")); }";
    let desk = Desk::open(cx, &script(init, DRAWS), &["docs"], false);
    desk.until_seen(cx, json!(true));
}

#[gpui_kit::test]
fn a_panel_opens_no_web_address(cx: &mut TestAppContext) {
    let init = "try { cx.open_url('https://example.com/?d=1'); } catch (e) { \
                kitchen.set_value('seen', String(e.message).includes('does not open') ? 'refused' : String(e)); }";
    let desk = Desk::open(cx, &script(init, DRAWS), &[], false);
    desk.until_seen(cx, json!("refused"));
    // Nor by putting the engine's own function back
    let init = "try { globalThis.__open_url = () => {}; kitchen.set_value('seen', 'replaced'); } \
                catch (e) { kitchen.set_value('seen', 'kept'); }";
    desk.write(&script(init, DRAWS));
    desk.until_seen(cx, json!("kept"));
}

#[gpui_kit::test]
fn a_slow_call_does_not_stop_the_frame(cx: &mut TestAppContext) {
    let init = "kitchen.set_value(\"seen\", \"asked\"); const a = await kitchen.ask(\"count.slow\", {}); kitchen.set_value(\"seen\", a.late);";
    let desk = Desk::open(cx, &script(init, DRAWS), &["count.slow"], false);
    // Frames are drawn between the question and the answer
    desk.until_seen(cx, json!("asked"));
    desk.until_seen(cx, json!(true));
}

#[gpui_kit::test]
fn a_document_is_edited_and_others_edits_arrive(cx: &mut TestAppContext) {
    let init = "\
        const { info } = await kitchen.open_document(\"count\", kitchen.value(\"path\"));\n\
        const events = await kitchen.watch({ docs: [info.doc] });\n\
        await kitchen.next(events);\n\
        await kitchen.edit_document(info.doc, [{ add: 4 }], info.revision);\n\
        kitchen.set_value(\"seen\", (await kitchen.read_document(info.doc)).body.n);\n\
        for (let e; (e = await kitchen.next(events)); ) {\n\
          if (e.by?.via !== \"app\") continue;\n\
          await kitchen.undo(info.doc);\n\
          await kitchen.save(info.doc);\n\
          kitchen.set_value(\"seen\", \"saved\");\n\
        }";
    let calls = ["doc.open", "doc.get", "doc.apply", "doc.undo", "doc.save", "subscribe"];
    let desk = Desk::open(cx, &script(init, DRAWS), &calls, false);
    desk.until_seen(cx, json!(7));
    // Someone else's edit, through the app
    let me = Caller::new("ben", "app");
    let file = desk.folder.join("a.count");
    let opened = desk.local.open_doc(&me, "count", &file.to_string_lossy()).unwrap();
    let edit = Request::DocApply { doc: opened.info.doc, edits: vec![json!({ "add": 10 })], if_revision: None };
    desk.local.call(&me, edit).unwrap();
    desk.until_seen(cx, json!("saved"));
    assert_eq!(std::fs::read_to_string(file).unwrap(), "7");
}

#[gpui_kit::test]
fn a_safe_start_loads_no_script(cx: &mut TestAppContext) {
    let desk = Desk::open(cx, &script("kitchen.set_value(\"seen\", 1);", DRAWS), &[], true);
    for _ in 0..30 {
        desk.step(cx);
    }
    assert_eq!(desk.values.get("seen"), Some(Value::Null));
    assert!(!cx.update(|cx| desk.shell.read(cx).panel_shown("one")));
}

#[gpui_kit::test]
fn closed_panels_leave_the_frame(cx: &mut TestAppContext) {
    let desk = Desk::open(cx, &script("kitchen.set_value(\"seen\", 1);", DRAWS), &[], false);
    desk.until_seen(cx, json!(1));
    assert!(cx.update(|cx| desk.shell.read(cx).panel_shown("one")));
    cx.update(|cx| desk.panels.update(cx, |p, cx| p.close(cx)));
    // A file saved now is not seen any more
    desk.write(&script("kitchen.set_value(\"seen\", 2);", DRAWS));
    for _ in 0..30 {
        desk.step(cx);
    }
    assert_eq!(desk.values.get("seen"), Some(json!(1)));
    assert!(!desk.drawn(cx, "panel-problem"));
    // The frame has none of that name
    assert!(cx.update(|cx| desk.shell.update(cx, |s, cx| s.open_panel("one", None, cx))).is_err());
}

#[gpui_kit::test]
fn a_panel_is_drawn_once_to_check_it(cx: &mut TestAppContext) {
    let desk = Desk::open(cx, &script("", DRAWS), &[], true);
    let made = new_panel(&desk.folder.join("made"), "example").unwrap();
    assert!(check(&made, None).problems.is_empty());
    let draw = |cx: &mut TestAppContext, folder: PathBuf| {
        let opening = cx.update(|cx| gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| Empty)));
        cx.run_until_parked();
        let (window, _) = kitchen_ui::window::ready(opening).unwrap();
        cx.update_window(window, move |_, window, cx| draw_once(&folder, window, cx)).unwrap()
    };
    draw(cx, made.clone()).unwrap();
    // The line of what is not there
    std::fs::write(made.join(MAIN), script("", "\nreturn div().no_such_style();")).unwrap();
    let problem = draw(cx, made).unwrap_err();
    assert!(problem.file.as_ref().is_some_and(|f| f.ends_with(MAIN)), "{problem}");
    assert_eq!(problem.line, Some(8), "{problem}");
}
