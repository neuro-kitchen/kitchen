//! The Code workspace on its own: a folder with a few scripts, the workspace over it in the shared
//! frame, its commands in the registry. `cargo run -p kitchen-editor --example code-gallery`; the
//! tests open the same window.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

use gpui_kit::assets::IconName;
use gpui_kit::{AnyWindowHandle, App, AppContext as _, Entity, Window, WindowOptions};
use std::rc::Rc;
use std::sync::Arc;

use kitchen_dataframe::{ColumnData, Table};
use kitchen_editor::{CodeEvent, CodeWorkspace, ConsoleView, TablesHost};
use kitchen_shell::{Registry, Shell, ShellSpec, WorkspaceSpec};
use serde_json::json;

pub const COUNT: &str = r#"# kitchen: command = Count cells
# kitchen: hint = Counts the cells of the shown image above a minimum area
# kitchen: args = {"type": "object", "properties": {"min_area": {"type": "number", "description": "Smallest cell in µm²"}}}
# kitchen: node = in image:image, mask:mask; out counts:table
import json, sys

input = json.load(sys.stdin)
args = input.get("args") or {}
min_area = args.get("min_area", 20)
print(f"Counting on {input['context']['image']} (min area {min_area})")
print(json.dumps({"image": input["context"]["image"], "cells": 2712 if min_area <= 20 else 2539}))
"#;

/// A cell document: each `# %%` starts a cell; ▶, Ctrl+Enter or Shift+Enter runs one in the Console.
pub const EXPLORE: &str = r#"# A cell document: Ctrl+Enter runs a cell, Shift+Enter runs it and moves on
# %% Areas
areas = [52.0, 87.5, 140.2]
len(areas)

# %% Mean area
sum(areas) / len(areas)
"#;

pub const BROKEN: &str = r#"# kitchen: command = Broken script
import json, sys

def main():
    return 1 / 0

main()
"#;

pub const SIGNAL: &str = r#"// kitchen: node = in trace:signal; out spikes:events
// A node of another app's types: listed with the reason
fn main() {}
"#;

/// Writes the demo scripts into `dir`.
pub fn write(dir: &Path) {
    std::fs::create_dir_all(dir).unwrap();
    for (name, text) in
        [("count_cells.py", COUNT), ("broken.py", BROKEN), ("spikes.rs", SIGNAL), ("explore.py", EXPLORE)]
    {
        std::fs::write(dir.join(name), text).unwrap();
    }
}

/// A new folder for the demo scripts, one per call (tests open the gallery side by side in one
/// process, and one rewriting the scripts while another reads them emptied the other's file).
pub fn dir() -> PathBuf {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed);
    std::env::temp_dir().join(format!("kitchen-editor-scripts-{}-{n}", std::process::id()))
}

/// The Code workspace over the demo scripts, its commands registered (and kept in step).
pub fn workspace(registry: &Registry, window: &mut Window, cx: &mut App) -> Entity<CodeWorkspace> {
    let dir = dir();
    write(&dir);
    let types = ["image", "mask", "labels", "table"].map(String::from).to_vec();
    let ws = cx.new(|cx| {
        CodeWorkspace::new(dir.clone(), types, |_| json!({"image": "slide-01.ome.zarr", "selection": null}), window, cx)
    });
    let console = console(&dir, window, cx);
    ws.update(cx, |w, _| w.set_console(console));
    let r = registry.clone();
    let weak = ws.downgrade();
    ws.update(cx, |w, _| w.register(&r, weak.clone()));
    let r = registry.clone();
    cx.subscribe(&ws, move |ws, e: &CodeEvent, cx| {
        if matches!(e, CodeEvent::ScriptsChanged) {
            let weak = ws.downgrade();
            ws.update(cx, |w, _| w.register(&r, weak));
        }
    })
    .detach();
    ws
}

/// A Console over one demo table, `cells` (Variables lists it and what Python makes).
fn console(dir: &Path, window: &mut Window, cx: &mut App) -> Entity<ConsoleView> {
    let cells = Arc::new(
        Table::from_columns(vec![
            ("area", ColumnData::OptF64(vec![Some(52.0), Some(87.5), None, Some(140.2)])),
            ("class", ColumnData::Text(vec!["neuron".into(), "glia".into(), "neuron".into(), "glia".into()])),
        ])
        .expect("the demo table"),
    );
    let variables = dir.join(".variables");
    let host = Rc::new(TablesHost {
        dir: Rc::new(move |_| variables.clone()),
        tables: Rc::new(move |_| vec![("cells".to_string(), cells.clone(), "1".to_string())]),
        open: Rc::new(|_, _| {}),
        sent: Rc::new(|_, _| {}),
    });
    let (folder, dir) = (dir.to_path_buf(), dir.to_path_buf());
    cx.new(|cx| ConsoleView::new(host, folder, dir, window, cx))
}

/// The workspace in the shared frame, in a window: the shell, the workspace, the registry.
#[allow(clippy::type_complexity)]
pub fn open(
    options: WindowOptions,
    cx: &mut App,
) -> gpui_kit::Task<gpui_kit::Result<(AnyWindowHandle, Entity<Shell>, Entity<CodeWorkspace>, Registry)>> {
    let registry = Registry::new(Vec::new());
    let r = registry.clone();
    let build = move |window: &mut gpui_kit::Window, cx: &mut App| {
        let registry = r;
        let code = workspace(&registry, window, cx);
        let spec = ShellSpec::new(
            "Code",
            registry.clone(),
            vec![
                WorkspaceSpec::new("code", "Code", IconName::SquareTerminal, code.clone())
                    .hint("Scripts as commands and pipeline steps")
                    .view_menu(CodeWorkspace::view_menu())
                    .status(CodeWorkspace::status_items(code.downgrade())),
            ],
        );
        CodeWorkspace::register_view(&registry, code.downgrade());
        let shell = cx.new(|cx| Shell::new(spec, window, cx));
        // The status bar follows the workspace (its caret, its problems)
        let s = shell.downgrade();
        cx.observe(&code, move |_, cx| {
            let _ = s.update(cx, |_, cx| cx.notify());
        })
        .detach();
        (shell, code)
    };
    kitchen_ui::window::open(options, cx, build, move |window, shell, code, _| (window, shell, code, registry))
}

fn main() {
    use gpui_kit::{Bounds, TitlebarOptions, WindowBounds, px, size};
    use kitchen_ui::icons::AppAssets;
    use kitchen_ui::theme::{self, Look, Palette};

    let light = std::env::args().any(|a| a == "--light");
    gpui_kit::application().with_assets(AppAssets::new().all_icons()).run(move |cx| {
        gpui_kit::init(cx);
        theme::use_look(Look::new(Palette::LIME).with_dark(!light), cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions { title: Some("kitchen-editor gallery".into()), ..Default::default() }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(1180.), px(760.)), cx))),
            ..Default::default()
        };
        kitchen_editor::keys::bind_keys(cx);
        let opening = open(options, cx);
        cx.spawn(async move |cx| -> gpui_kit::Result<()> {
            let (_, _, _, registry) = opening.await?;
            cx.update(|cx| {
                for b in registry.bind_keys(None, cx) {
                    eprintln!("key not bound: {b}");
                }
            });
            Ok(())
        })
        .detach();
        cx.activate(true);
    });
}
