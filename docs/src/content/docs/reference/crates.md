---
title: Crates and organization
description: "How the kitchen repository is organized: every crate, what it holds, the types an app meets first, where it is published, how to try it."
---

Version 0.0.16. The repository is three layers of crates, in `data/`, `runtime/` and `interface/`
([Architecture](../../learn/architecture/)); `xtask/` holds the checks, `standard/` the contract's
spec, `docs/` this site, `tools/` scripts for the apps (`serve-isolated.ts`). Each crate's own docs
(docs.rs, or `cargo doc --open`) cover it in full.

## Published

| Where | Crates |
|---|---|
| crates.io (0.0.16) | kitchen-contract, kitchen-dataframe, kitchen-time, kitchen-scene, kitchen-services, kitchen-downloads, kitchen-tools, kitchen-scene-store, kitchen-ui, kitchen-table, kitchen-plot, kitchen-views, kitchen-shell |
| git tag `v0.0.16` | kitchen-engine, kitchen-scripts, kitchen-store, kitchen-client, kitchen-wire, kitchen-server, kitchen-mcp, kitchen-web, kitchen-network, kitchen-threads, kitchen-panels, kitchen-editor, kitchen-pipeline, kitchen-chat |

Take every kitchen crate from one source ([Using kitchen](../../learn/using-kitchen/)).

## Try it

| Command | Shows |
|---|---|
| `cargo run -p kitchen-ui --example gallery` | Tokens, widgets, the parameter editor, code and diff views |
| `cargo run -p kitchen-shell --example shell-gallery` | The frame: commands, search, Settings |
| `cargo run -p kitchen-shell --example frame` | A whole app's frame (dsp-kitchen's) |
| `cargo run -p kitchen-shell --example plugin-gallery` | The plugin manager's Settings page |
| `cargo run -p kitchen-editor --example code-gallery` | The Code workspace |
| `cargo run -p kitchen-pipeline --example pipeline-gallery` | The Pipeline workspace |
| `cargo run -p kitchen-chat --example agent-gallery` | The agent workspace; an MCP client connects through `kitchen-mcp-bridge <socket>` (the path is in Settings ▸ Agents) |
| `cargo run -p kitchen-views --example gallery` | The dock, the time panel, frame views |
| `cargo run -p kitchen-plot --example curation_bar` | Live charts |
| `cargo run -p kitchen-server --example serve` | The runtime API served over WebTransport and gRPC |
| `runtime/kitchen-web/tests/browser/run.sh` | The browser side, in a browser |

## data/

| Crate | Holds | An app meets |
|---|---|---|
| `kitchen-contract` | The standard as Rust types: types and formats, parameters, op descriptions, the catalog, pipelines and their check, documents, content ids and run records. No I/O, no drawing. JSON Schemas generated into `standard/schemas/` | `OpSpec`, `Catalog`, `Pipeline`, `Type`, `ParamSpec`, `ContentId`, `RunRecord` |
| `kitchen-dataframe` | One table on Arrow arrays with each column's role, unit and label. The table view (cell text, typed filters, search, sort, CSV), summaries, steps as data, Parquet. Arrow kernels everywhere; Polars on native behind `polars` | `Table`, `TableView`, `ColumnMeta`, `Role`, `Step` |
| `kitchen-time` | Time for the views: timelines, each source's time index, alignments fitted from sync pulses, frame times, time bindings | `TimeIndex`, `Alignment`, `FrameTimes`, `TimeBinding`, `ClockState` |
| `kitchen-scene` | The scene: entity paths and UUIDv7 ids, instances, components and archetypes, the `scene.json` manifest, queries, the selection, envelopes | `Scene`, `EntityEntry`, `SceneQuery`, `Selection`, `Envelope` |

## runtime/

| Crate | Holds | An app meets |
|---|---|---|
| `kitchen-engine` | Runs a checked pipeline over an app's data piece by piece, with margins, progress, cancel and preview | `Domain`, `Operation`, `FnOp`, `Call`, `Engine`, `Piece`, `domain::windows`, `domain::tiles` |
| `kitchen-scripts` | Python and Rust files read as ops, checked in a separate process, run by warm workers; the Console | `ScriptOp`, `Script`, `Options` |
| `kitchen-store` | Results by content, run records in `.<app>/`, lineage both ways, export | `Workspace`, `identify` |
| `kitchen-services` | The frame's state without the frame: jobs, activity, people, environments (a project's Python environment), file changes; the project folder every app shares | `jobs`, `activity`, `changes`, `python_env`, `project::ProjectLayout` |
| `kitchen-client` | The runtime API's calls as data, the `Runtime` trait, the in-process runtime | `Runtime`, `Local`, `Runner`, `Job`, `Request`, `Answer`, `Caller` |
| `kitchen-wire` | The runtime API in protobuf, the framing, data chunks (raw arrays, Arrow IPC; lz4 or zstd) | `encode_request`, `read_frame` |
| `kitchen-server` | The runtime API served over WebTransport (HTTP/3), and over Connect, gRPC and gRPC-Web on TCP; `Remote`, the native client | `Server`, `ServerOptions`, `Http`, `Remote`, `admin`, `remotes` |
| `kitchen-mcp` | Any runtime as an MCP server over stdio, no window needed: documents, sources, runs and the app's own calls as an agent's tools; the protocol kitchen-chat serves its commands with | `RuntimeTools`, `McpServer`, `Tools`, `serve_stdio` |
| `kitchen-web` | The runtime API from a browser page: the page's link, signing in, the engine worker, the start page and its scripts | `page::PageLink`, `sign_in`, `worker::answer` |
| `kitchen-network` | Who may connect: the service's names, a certificate authority, pairing with a short code, TLS for QUIC | `Service`, `set_service`, `auth::Authority`, `pair` |
| `kitchen-threads` | Data work split over rayon, or over web workers in a page built with threads | `run`, `join`, `threads` |
| `kitchen-downloads` | Verified downloads and the model cache; released programs | `Hub`, `Artifact`, `programs` |
| `kitchen-tools` | Separate programs over JSON lines: the plugin protocol and manager, the tool protocol | `ToolClient`, `serve_stdio`, `plugin` |
| `kitchen-scene-store` | A scene's data answered at the views' resolution: raw `.bin` and Zarr read fast, min/max pyramids, rows and frames by time; apps add their readers as `DenseSource`s | `Store`, `Answer`, `DenseSource`, `lod::pyramid::Pyramid` |

## interface/

| Crate | Holds | An app meets |
|---|---|---|
| `kitchen-ui` | Design tokens, the app's accent, widgets, the parameter editor, code, diff and text views, the chat pane, the timeline, icons, opening windows | `theme::use_look`, `Look`, `param_editor`, `window::open_then` |
| `kitchen-table` | The table surface: virtualized rows, column summaries, paged sources, colour rules, row thumbnails | `TableView`, `RowSource`, `DataFrameRows` |
| `kitchen-plot` | Live charts: layers in the data's units, every statistics, xy, series and spatial builder, CPU drawing off the UI thread, zoom, pan, lasso, picks; the plot catalog every app lists, and a table's rows as any plot drawn live; `ChartView` behind `gpui` | `Chart`, `charts::*`, `catalog::PlotKind`, `table::{resolve, chart}`, `draw`, `gpui::ChartView` |
| `kitchen-views` | The dock, one clock and one selection per workspace, the time panel, plot views, frame views with overlays, blueprints, video | `container`, `Clock`, `SelectionModel`, `TimePanel`, `PlotView`, `FrameView`, `Blueprint` |
| `kitchen-shell` | The frame: commands and search, title, menu and status bars, jobs, Settings, Programs, the Changes panel, the file picker, `keybindings.toml`; the panels around the workspace and their layout file; the start screen every app shares | `ShellSpec`, `Shell`, `command::Registry`, `PanelSpec`, `Layout`, `keys`, `home::Home` |
| `kitchen-panels` | Panels written as scripts and drawn natively: loaded from folders, loaded again when a file is saved, stopped when they hang; `kitchen-panels new` and `check` | `Panels`, `Host`, `Values`, `check` |
| `kitchen-editor` | The Code workspace: scripts that become commands and ops, change marks, external editors, completions, language servers, the Console; Code on the table (Python, Rust and SQL steps) | `CodeWorkspace`, `ConsoleView` (`for_table`), `Session`, `TableHost` |
| `kitchen-pipeline` | The Pipeline workspace: the canvas, the inspector, the toolbar | `PipelineHost`, `PipelineWorkspace` |
| `kitchen-chat` | The agent workspace and the MCP host serving the registered commands; ACP agents | `host`, `acp`, `workspace` |

## Outside this repository

| Crate | Holds |
|---|---|
| `kitchen-compute` (crates.io) | The CubeCL layer every crate reaches a GPU through: the runtime chosen at run time, the device's lifetime, launch geometry |
| `kitchen-math` (crates.io) | Shared numerics on kitchen-compute: statistics (`stats::describe`), linear algebra, clustering, FFT. kitchen-plot's densities and quantiles come from it |
| `lienzo` (crates.io) | Publication figures (SVG, PDF, PNG) as a grammar of graphics, from Rust and Python |
