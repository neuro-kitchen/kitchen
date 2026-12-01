# kitchen

Shared code for the neuro-kitchen apps ([dsp-kitchen](https://github.com/neuro-kitchen/dsp-kitchen),
lucem, garnish, neuro-convert and every app made from
[kitchen-template](https://github.com/neuro-kitchen/kitchen-template)): one shell for every app,
which registers what it can do (commands, workspaces, settings) and gets the same menus, search,
panels and look; and the backend pieces the apps share (pipeline, network, downloads; compute is
[kitchen-compute](https://github.com/neuro-kitchen/kitchen-compute)).

The pipeline contract these crates are moving toward, Strata (a working name), is written down in
[`standard/`](standard/README.md): the spec, its decisions, examples and the
[roadmap](standard/roadmap.md). Kitchen follows it from 0.0.10. `docs/plans/` holds the plans in
progress.

Status: early work in progress. `kitchen-ui`, `kitchen-views`, `kitchen-shell`,
`kitchen-contract`, `kitchen-downloads`, `kitchen-services` and `kitchen-tools` are on crates.io
(`kitchen-table` is publishable from 0.0.12);
the other crates come from git.

## Using it from an app

The crates above are on crates.io (`kitchen-shell = "0.0.10"`).
Take every kitchen crate from the same source: all from crates.io, or all from the same git tag.
Two copies of `kitchen-ui` would be two `Theme` globals. The other crates come from the tag:

```toml
[dependencies]
kitchen-ui = { git = "https://github.com/neuro-kitchen/kitchen", tag = "v0.0.10" }
kitchen-shell = { git = "https://github.com/neuro-kitchen/kitchen", tag = "v0.0.10" }
kitchen-engine = { git = "https://github.com/neuro-kitchen/kitchen", tag = "v0.0.10" }
```

The repository is public: fetching it needs no token, locally or in an app's CI.

To work on an app and kitchen together, point the app at a local checkout (on that machine only,
in a git-ignored `.cargo/config.toml`, or commented in and out of the app's `Cargo.toml`):

```toml
[patch."https://github.com/neuro-kitchen/kitchen"]
kitchen-ui = { path = "../kitchen/interface/kitchen-ui" }
kitchen-shell = { path = "../kitchen/interface/kitchen-shell" }
```

## The crates

In three layers ([architecture](standard/architecture.md)); dependencies point down only, checked
by `cargo xtask check-layers` in CI against [`kitchen.toml`](kitchen.toml).

**Compute** is below these layers, in its own repository:
[kitchen-compute](https://github.com/neuro-kitchen/kitchen-compute), the CubeCL layer every crate
reaches a GPU through (decision 0018). Kitchen takes it from a tag (`v0.0.1`).

**`data/`**: the [standard](standard/README.md) as Rust types, and the table every app shows
data in; depending on nothing of ours.

| Crate | What it holds | Try it |
|---|---|---|
| `kitchen-contract` | Types (shared and `app:name`) and formats; op descriptions (version from 1, ports, parameters, margin, source, `finish`, `effects`, availability); the catalog; the pipeline format and its check; content ids, run records, run keys. The JSON Schemas in `standard/schemas/` are generated from it, and the standard's examples are its test fixtures | its tests |
| `kitchen-table` | One table for lucem, garnish and dsp-kitchen on Arrow arrays: each column's role, unit and label; plain accessors (`values`, `labels`, `groups`); the table view (cell text and numbers, typed filters, search, sort, CSV out and in); row order; Parquet in and out. Arrow compute kernels on every target (wasm32 too); Polars (lazy, group-by, joins) on native with the `polars` feature, through the Arrow C Data Interface | its tests; `cargo check -p kitchen-table --target wasm32-unknown-unknown` |

**`runtime/`**: one back end for every app.

| Crate | What it holds | Try it |
|---|---|---|
| `kitchen-engine` | Runs a checked pipeline over the data an app walks (tiles, windows), piece by piece: the `Domain` an app provides, `Operation`, progress, cancel, preview | its tests |
| `kitchen-scripts` | Script ops: decorated Python functions and Rust files read as ops, checked in their own process, run by warm workers; the Python decorators | its tests |
| `kitchen-store` | The store: run records as JSON files in the workspace (`.<app>/runs/`), results kept by reference and checked when read, lineage back and forward, export; content ids of files and Zarr folders; arrays in a Zarr result read by region | its tests |
| `kitchen-services` | What the frame shows, without the frame: background jobs, the activity log, people, script environments, what the Changes panel compares | its tests |
| `kitchen-client` | The runtime API's client side: the calls as data, the `Runtime` trait, and the in-process runtime (compute workers apart from the caller, outputs kept in the store with run records, identical runs reused, batches, cancel) | its tests (example 01 through it) |
| `kitchen-wire` | The runtime API on the wire: `data/proto/kitchen/runtime/v1/runtime.proto`'s messages, conversions to and from the client's calls (documents as JSON inside), length-prefixed framing, data chunks (raw arrays, Arrow IPC tables) with lz4 or zstd; a breaking-change check against the committed snapshot | its tests |
| `kitchen-server` | The runtime API served over WebTransport (HTTP/3), with Connect, gRPC and gRPC-Web on TCP as the fallback: pages and programs let in by a token or a pairing code, one stream per call, the person let in recorded on every run, running and exporting for those who may control; `Remote`, the same calls from a program as a `Runtime` | its tests (example 01 over WebTransport and gRPC); `cargo run -p kitchen-server --example serve` |
| `kitchen-web` | The runtime API from a browser page (WebAssembly): the page's link over WebTransport or Connect, pairing and tokens, awaited on the main thread or waited for from a worker; the engine worker (an app's own runtime, the GPU, an `OffscreenCanvas`) for a page no server served; the JavaScript a page ships | its tests; in a browser: `runtime/kitchen-web/tests/browser/run.sh` |
| `kitchen-network` | A server's certificate authority, pairing with a short code, TLS for QUIC | its tests |
| `kitchen-downloads` | Verified downloads (SHA-256 and size) and the model cache | its tests |
| `kitchen-tools` | Tools and plugins as separate programs: the JSON-lines protocol, the handshake, discovery, a client, the manager; and what a tool answers (`describe`, `validate`, `run`), its ports as the contract's type and format | its tests; the manager's Settings page: `cargo run -p kitchen-shell --example plugin-gallery` |

**`interface/`**: what the apps draw with; it reaches the runtime only through its client (from
phase 2, step 4).

| Crate | What it holds | Try it |
|---|---|---|
| `kitchen-ui` | Theme tokens (neutrals, accents, selection, contrast), widgets, the parameter editor, code, diff and text views, the chat pane, the table (row marks, a toolbar filter, row selection, bar cells, compact, summary open or folded or off, `TableStyle`), icon bundling and its test | `cargo run -p kitchen-ui --example gallery` |
| `kitchen-views` | Views the apps share: the dock (tabs dragged into splits), one time cursor per workspace, video with exact frame times, keypoints | its tests |
| `kitchen-shell` | One command registry for menus, search, keys and agents; the frame (title bar, workspaces, menu row, status bar with jobs, Settings); the file picker; the Changes panel | `cargo run -p kitchen-shell --example shell-gallery`, `--example frame` |
| `kitchen-editor` | The Code workspace: scripts that become commands or pipeline steps, change marks, an external editor, language servers | `cargo run -p kitchen-editor --example code-gallery` |
| `kitchen-chat` | The agent workspace (sessions, conversation, Changes and Files) and the MCP host serving the registered commands | `cargo run -p kitchen-chat --example agent-gallery` |

An app registers what it can do as commands (`kitchen_shell::CommandSpec`), and gets from that
one list its menus, the search (Ctrl+K), its keys and an agent's tools. With the agent gallery
running, an MCP client connects through `kitchen-mcp-bridge <socket>` (the socket's path is in
Settings ▸ Agents); what an agent may run without asking is a setting.

## Building

`scripts/check-all.sh` builds and tests the workspace the way CI does: stage A (no GUI), then
stage B (GUI). No stage needs a GPU; compute's GPU tests are in kitchen-compute.

## Releasing

Version branches and pull requests into `main`, as dsp-kitchen: the workspace version and a
`## [x.y.z] - date` section of `CHANGELOG.md` are set in the release pull request; after the merge,
tag the merge commit `vx.y.z` and push the tag. `.github/workflows/release.yml` checks the tag
against the version, packages the crates, publishes the `publish = true` ones to crates.io by
trusted publishing (environment `crates-io`, approved by a reviewer) and makes the GitHub release
from the changelog section.

Licence: MIT OR Apache-2.0 ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)).
