---
title: Using kitchen from an app
description: "Where an app takes kitchen from, and how to work on both at once."
---

## One source for every kitchen crate

Take every kitchen crate from the same source: all from one git tag, or all from crates.io. Two
copies of `kitchen-ui` in one build would be two `Theme` globals, and two copies of
`kitchen-contract` would be two sets of types that do not match.

Put them in the app's `[workspace.dependencies]` once:

```toml
[workspace.dependencies]
kitchen-contract = { git = "https://github.com/neuro-kitchen/kitchen", tag = "v0.0.16", version = "0.0.16" }
kitchen-engine   = { git = "https://github.com/neuro-kitchen/kitchen", tag = "v0.0.16", version = "0.0.16" }
kitchen-client   = { git = "https://github.com/neuro-kitchen/kitchen", tag = "v0.0.16", version = "0.0.16" }
kitchen-shell    = { git = "https://github.com/neuro-kitchen/kitchen", tag = "v0.0.16", version = "0.0.16" }
# … every kitchen crate the app uses, the same tag

# compute: its own repositories, from crates.io
kitchen-compute = { version = "0.0.2", default-features = false }
kitchen-math    = { version = "0.0.2", default-features = false }
```

Upgrade by changing every tag at once.

## Working on kitchen and an app together

Point the app at a local checkout in `.cargo/config.toml`, on that machine only:

```toml
[patch."https://github.com/neuro-kitchen/kitchen"]
kitchen-contract = { path = "../kitchen/data/kitchen-contract" }
kitchen-engine   = { path = "../kitchen/runtime/kitchen-engine" }
kitchen-shell    = { path = "../kitchen/interface/kitchen-shell" }
```

lucem and dsp-kitchen keep this block in `.cargo/kitchen-patch.toml.off` and switch it on only
while kitchen changes with them. Turn it off again before a release, so the app builds from the
tag it names, as CI does.

## Which crates an app needs

| The app has | It uses |
|---|---|
| GPU or CPU ops | kitchen-compute, kitchen-math, kitchen-threads |
| Ops in pipelines | kitchen-contract, kitchen-engine, kitchen-scripts |
| A runtime (desktop, server, notebook) | kitchen-client, kitchen-store, kitchen-server, kitchen-network |
| Agents working with it, no window open | kitchen-mcp |
| A browser build | kitchen-web, kitchen-wire, kitchen-threads |
| Panels people write as scripts | kitchen-panels |
| A desktop app | kitchen-ui, kitchen-shell, kitchen-pipeline, kitchen-editor, kitchen-services |
| Plots and views (time, a scene) | kitchen-plot, kitchen-views, kitchen-time, kitchen-scene, kitchen-scene-store |
| Tables | kitchen-dataframe, kitchen-table |
| Downloads (weights, programs) | kitchen-downloads |
| Separate programs (sorters, models) | kitchen-tools |

[Building an app](../../apps/structure/) shows where each of these goes in the app's tree.
