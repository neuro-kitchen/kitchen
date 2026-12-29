//! Headless UI tests of the Pipeline workspace on the dsp-kitchen-shaped fixture (the gallery's
//! window): parameter rows on the cards stepped by a drag, the Layers and Recipes pane, presets,
//! the host's own parameter editor, op help, data flowing into a running node, the tool bar's dock,
//! the narrow-window rule and shown vs written outputs.

#[path = "../examples/pipeline_gallery.rs"]
#[allow(dead_code)]
mod gallery;

use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, Point, TestAppContext, WindowBounds, WindowOptions, px, size,
};
use kitchen_contract::ParamValue;
use kitchen_pipeline::{
    CardStyle, ItemId, NodeState, OutputKind, PaneTab, PipelineHost, PipelineWorkspace, ToolbarDock,
};
use kitchen_shell::Shell;
use kitchen_ui::theme::{self, Look, Palette};

fn frame(cx: &mut TestAppContext, window: AnyWindowHandle) {
    cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
    cx.run_until_parked();
}

fn open(cx: &mut TestAppContext, width: f32) -> (AnyWindowHandle, Entity<Shell>, Entity<PipelineWorkspace>) {
    let opening = cx.update(|cx| {
        gpui_kit::init(cx);
        theme::use_look(Look::new(Palette::LIME), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: Point::default(),
                size: size(px(width), px(800.)),
            })),
            ..Default::default()
        };
        gallery::open(options, cx)
    });
    cx.run_until_parked();
    let (window, shell, ws, _, _) = kitchen_ui::window::ready(opening).expect("open the window");
    frame(cx, window);
    cx.update(|cx| shell.update(cx, |s, cx| assert!(s.set_workspace("pipeline", cx))));
    frame(cx, window);
    frame(cx, window);
    (window, shell, ws)
}

fn param(cx: &mut TestAppContext, ws: &Entity<PipelineWorkspace>, node: &str, name: &str) -> Option<ParamValue> {
    cx.update(|cx| ws.read(cx).doc().read(cx).pipeline().nodes[node].params.get(name).cloned())
}

#[gpui_kit::test]
fn cards_list_parameters_and_a_step_changes_one(cx: &mut TestAppContext) {
    let (window, _, ws) = open(cx, 1280.);
    let canvas = cx.update(|cx| ws.read(cx).canvas().clone());
    assert_eq!(cx.update(|cx| canvas.read(cx).style()), CardStyle::Params);
    // At 1:1 around the band-pass, where its rows are controls
    cx.update(|cx| {
        canvas.update(cx, |c, cx| {
            c.zoom_to(1.0, cx);
            c.reveal(&ItemId::Node("bandpass".into()), cx);
        })
    });
    frame(cx, window);
    // The band-pass card shows its rows (five parameters: four rows and "+1 more")
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("pipeline-params-bandpass").is_some(), "the band-pass card lists its parameters");
        assert!(window.try_find("pipeline-params-more-bandpass").is_some(), "and counts the rest");
    })
    .unwrap();
    // A drag step on its low cutoff: 300 Hz → 400 Hz (a hundredth of 0–20 000 Hz, on its multiples)
    cx.update(|cx| canvas.update(cx, |c, cx| c.step_param("bandpass", "low", 1.0, cx)));
    assert_eq!(param(cx, &ws, "bandpass", "low"), Some(ParamValue::Number(400.0)));
    cx.update(|cx| canvas.update(cx, |c, cx| c.step_param("bandpass", "order", -1.0, cx)));
    assert_eq!(param(cx, &ws, "bandpass", "order"), Some(ParamValue::Integer(4)));
    // One undo step per step
    let doc = cx.update(|cx| ws.read(cx).doc().clone());
    cx.update(|cx| doc.update(cx, |d, cx| d.undo(cx)));
    assert_eq!(param(cx, &ws, "bandpass", "order"), None);
}

#[gpui_kit::test]
fn the_inspector_offers_presets_the_hosts_editor_and_help(cx: &mut TestAppContext) {
    let (window, _, ws) = open(cx, 1280.);
    let canvas = cx.update(|cx| ws.read(cx).canvas().clone());
    cx.update(|cx| canvas.update(cx, |c, cx| c.select([ItemId::Node("bandpass".into())], cx)));
    frame(cx, window);
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("pipeline-preset").is_some(), "presets of the band-pass");
        assert!(window.try_find("pipeline-op-link-0").is_some(), "its docs link");
        assert!(window.try_find("pipeline-op-link-2").is_some(), "its kernel link");
    })
    .unwrap();
    cx.update(|cx| canvas.update(cx, |c, cx| c.select([ItemId::Node("remap".into())], cx)));
    // The fixture has no remap node: add one and select it
    cx.update(|cx| canvas.update(cx, |c, cx| c.add_op("dspk:remap", Some((0., 300.)), cx)));
    frame(cx, window);
    let remap = cx.update(|cx| canvas.read(cx).single().cloned()).expect("the new node is selected");
    cx.update_window(window, |_, window, _| {
        assert!(
            window.try_find(gpui_kit::SharedString::from(format!("channel-table-{}", remap.name()))).is_some(),
            "the host's channel table edits `channels`"
        );
    })
    .unwrap();
}

#[gpui_kit::test]
fn layers_recipes_and_outputs(cx: &mut TestAppContext) {
    let (window, _, ws) = open(cx, 1280.);
    let pane = cx.update(|cx| ws.read(cx).pane().clone());
    cx.update_window(window, |_, window, _| {
        assert!(window.try_find("pipeline-layer-source.recording").is_some());
        assert!(window.try_find("pipeline-layer-node.crossings").is_some());
        assert!(window.try_find("pipeline-layer-output.view:traces").is_some());
    })
    .unwrap();
    // A click on a layer selects its item
    cx.update_window(window, |_, window, cx| window.click("pipeline-layer-node.notch", cx)).unwrap();
    frame(cx, window);
    let canvas = cx.update(|cx| ws.read(cx).canvas().clone());
    assert_eq!(cx.update(|cx| canvas.read(cx).single().cloned()), Some(ItemId::Node("notch".into())));
    // Recipes: Apply adds the recipe's op after the selection
    cx.update(|cx| pane.update(cx, |p, cx| p.show(PaneTab::Recipes, cx)));
    frame(cx, window);
    let before = cx.update(|cx| ws.read(cx).doc().read(cx).pipeline().nodes.len());
    cx.update_window(window, |_, window, cx| window.click("pipeline-recipe-apply-0", cx)).unwrap();
    frame(cx, window);
    let after = cx.update(|cx| ws.read(cx).doc().read(cx).pipeline().nodes.clone());
    assert_eq!(after.len(), before + 1);
    assert!(after.values().any(|n| n.op == "recipe:spikes"));
    // Shown and written outputs
    let host = gallery::DspkLike::default();
    assert_eq!(host.output_kind("view:traces"), OutputKind::Shown);
    assert_eq!(host.output_kind("spikes"), OutputKind::Written);
}

#[gpui_kit::test]
fn a_run_marks_the_running_node_and_the_toolbar_docks(cx: &mut TestAppContext) {
    let (window, _, ws) = open(cx, 1280.);
    let doc = cx.update(|cx| ws.read(cx).doc().clone());
    cx.update_window(window, |_, window, cx| doc.update(cx, |d, cx| d.run(window, cx))).unwrap();
    frame(cx, window);
    let running = cx.update(|cx| doc.read(cx).state("bandpass").cloned());
    assert!(matches!(running, Some(NodeState::Running(_))), "{running:?}");
    frame(cx, window);
    for dock in ToolbarDock::ALL {
        cx.update(|cx| ws.update(cx, |w, cx| w.set_toolbar_dock(dock, cx)));
        frame(cx, window);
        cx.update_window(window, |_, window, _| assert!(window.try_find("pipeline-toolbar-pill").is_some())).unwrap();
    }
    assert_eq!(cx.update(|cx| ws.read(cx).toolbar_dock()), ToolbarDock::Right);
}

#[gpui_kit::test]
fn the_hosts_action_note_log_and_a_refused_step_show(cx: &mut TestAppContext) {
    let (window, _, ws) = open(cx, 1280.);
    let doc = cx.update(|cx| ws.read(cx).doc().clone());
    // A step the devices refuse, and one running live
    cx.update(|cx| {
        doc.update(cx, |d, cx| {
            d.set_state("notch", NodeState::Refused("CMR needs every channel".into()), cx);
            d.set_state("bandpass", NodeState::Live("0.9 ms per block".into()), cx);
            d.host_changed(cx);
        })
    });
    frame(cx, window);
    assert_eq!(NodeState::Live("0.9 ms per block".into()).word(), "0.9 ms per block");
    assert_eq!(NodeState::Refused("x".into()).word(), "refused");
    // The host's button in the tool bar reaches the host with the pipeline
    cx.update_window(window, |_, window, cx| window.click("pipeline-tool-host-send", cx)).unwrap();
    frame(cx, window);
    assert_eq!(gallery::SENT.load(std::sync::atomic::Ordering::SeqCst), 1, "Send to devices reached the host");
    let (note, log) = cx.update(|cx| {
        let host = doc.read(cx).host().clone();
        (host.note(cx), host.log(cx))
    });
    assert_eq!(note, Some(("1 change not sent".into(), true)));
    assert_eq!(log.len(), 2);
}

#[gpui_kit::test]
fn a_narrow_window_floats_the_panes(cx: &mut TestAppContext) {
    let (window, _, ws) = open(cx, 700.);
    frame(cx, window);
    assert!(cx.update(|cx| ws.read(cx).narrow()), "700 px is narrow");
    let (_, _, wide) = open(cx, 1280.);
    assert!(!cx.update(|cx| wide.read(cx).narrow()));
    let _ = window;
}

/// An app that keeps the undo history (dsp-kitchen's session): the document records no steps of
/// its own, and its undo and redo go to the app.
mod history {
    use std::cell::Cell;
    use std::rc::Rc;
    use std::sync::Arc;

    use gpui_kit::{App, AppContext as _, TestAppContext, WeakEntity, Window};
    use kitchen_contract::{Catalog, Pipeline, Type};
    use kitchen_pipeline::{PipelineDoc, PipelineHost};

    struct Host {
        undos: Rc<Cell<i32>>,
    }

    impl PipelineHost for Host {
        fn catalog(&self, _: &App) -> Arc<Catalog> {
            Arc::new(Catalog::new([Type::new("signal")]))
        }

        fn run(&self, _: Pipeline, _: WeakEntity<PipelineDoc>, _: &mut Window, _: &mut App) {}

        fn owns_history(&self) -> bool {
            true
        }

        fn undo(&self, _: &mut App) {
            self.undos.set(self.undos.get() + 1);
        }

        fn redo(&self, _: &mut App) {
            self.undos.set(self.undos.get() - 1);
        }
    }

    #[gpui_kit::test]
    fn an_app_that_keeps_the_history_gets_undo_and_redo(cx: &mut TestAppContext) {
        let undos = Rc::new(Cell::new(0));
        let host = Rc::new(Host { undos: undos.clone() });
        let doc = cx.new(|cx| PipelineDoc::new(host, Pipeline::new("test"), cx));
        let mut with_source = Pipeline::new("test");
        with_source.sources.insert("s".into(), Type::new("signal"));
        cx.update(|cx| doc.update(cx, |d, cx| d.replace(with_source.clone(), cx)));

        // Undo goes to the app, and the document stays as it is until the app hands it back
        assert!(cx.update(|cx| doc.update(cx, |d, cx| d.undo(cx))));
        cx.run_until_parked();
        assert_eq!(undos.get(), 1);
        assert_eq!(cx.update(|cx| doc.read(cx).pipeline().clone()), with_source);
        assert!(cx.update(|cx| doc.update(cx, |d, cx| d.redo(cx))));
        cx.run_until_parked();
        assert_eq!(undos.get(), 0);
    }
}

/// A preset's long name ends in "…" inside its row: the dropdown never spills over its label or
/// out of the inspector (the current preset here).
#[gpui_kit::test]
fn a_long_preset_name_stays_inside_its_row(cx: &mut TestAppContext) {
    let (window, _, ws) = open(cx, 1280.);
    let canvas = cx.update(|cx| ws.read(cx).canvas().clone());
    cx.update(|cx| canvas.update(cx, |c, cx| c.select([ItemId::Node("bandpass".into())], cx)));
    let doc = cx.update(|cx| ws.read(cx).doc().clone());
    // The long preset's values: it is the one the menu shows
    cx.update(|cx| {
        doc.update(cx, |d, cx| {
            d.edit(cx, |g, _| {
                g.set_param("bandpass", "low", Some(ParamValue::Number(250.0)));
                g.set_param("bandpass", "high", Some(ParamValue::Number(7500.0)));
                Ok(())
            })
        })
    });
    frame(cx, window);
    frame(cx, window);
    cx.update_window(window, |_, window, _| {
        let preset = window.find("pipeline-preset").bounds();
        let docs = window.find("pipeline-op-link-0").bounds();
        let width = window.viewport_size().width;
        assert!(preset.right() <= width, "inside the window: {preset:?}");
        // The inspector's content starts where its Docs link does; the label column comes first
        assert!(preset.left() > docs.left(), "the dropdown leaves its label alone: {preset:?} vs {docs:?}");
        // Narrower than its text: cut to "…", its arrow inside the inspector
        let inspector = window.viewport_size().width - docs.left();
        assert!(preset.size.width < inspector, "the dropdown fits the inspector: {preset:?}");
    })
    .unwrap();
}
