//! Headless tests of the panels around the workspace: opened, moved, closed, kept in a file, the
//! built-in layout restored, the safe start.

use std::cell::Cell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, Context, Entity, IntoElement, ParentElement as _, Point, Render,
    Styled as _, TestAppContext, TestSupportExt as _, Window, WindowBounds, WindowOptions, div, px, size,
};
use gpui_kit::{InteractiveElement as _, SharedString};
use kitchen_shell::frame::RESTORE;
use kitchen_shell::{Layout, LayoutFiles, PanelSpec, Registry, Shell, ShellSpec, WorkspaceSpec};
use kitchen_ui::theme::{self, Look, Palette};
use kitchen_ui::widgets::PaneSide;
use serde_json::{Value, json};

/// A view that is one named box.
struct Named(&'static str);

impl Render for Named {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().id(SharedString::from(self.0)).size_full().child(self.0).test_support()
    }
}

fn panel(id: &'static str, made: &Rc<Cell<usize>>) -> PanelSpec {
    let made = made.clone();
    PanelSpec::new(id, id, IconName::Table, move |_, cx| {
        made.set(made.get() + 1);
        cx.new(|_| Named(id)).into()
    })
}

/// A frame with one workspace and three panels: `list` (left, open), `notes` (bottom) and the
/// script `units` (right, open).
fn open(
    cx: &mut TestAppContext,
    files: LayoutFiles,
    safe: bool,
    width: f32,
) -> (AnyWindowHandle, Entity<Shell>, Registry, Rc<Cell<usize>>) {
    let made = Rc::new(Cell::new(0));
    let counted = made.clone();
    let opening = cx.update(|cx| {
        gpui_kit::init(cx);
        theme::use_look(Look::new(Palette::LIME), cx);
        let bounds = Bounds { origin: Point::default(), size: size(px(width), px(800.)) };
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        let build = move |window: &mut Window, cx: &mut App| {
            let registry = Registry::default();
            let work = cx.new(|_| Named("work"));
            let workspaces = vec![WorkspaceSpec::new("work", "Work", IconName::Table, work)];
            let mut spec = ShellSpec::new("Panels", registry.clone(), workspaces);
            spec.meters = false;
            spec.layout = files;
            spec.safe = safe;
            spec.panels = vec![
                panel("list", &counted).sides(vec![PaneSide::Left, PaneSide::Right]).open(),
                panel("notes", &counted).sides(vec![PaneSide::Bottom]),
                panel("units", &counted).open().script(),
            ];
            let shell = cx.new(|cx| Shell::new(spec, window, cx));
            registry.bind_keys(None, cx);
            (shell.clone(), (shell, registry))
        };
        kitchen_ui::window::open(options, cx, build, |window, _, (shell, registry), _| (window, shell, registry))
    });
    cx.run_until_parked();
    let (window, shell, registry) = kitchen_ui::window::ready(opening).expect("open the frame");
    frame(cx, window);
    (window, shell, registry, made)
}

fn frame(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
    cx.run_until_parked();
}

fn drawn(cx: &mut TestAppContext, window: AnyWindowHandle, id: &'static str) -> bool {
    frame(cx, window);
    cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
}

fn run(cx: &mut TestAppContext, window: AnyWindowHandle, registry: &Registry, id: &str, args: Value) {
    cx.update_window(window, |_, window, cx| registry.run(id, args, window, cx)).unwrap().unwrap();
    frame(cx, window);
}

/// Lets a changed layout be written.
fn settle(cx: &mut TestAppContext) {
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
}

fn folder(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("kitchen-shell-panels-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn saved(file: &Path) -> Layout {
    Layout::parse(&std::fs::read_to_string(file).unwrap()).unwrap()
}

#[gpui_kit::test]
fn panels_open_move_and_close_around_the_workspace(cx: &mut TestAppContext) {
    let (window, shell, registry, made) = open(cx, LayoutFiles::default(), false, 1280.);
    assert!(drawn(cx, window, "work") && drawn(cx, window, "list") && drawn(cx, window, "units"));
    assert!(!drawn(cx, window, "notes"));
    assert_eq!(made.get(), 2, "a closed panel is not made");

    run(cx, window, &registry, "panel.notes", Value::Null);
    assert!(drawn(cx, window, "notes") && drawn(cx, window, "work"));
    // To the right, beside the other: its tab shows, the other's is one click away
    run(cx, window, &registry, "shell.layout.move", json!({ "panel": "list", "side": "right" }));
    assert!(drawn(cx, window, "list") && !drawn(cx, window, "units"));
    cx.update_window(window, |_, window, cx| window.click("panel-tab-units", cx)).unwrap();
    assert!(drawn(cx, window, "units") && !drawn(cx, window, "list"));
    // Not where it may not be
    let refused = cx.update_window(window, |_, window, cx| {
        registry.run("shell.layout.move", json!({ "panel": "notes", "side": "left" }), window, cx)
    });
    assert!(refused.unwrap().unwrap_err().contains("may not be at the left"));

    cx.update_window(window, |_, window, cx| window.click("panel-close-bottom", cx)).unwrap();
    assert!(!drawn(cx, window, "notes"));
    assert_eq!(cx.update(|cx| shell.read(cx).layout().closed), ["notes"]);
}

#[gpui_kit::test]
fn a_layout_is_kept_in_its_file_and_an_unknown_panel_keeps_its_place(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder("kept");
    let file = dir.join("layout.json");
    std::fs::write(&file, r#"{ "left": { "size": 300, "tabs": ["gone", "list"], "active": "gone" } }"#).unwrap();
    let files = LayoutFiles { user: Some(file.clone()), project: None };
    let (window, _, registry, _) = open(cx, files.clone(), false, 1280.);
    // The panel that is not there: a placeholder under its tab, not an error
    assert!(drawn(cx, window, "panel-tab-gone") && !drawn(cx, window, "list"));
    run(cx, window, &registry, "panel.notes", Value::Null);
    settle(cx);
    let layout = saved(&file);
    assert_eq!((layout.left.tabs, layout.left.size), (vec!["gone".to_string(), "list".into()], 300.));
    assert_eq!(layout.bottom.tabs, ["notes"]);
    let (window, ..) = open(cx, files, false, 1280.);
    assert!(drawn(cx, window, "notes"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn the_built_in_layout_comes_back_by_key_with_scripts_off(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder("restore");
    let file = dir.join("layout.json");
    std::fs::write(&file, r#"{ "right": { "tabs": ["units", "list"] }, "bottom": { "tabs": ["notes"] } }"#).unwrap();
    let files = LayoutFiles { user: Some(file.clone()), project: None };
    let (window, shell, registry, _) = open(cx, files, false, 1280.);
    assert!(drawn(cx, window, "units") && drawn(cx, window, "notes"));

    cx.update_window(window, |_, window, cx| window.press("ctrl-alt-0", cx)).unwrap();
    assert!(drawn(cx, window, "list") && !drawn(cx, window, "notes") && !drawn(cx, window, "units"));
    settle(cx);
    assert!(!saved(&file).scripts);
    assert_eq!(saved(&dir.join("layout.previous.json")).bottom.tabs, ["notes"], "what was replaced is kept");
    assert!(cx.update(|cx| registry.check("panel.units", cx)).is_err());

    // Script panels come back when they are asked for
    run(cx, window, &registry, "shell.layout.scripts", Value::Null);
    assert!(drawn(cx, window, "units"));
    assert!(cx.update(|cx| shell.read(cx).layout().scripts));
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn a_safe_start_shows_the_built_in_layout_and_leaves_the_file(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder("safe");
    let file = dir.join("layout.json");
    let text = r#"{ "bottom": { "tabs": ["notes"] }, "closed": ["list"] }"#;
    std::fs::write(&file, text).unwrap();
    let files = LayoutFiles { user: Some(file.clone()), project: None };
    let (window, _, registry, _) = open(cx, files, true, 1280.);
    assert!(drawn(cx, window, "list") && !drawn(cx, window, "notes") && !drawn(cx, window, "units"));
    run(cx, window, &registry, "panel.notes", Value::Null);
    settle(cx);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
    // Scripts on again: the user's own layout
    run(cx, window, &registry, "shell.layout.scripts", Value::Null);
    settle(cx);
    assert!(drawn(cx, window, "notes") && drawn(cx, window, "units") && !drawn(cx, window, "list"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn a_project_keeps_a_layout_of_its_own(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder("project");
    let user = dir.join("layout.json");
    let project = kitchen_shell::layout::project_file(&dir.join("study"), "panels");
    let files = LayoutFiles { user: Some(user.clone()), project: None };
    let (window, shell, registry, _) = open(cx, files, false, 1280.);
    cx.update(|cx| shell.update(cx, |s, cx| s.set_project_layout(Some(project.clone()), cx)));
    settle(cx);
    run(cx, window, &registry, "shell.layout.project", Value::Null);
    run(cx, window, &registry, "panel.notes", Value::Null);
    settle(cx);
    assert_eq!(saved(&project).bottom.tabs, ["notes"]);
    // Another project: the person's layout, as it was
    cx.update(|cx| shell.update(cx, |s, cx| s.set_project_layout(None, cx)));
    settle(cx);
    assert!(!drawn(cx, window, "notes"));
    cx.update(|cx| shell.update(cx, |s, cx| s.set_project_layout(Some(project), cx)));
    settle(cx);
    assert!(drawn(cx, window, "notes"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn layout_files_come_and_go_while_the_app_runs(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder("files");
    let user = dir.join("layout.json");
    std::fs::write(&user, r#"{ "bottom": { "tabs": ["notes"] } }"#).unwrap();
    let (window, shell, _, _) = open(cx, LayoutFiles::default(), false, 1280.);
    assert!(!drawn(cx, window, "notes"), "the built-in layout");
    let give = |cx: &mut TestAppContext, files: LayoutFiles| {
        cx.update(|cx| shell.update(cx, |s, cx| s.set_layout_files(files, cx)));
        settle(cx);
    };
    give(cx, LayoutFiles { user: Some(user.clone()), project: None });
    assert!(drawn(cx, window, "notes"));
    give(cx, LayoutFiles::default());
    assert!(!drawn(cx, window, "notes") && user.is_file());
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn a_file_that_is_not_a_layout_is_said_and_kept(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let dir = folder("broken");
    let file = dir.join("layout.json");
    std::fs::write(&file, "{ oops").unwrap();
    let files = LayoutFiles { user: Some(file.clone()), project: None };
    let (window, shell, registry, _) = open(cx, files, false, 1280.);
    assert!(cx.update(|cx| shell.read(cx).status().contains("Layout not read")));
    assert!(drawn(cx, window, "list"));
    run(cx, window, &registry, RESTORE, Value::Null);
    settle(cx);
    assert_eq!(std::fs::read_to_string(dir.join("layout.broken.json")).unwrap(), "{ oops");
    assert!(!saved(&file).scripts);
    let _ = std::fs::remove_dir_all(&dir);
}

#[gpui_kit::test]
fn a_narrow_window_shows_every_panel_in_one_card(cx: &mut TestAppContext) {
    let (window, _, _, _) = open(cx, LayoutFiles::default(), false, 700.);
    assert!(drawn(cx, window, "work") && drawn(cx, window, "list") && !drawn(cx, window, "units"));
    cx.update_window(window, |_, window, cx| window.click("panel-tab-units", cx)).unwrap();
    assert!(drawn(cx, window, "units") && !drawn(cx, window, "list"));
}
