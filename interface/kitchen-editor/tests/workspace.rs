//! Headless UI tests of the Code workspace: scripts found with what their headers say, a script
//! run as a command (Python), its errors on their lines, nodes checked against the app's port
//! types.

#[path = "../examples/code_gallery.rs"]
#[allow(dead_code)]
mod gallery;

use std::time::Duration;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, Point, TestAppContext, WindowBounds, WindowOptions, px, size,
};
use kitchen_editor::CodeWorkspace;
use kitchen_shell::{Registry, Shell};
use kitchen_ui::theme::{self, Look, Palette};
use serde_json::{Value, json};

/// Draws a frame and lets the UI settle.
fn frame(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
    cx.run_until_parked();
}

struct Opened {
    shell: Entity<Shell>,
    code: Entity<CodeWorkspace>,
    registry: Registry,
}

/// The Code workspace in the shared frame, in a 1180 × 760 test window.
fn open(cx: &mut TestAppContext) -> (AnyWindowHandle, Opened) {
    // No language servers: what is installed on this machine must not change what the tests see
    // (ty's and ruff's problems would replace a run's error marks)
    use kitchen_services::python_tools::{self, PythonTools};
    python_tools::set_current(PythonTools { ty_server: false, ruff_server: false, ..PythonTools::default() });
    let opening = cx.update(|cx| {
        gpui_kit::init(cx);
        theme::use_look(Look::new(Palette::LIME), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Point::default(),
                size: size(px(1180.), px(760.)),
            })),
            ..Default::default()
        };
        gallery::open(options, cx)
    });
    cx.run_until_parked();
    let (window, shell, code, registry) = kitchen_ui::window::ready(opening).expect("open the window");
    frame(cx, window);
    (window, Opened { shell, code, registry })
}

fn python() -> bool {
    std::process::Command::new("python3").arg("--version").output().is_ok_and(|o| o.status.success())
}

fn wait_done(cx: &mut TestAppContext, window: gpui_kit::AnyWindowHandle, ws: &Entity<CodeWorkspace>) {
    for _ in 0..1000 {
        frame(cx, window);
        if !cx.update(|cx| ws.read(cx).is_running()) {
            return;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    panic!("the script did not finish");
}

#[gpui_kit::test]
fn scripts_become_commands_and_nodes(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (window, g) = open(cx);
    cx.update(|cx| g.shell.update(cx, |s, cx| assert!(s.set_workspace("code", cx))));
    frame(cx, window);
    let ws = g.code.clone();
    let names: Vec<String> = cx.update(|cx| ws.read(cx).scripts().iter().map(|s| s.name()).collect());
    assert_eq!(names, vec!["broken", "count_cells", "explore", "spikes"]);

    // Nodes: the image one is a node; the signal one names types this app does not have
    let (nodes, bad) = cx.update(|cx| ws.read(cx).nodes());
    assert_eq!(nodes.len(), 1);
    assert_eq!(
        (nodes[0].id.as_str(), nodes[0].inputs.len(), nodes[0].outputs[0].ty.as_str()),
        ("script.count_cells", 2, "table")
    );
    assert_eq!(bad.len(), 1);
    assert!(bad[0].contains("signal") && bad[0].contains("image, mask, labels, table"), "{}", bad[0]);

    // Command scripts are in the registry, with their schema, in the search
    let c = g.registry.get("script.count_cells").expect("registered");
    assert_eq!(c.args.as_ref().unwrap()["properties"]["min_area"]["type"], "number");
    assert!(g.registry.get("script.spikes").is_none(), "not a command");

    if !python() {
        eprintln!("python3 not found: running scripts is not tested");
        return;
    }
    // Run as a command, with arguments; the context is what the app says is shown
    let r = cx
        .update_window(window, |_, window, cx| {
            g.registry.run("script.count_cells", json!({"min_area": 50}), window, cx)
        })
        .unwrap();
    assert_eq!(r, Ok(json!({"started": "script.count_cells"})));
    wait_done(cx, window, &ws);
    let out = cx.update(|cx| ws.read(cx).output().cloned()).expect("output");
    assert!(out.ok, "{out:?}");
    assert_eq!(out.result, Some(json!({"image": "slide-01.ome.zarr", "cells": 2539})));
    assert!(out.stdout.contains("min area 50"));

    // The broken one: its error on its line in the editor
    let broken = cx.update(|cx| ws.read(cx).scripts().iter().position(|s| s.name() == "broken")).unwrap();
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.select(broken, window, cx))).unwrap();
    cx.update_window(window, |_, window, cx| window.click("code-run", cx)).unwrap();
    wait_done(cx, window, &ws);
    let out = cx.update(|cx| ws.read(cx).output().cloned()).unwrap();
    assert!(!out.ok);
    assert_eq!(out.errors, vec![(5, "ZeroDivisionError: division by zero".to_string())]);
    let marked = cx.update(|cx| ws.read(cx).editor().unwrap().read(cx).error_list().to_vec());
    assert_eq!(marked, out.errors);

    // A new script from the template runs too, and registers its command once saved
    cx.update_window(window, |_, window, cx| {
        ws.update(cx, |w, cx| w.new_script(kitchen_ui::widgets::CodeLanguage::Python, window, cx))
    })
    .unwrap()
    .unwrap();
    frame(cx, window);
    assert!(g.registry.get("script.script_1").is_some());
    cx.update(|cx| ws.update(cx, |w, cx| w.run_selected(Value::Null, cx))).unwrap();
    wait_done(cx, window, &ws);
    assert_eq!(cx.update(|cx| ws.read(cx).output().and_then(|o| o.result.clone())), Some(json!({"ok": true})));

    // Opening another script removes the new one nobody wrote in
    let new = cx.update(|cx| ws.read(cx).selected().map(|s| s.path.clone())).unwrap();
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.select(broken, window, cx))).unwrap();
    frame(cx, window);
    assert!(!new.exists(), "{} is still there", new.display());
    assert!(cx.update(|cx| ws.read(cx).selected().is_some_and(|s| s.name() == "broken")));
    // The gallery's folder for this opening (each opening has its own)
    if let Some(folder) = new.parent() {
        let _ = std::fs::remove_dir_all(folder);
    }
}

#[gpui_kit::test]
fn a_document_is_shown_view_only_and_the_script_keeps_its_edits(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (window, g) = open(cx);
    cx.update(|cx| g.shell.update(cx, |s, cx| assert!(s.set_workspace("code", cx))));
    let ws = g.code.clone();
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.select(0, window, cx))).unwrap();
    frame(cx, window);
    let editor = cx.update(|cx| ws.read(cx).editor().unwrap());
    cx.update_window(window, |_, window, cx| editor.update(cx, |e, cx| e.set_text("# edited", window, cx))).unwrap();
    frame(cx, window);

    cx.update(|cx| {
        ws.update(cx, |w, cx| {
            assert!(!w.open_document("pipeline.json", cx));
            w.set_document("pipeline.json", "{}", cx);
            assert!(w.open_document("pipeline.json", cx));
        })
    });
    frame(cx, window);
    cx.update(|cx| {
        ws.update(cx, |w, cx| {
            assert!(w.save(cx).unwrap_err().contains("view only"));
            assert!(w.run_selected(json!(null), cx).unwrap_err().contains("view only"));
            w.set_document("pipeline.json", r#"{"steps": 1}"#, cx);
        })
    });
    frame(cx, window);
    cx.update(|cx| assert_eq!(ws.read(cx).document(), Some(("pipeline.json", r#"{"steps": 1}"#))));

    // Back to the script: the same editor, its text as it was left
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.select(0, window, cx))).unwrap();
    frame(cx, window);
    cx.update(|cx| {
        assert!(ws.read(cx).document().is_none());
        assert_eq!(ws.read(cx).editor(), Some(editor.clone()));
        assert_eq!(editor.read(cx).text(cx), "# edited");
    });
}

#[gpui_kit::test]
fn a_cell_document_runs_its_cells_in_the_console(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let (window, g) = open(cx);
    cx.update(|cx| g.shell.update(cx, |s, cx| assert!(s.set_workspace("code", cx))));
    frame(cx, window);
    let ws = g.code.clone();
    let at = |name: &str, cx: &mut TestAppContext| {
        cx.update(|cx| ws.read(cx).scripts().iter().position(|s| s.name() == name)).unwrap()
    };
    // A Rust script first: the cells must take explore.py's language, not the last script's
    let spikes = at("spikes", cx);
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.select(spikes, window, cx))).unwrap();
    frame(cx, window);
    let explore = at("explore", cx);
    let names: Vec<String> = cx.update(|cx| ws.read(cx).scripts().iter().map(|s| s.name()).collect());
    assert_eq!(names[explore], "explore", "{names:?}");
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.select(explore, window, cx))).unwrap();
    frame(cx, window);
    let open = cx.update(|cx| ws.read(cx).selected().map(|s| (s.name(), s.language)));
    assert!(cx.update(|cx| ws.read(cx).has_cells()), "{open:?}");
    let console = cx.update(|cx| ws.read(cx).console()).expect("the gallery has a Console");
    let settle = |cx: &mut TestAppContext| {
        for _ in 0..1000 {
            frame(cx, window);
            if !cx.update(|cx| console.read(cx).is_busy()) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    };
    // The caret is on line 1, above the first mark: Run cell runs the first cell, once
    cx.update_window(window, |_, window, cx| window.click("code-run-cell", cx)).unwrap();
    settle(cx);
    assert_eq!(cx.update(|cx| console.read(cx).outputs()).len(), 1);
    // The bar offers the cells' runs
    cx.update_window(window, |_, window, cx| window.click("code-run-all", cx)).unwrap();
    settle(cx);
    let outputs = cx.update(|cx| console.read(cx).outputs());
    assert_eq!(outputs.len(), 3, "{outputs:?}");
    assert_eq!(outputs[0].0, "explore.py · cell 1");
    assert_eq!(outputs[1].0, "explore.py · cell 1");
    assert!(outputs[1].1.contains('3'), "{outputs:?}");
    assert_eq!(outputs[2].0, "explore.py · cell 2");
    assert!(outputs[2].1.contains("93.2"), "{outputs:?}");
    // Run Above on the second mark (line 5) runs the first cell only
    let editor = cx.update(|cx| ws.read(cx).editor()).unwrap();
    cx.update(|cx| {
        editor.update(cx, |_, cx| {
            cx.emit(kitchen_ui::widgets::CellRun { line: 5, what: kitchen_ui::widgets::CellRunKind::Above })
        })
    });
    settle(cx);
    let outputs = cx.update(|cx| console.read(cx).outputs());
    assert_eq!(outputs.len(), 4, "{outputs:?}");
    assert_eq!(outputs[3].0, "explore.py · cell 1");
}

#[gpui_kit::test]
fn the_status_bar_and_the_view_menu_drive_the_docks(cx: &mut TestAppContext) {
    let (window, g) = open(cx);
    cx.update(|cx| g.shell.update(cx, |s, cx| assert!(s.set_workspace("code", cx))));
    frame(cx, window);
    let shows = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.try_find(id).is_some()).unwrap()
    };
    // The status bar has the workspace's items; the View menu's commands exist
    assert!(shows("code-status-problems", cx));
    assert!(shows("code-scripts-refresh", cx));
    cx.update_window(window, |_, window, cx| window.click("code-status-scripts", cx)).unwrap();
    frame(cx, window);
    assert!(!shows("code-scripts-refresh", cx), "Scripts hides from the status bar");
    // View › Toggle Scripts (Ctrl+B) brings it back
    let r = g.registry.clone();
    cx.update_window(window, |_, window, cx| r.run("code.toggle_scripts", Value::Null, window, cx)).unwrap().unwrap();
    frame(cx, window);
    assert!(shows("code-scripts-refresh", cx));
    // Show Console opens the bottom dock with the Console
    cx.update_window(window, |_, window, cx| r.run("code.toggle_bottom", Value::Null, window, cx)).unwrap().unwrap();
    frame(cx, window);
    assert!(!shows("console-run", cx), "the bottom dock closed");
    frame(cx, window);
    cx.update_window(window, |_, window, cx| r.run("code.show_console", Value::Null, window, cx)).unwrap().unwrap();
    frame(cx, window);
    assert!(shows("console-run", cx), "Show Console opens it");
}

#[gpui_kit::test]
fn each_script_opens_in_its_own_tab_and_keeps_its_edits(cx: &mut TestAppContext) {
    let (window, g) = open(cx);
    cx.update(|cx| g.shell.update(cx, |s, cx| assert!(s.set_workspace("code", cx))));
    frame(cx, window);
    let ws = g.code.clone();
    let at = |name: &str, cx: &mut TestAppContext| {
        cx.update(|cx| ws.read(cx).scripts().iter().position(|s| s.name() == name)).unwrap()
    };
    let select = |i: usize, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.select(i, window, cx))).unwrap();
        frame(cx, window);
    };
    let tabs = |cx: &mut TestAppContext| cx.update(|cx| ws.read(cx).open_tabs().len());
    // Each script opened gets its own tab, kept until it is closed
    select(at("broken", cx), cx);
    let before = tabs(cx);
    select(at("spikes", cx), cx);
    assert_eq!(tabs(cx), before + 1, "a new tab");
    let editor = cx.update(|cx| ws.read(cx).editor()).unwrap();
    cx.update_window(window, |_, window, cx| {
        editor.update(cx, |e, cx| {
            e.set_text("// edited\n", window, cx);
            cx.emit(kitchen_ui::widgets::CodeChanged("// edited\n".into()));
        })
    })
    .unwrap();
    frame(cx, window);
    select(at("explore", cx), cx);
    assert_eq!(tabs(cx), before + 2);
    select(at("broken", cx), cx);
    assert_eq!(tabs(cx), before + 2, "a script with a tab shows it");
    // × closes a tab; the unsaved one has ● instead
    cx.update_window(window, |_, window, cx| window.click("code-tab-close-explore.py", cx)).unwrap();
    frame(cx, window);
    frame(cx, window);
    assert_eq!(tabs(cx), before + 1, "× closed it");
    assert!(cx.update_window(window, |_, window, _| window.try_find("code-tab-close-spikes.rs").is_none()).unwrap());
    // Back on the edited tab: its edits and its unsaved state are as they were left
    select(at("spikes", cx), cx);
    let text = cx.update(|cx| ws.read(cx).editor().map(|e| e.read(cx).text(cx))).unwrap();
    assert_eq!(text, "// edited\n");
    assert!(cx.update(|cx| ws.read(cx).is_dirty()));
}

#[gpui_kit::test]
fn line_commands_edit_the_script_and_the_go_bar_jumps(cx: &mut TestAppContext) {
    let (window, g) = open(cx);
    cx.update(|cx| g.shell.update(cx, |s, cx| assert!(s.set_workspace("code", cx))));
    frame(cx, window);
    let ws = g.code.clone();
    let i = cx.update(|cx| ws.read(cx).scripts().iter().position(|s| s.name() == "explore")).unwrap();
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.select(i, window, cx))).unwrap();
    frame(cx, window);
    let editor = cx.update(|cx| ws.read(cx).editor()).unwrap();
    cx.update_window(window, |_, window, cx| {
        editor.update(cx, |e, cx| e.set_text("a = 1\nb = 2\n", window, cx));
        editor.update(cx, |e, cx| e.go_to_line(1, window, cx));
    })
    .unwrap();
    let r = g.registry.clone();
    let run = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| r.run(id, Value::Null, window, cx)).unwrap().unwrap();
        frame(cx, window);
    };
    let text = |cx: &mut TestAppContext| cx.update(|cx| editor.read(cx).text(cx));
    run("code.toggle_comment", cx);
    assert_eq!(text(cx), "# a = 1\nb = 2\n");
    run("code.toggle_comment", cx);
    assert_eq!(text(cx), "a = 1\nb = 2\n");
    run("code.move_lines_down", cx);
    assert_eq!(text(cx), "b = 2\na = 1\n");
    assert_eq!(cx.update(|cx| editor.read(cx).cursor_line(cx)), 1, "the caret moves with its line");
    run("code.duplicate_lines", cx);
    assert_eq!(text(cx), "b = 2\na = 1\na = 1\n");
    // Go to Symbol opens the bar, with the script's names as rows
    cx.update_window(window, |_, window, cx| {
        editor.update(cx, |e, cx| e.set_text("def main():\n    pass\n", window, cx))
    })
    .unwrap();
    run("code.go_to_symbol", cx);
    assert!(cx.update(|cx| ws.read(cx).go_bar_open()));
    cx.simulate_keystrokes(window.into(), "enter");
    frame(cx, window);
    assert!(!cx.update(|cx| ws.read(cx).go_bar_open()), "a pick closes it");
}

#[gpui_kit::test]
fn problems_are_grouped_by_file_and_a_click_opens_it(cx: &mut TestAppContext) {
    let (window, g) = open(cx);
    cx.update(|cx| g.shell.update(cx, |s, cx| assert!(s.set_workspace("code", cx))));
    frame(cx, window);
    let ws = g.code.clone();
    let select = |name: &str, cx: &mut TestAppContext| {
        let i = cx.update(|cx| ws.read(cx).scripts().iter().position(|s| s.name() == name)).unwrap();
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.select(i, window, cx))).unwrap();
        frame(cx, window);
    };
    // broken gets an edit (its tab is kept) and a problem, then another script opens
    select("broken", cx);
    let editor = cx.update(|cx| ws.read(cx).editor()).unwrap();
    cx.update_window(window, |_, _, cx| {
        editor.update(cx, |e, cx| cx.emit(kitchen_ui::widgets::CodeChanged(e.text(cx))))
    })
    .unwrap();
    frame(cx, window);
    cx.update(|cx| editor.update(cx, |e, cx| e.set_errors(vec![(4, "division by zero".into())], cx)));
    frame(cx, window);
    select("explore", cx);
    assert_eq!(cx.update(|cx| ws.read(cx).problem_counts(cx)), vec![("broken".to_string(), 1)]);
    let broken = cx.update(|cx| ws.read(cx).scripts().iter().find(|s| s.name() == "broken").unwrap().path.clone());
    cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.open_problem(&broken, 4, window, cx))).unwrap();
    frame(cx, window);
    let now = cx.update(|cx| ws.read(cx).selected().map(|s| s.name().to_string()));
    assert_eq!(now.as_deref(), Some("broken"), "a click opens the file");
    assert_eq!(cx.update(|cx| ws.read(cx).editor().unwrap().read(cx).cursor_line(cx)), 3, "at the line");
}

#[gpui_kit::test]
fn ctrl_backtick_toggles_the_console_and_scripts_split_side_by_side(cx: &mut TestAppContext) {
    let (window, g) = open(cx);
    cx.update(|cx| g.shell.update(cx, |s, cx| assert!(s.set_workspace("code", cx))));
    frame(cx, window);
    let (ws, r) = (g.code.clone(), g.registry.clone());
    let run = |id: &'static str, cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, cx| r.run(id, Value::Null, window, cx)).unwrap().unwrap();
        frame(cx, window);
        frame(cx, window);
    };
    let console = |cx: &mut TestAppContext| {
        cx.update_window(window, |_, window, _| window.try_find("console-run").is_some()).unwrap()
    };
    // The Console shows at start: Ctrl+` hides its dock, again shows it
    assert!(console(cx));
    run("code.show_console", cx);
    assert!(!console(cx), "hidden");
    run("code.show_console", cx);
    assert!(console(cx), "shown again");
    // Two scripts in tabs, then Split Right: two groups side by side
    let at = |name: &str, cx: &mut TestAppContext| {
        cx.update(|cx| ws.read(cx).scripts().iter().position(|s| s.name() == name)).unwrap()
    };
    for name in ["broken", "spikes"] {
        let i = at(name, cx);
        cx.update_window(window, |_, window, cx| ws.update(cx, |w, cx| w.select(i, window, cx))).unwrap();
        frame(cx, window);
    }
    assert_eq!(cx.update(|cx| ws.read(cx).editor_groups(cx)), 1);
    run("code.split_right", cx);
    assert_eq!(cx.update(|cx| ws.read(cx).editor_groups(cx)), 2);
}
