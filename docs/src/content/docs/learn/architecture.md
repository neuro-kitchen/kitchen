---
title: Architecture
description: "kitchen's three layers, compute below them, and the rule that dependencies point down."
---

kitchen's crates sit in three layers. A crate may depend on crates in its own layer or below,
never above. `cargo xtask check-layers` checks this in CI against `kitchen.toml`, and every crate
is in exactly one layer.

```text
┌───────────────────────────────────────────────────────────────────────────────┐
│ interface/   kitchen-ui · kitchen-table · kitchen-plot · kitchen-views        │
│              kitchen-shell · kitchen-panels · kitchen-editor                  │
│              kitchen-pipeline · kitchen-chat                                  │
│              reaches the runtime only through kitchen-client                  │
├───────────────────────────────────────────────────────────────────────────────┤
│ runtime/     kitchen-engine · kitchen-scripts · kitchen-store                 │
│              kitchen-services · kitchen-client · kitchen-wire                 │
│              kitchen-server · kitchen-mcp · kitchen-web                       │
│              kitchen-network · kitchen-threads · kitchen-downloads            │
│              kitchen-tools · kitchen-scene-store                              │
├───────────────────────────────────────────────────────────────────────────────┤
│ data/        kitchen-contract · kitchen-dataframe · kitchen-time              │
│              kitchen-scene                                                    │
│              depends on nothing of ours, does no I/O, draws nothing           │
└───────────────────────────────────────────────────────────────────────────────┘
  compute      kitchen-compute, kitchen-math (their own repositories, crates.io)
               below every layer: any crate may use them
```

## data/: the waist

`kitchen-contract` is the [standard](../../reference/standard/) as Rust types: types and formats,
op descriptions (`OpSpec`), the `Catalog` of an app's ops, the `Pipeline` and its check, content
ids and run records. Every app, the runtime, a generated page and an agent agree on these types and
nothing else. That is why it is small and depends on nothing.

`kitchen-dataframe` is one table for every app: Arrow arrays with each column's role, unit and
label, filters, search, sort, summaries, and Parquet. Arrow kernels run everywhere, including the
browser. Polars is available on native targets behind a feature, and SQL steps (DataFusion)
behind `sql`.

`kitchen-time` is time for the views (timelines, time indexes, clocks aligned by sync pulses) and
`kitchen-scene` the scene (entities, archetypes, `scene.json`, queries, the shared selection).

## runtime/: one back end

The engine (`kitchen-engine`) runs a checked pipeline over an app's data, piece by piece. The app
says how its data is walked (a `Domain`) and supplies its ops (`Operation`). Script ops
(`kitchen-scripts`) are Python or Rust files run out of process. The store (`kitchen-store`) keeps
results by content and a run record for each. The scene store (`kitchen-scene-store`) answers
views at the resolution they draw, and `kitchen-threads` splits data work over rayon or a page's
web workers.

The runtime API is one set of calls (`kitchen-client`: `Request`, `Answer`, the `Runtime`
trait). It is answered in-process by `Local`, over the network by `kitchen-server` (WebTransport,
or Connect and gRPC on TCP), and in a browser by `kitchen-web`; `kitchen-mcp` gives any of
them to an agent as MCP tools, with no window open. `kitchen-wire` is its protobuf
form, and `kitchen-network` covers who may connect (a certificate authority, pairing with a short
code, TLS).

## interface/: one frame

`kitchen-panels` draws panels people write as scripts, which reach the app only through its
runtime ([Panels](../../apps/panels/)).

`kitchen-shell` is the frame. An app registers its commands, workspaces and Settings, and gets
the menus, search (Ctrl+K), keys, status bar, jobs and the start screen (`kitchen_shell::home`).
The shared workspaces are Pipeline (`kitchen-pipeline`), Code (`kitchen-editor`) and agents
(`kitchen-chat`). `kitchen-table` is the table surface, `kitchen-plot` the live plots,
`kitchen-views` the dock, the shared clock and the time panel, and `kitchen-ui` the tokens and
widgets.

The interface reaches the runtime only through `kitchen-client`. A view-model calling `Local` and
a page calling a server make the same calls.

## Decisions behind it

The `standard/decisions/` folder holds the reasons. The most relevant to the structure:

- 0001: a narrow waist (the contract is all everyone shares).
- 0009: one shared runtime.
- 0010: apps are MVVM.
- 0017: the runtime API on the wire.
- 0018: compute below everything, in its own repository.
