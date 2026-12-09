---
title: MVVM
description: "The desktop app as Model, ViewModel and View crates, and what each may do."
---

An app's desktop is MVVM (decision 0010). The **Model** is the packages: data, formats, ops,
the session, the runtime. The **ViewModel** holds state and commands and draws nothing. The
**View** draws with GPUI and decides nothing. Splitting them into separate crates makes the line
something the compiler enforces. The view-models compile and test without a window, so the
command line, an agent and a test drive the app the same way a person does.

```text
packages/…            Model        data, formats, ops, session, <px>-runtime
   ▲
apps/desktop/runtime    <px>-app-runtime      the app's side of the runtime: devices, remotes, platform
   ▲
apps/desktop/viewmodels <px>-app-viewmodels   state and commands per screen; the store; preferences
   ▲
apps/desktop/api        <px>-app-api          what a plugin sees: widgets, theme, commands, plugin trait
   ▲                       ▲
apps/desktop/views      apps/desktop/plugins/<field>   GPUI drawing; a domain's screens
   ▲
apps/desktop/app, web   the binaries: the window on a desktop, the page in a browser
```

## The crates

| Crate | Holds | Depends on | Never |
|---|---|---|---|
| `runtime` | What differs between desktop and browser (`platform/`), the compute device, paired servers, the page's calls to its server, the app's data services (`data/`) | packages, kitchen-client, -network, -server (native), -web (wasm) | gpui |
| `viewmodels` | One folder per screen, `screens/<s>/<s>_vm.rs`: its state and its commands. `data/`: the store, history, preferences, settings. `navigation/`, `plugin/` (the plugin registry) | runtime, kitchen-contract, kitchen-shell (commands, jobs), kitchen-ui (theme values) | Drawing, file dialogs |
| `api` | What a plugin may use: `plugin.rs` (the plugin trait), `commands.rs`, `ui/` (theme, widgets, assets) | viewmodels, kitchen-shell, kitchen-ui | The app's internals |
| `views` | One folder per screen, `screens/<s>/{mod.rs, <s>_screen.rs, components/}`; `app/` (setup of the frame, sheets); `commands/`; `ui/` | api, kitchen-shell, -pipeline, -editor, -table, -ui | Logic or I/O: everything it does is a call on a view-model |
| `plugins/<field>` | A domain's screens, panels and commands (`<px>-app-<field>`) | api only, and the packages | The views, the view-models' internals, another plugin |
| `app` | `main.rs`: the service names, `gpui_kit::init`, the look, the window (`kitchen_ui::window::open_then`) | views | Anything else |
| `web` | `lib.rs`: the same for a browser tab; `build.sh`, `app.json`, the font | views, kitchen-web | Anything else |
| `engine-web` | The engine in a browser worker, for a page running alone ([Targets](../targets/)) | packages, kitchen-client, kitchen-wire | gpui |

## A screen, end to end

```text
viewmodels/src/screens/explore/
├── mod.rs
├── explore_vm.rs          ExploreVm: state (what is open, the selection, the view range) and
│                          commands (open, select, zoom) as methods; emits events
└── trace/                 a sub-part with its own state
views/src/screens/explore/
├── mod.rs
├── explore_screen.rs      ExploreScreen: holds an Entity<ExploreVm>, renders it, forwards input
└── components/            panels, toolbars, overlays: render only
```

A command goes into the registry once (`kitchen_shell::command::Registry`), and from there it
appears in the menus, the search, the key bindings and the agent's tools. Its handler calls the
view-model.

## What the frame gives

The app does not draw its own frame. `views/src/app/setup.rs` builds a
`kitchen_shell::ShellSpec` and hands it to `Shell::new`:

```rust
let mut spec = ShellSpec::new("<App>", registry.clone(), workspaces);
spec.file_menu = commands::file_menu();
spec.settings = settings_sections;
spec.remote = Some(RemoteSpec { /* where the app runs: this computer, or a paired server */ });
let shell = cx.new(|cx| Shell::new(spec, window, cx));
for bad in kitchen_shell::keys::bind_commands(&registry, cx) {
    eprintln!("key binding: {bad}");
}
```

A window opens on a later turn of the event loop (gpui-kit 0.13), so `kitchen_ui::window` gives
three ways to wait for it:

| Helper | For |
|---|---|
| `open_then(options, cx, build, then)` | An app's start: `then` gets the window and its view once it is open (open the files named on the command line, restore the last session) |
| `open(options, cx, build, finish)` | The builder also returns other parts (a registry, the views a test reads); `finish` gets them with the window. Returns a `Task` |
| `ready(task)` | In a test, after `cx.run_until_parked()`: the finished task's output |

The workspaces are the app's own views (Explore, Analyze) followed by the shared ones:

- **Pipeline:** `kitchen_pipeline::PipelineWorkspace::new(host, pipeline, window, cx)`. The app
  implements `PipelineHost` (its `catalog`, its `sources`, and `run`). The canvas, inspector,
  toolbar and undo are kitchen's.
- **Code:** `kitchen_editor::CodeWorkspace`. Scripts become commands and pipeline ops.
- **Agents:** `kitchen_chat` (the MCP host serves the registered commands).

Inside its own views the app uses kitchen's parts:

- **The start screen:** `kitchen_shell::home::Home` (name, tagline, actions, a list of recent
  projects).
- **Tables:** `kitchen_table::TableView` over `kitchen_dataframe` (`DataFrameRows`).
- **Code on a table:** `kitchen_editor::ConsoleView::for_table` (Python, Rust and SQL steps on the
  project's one Console session; the app implements `TableHost`).
- **Plots:** `kitchen_plot` charts, drawn off the UI thread.
