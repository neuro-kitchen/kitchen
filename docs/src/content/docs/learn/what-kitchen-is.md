---
title: What kitchen is
description: "The shared code of the neuro-kitchen apps, and what stays in each app."
---

kitchen is the code the neuro-kitchen apps share. Each app works on its own kind of data:
dsp-kitchen on multi-channel signals, lucem on whole-slide images, garnish on tables. Under that,
they all do the same things. They describe operations with typed ports and parameters, chain them
into pipelines, run those over data too large to hold at once, keep a record of every run, serve
the same calls to a desktop, a browser or a notebook, and show it all in one frame with menus,
search, keys and Settings.

kitchen holds that common part once, so a fix or a feature lands in every app.

## What an app brings, what kitchen gives

| The app brings | kitchen gives |
|---|---|
| Its data types and how to walk them in pieces (tiles of a slide, windows of a recording) | The engine that runs a checked pipeline piece by piece, with margins, progress and cancel |
| Its operations, written once in CubeCL (on kitchen-compute and kitchen-math) | The contract that describes them (ports, parameters, margin, version) and checks a pipeline before it runs |
| Its readers and writers | Content ids, run records and lineage in a store next to the data |
| Its screens (traces, image planes, plots) | The frame, the command registry, keys, search, Settings, jobs, the start screen, the shared Pipeline, Code and agent workspaces, the table and live plots |
| Its name on the wire | The server (WebTransport, with Connect and gRPC on TCP), pairing with a short code, a native client, and the browser side |

## The rule that keeps it shared

If a second app needs something, it moves into kitchen. Each app keeps only what is specific to
its data. An app's faster code is never replaced by kitchen's without measurements.

## Where things are

- [Architecture](../architecture/): the three layers and their rule.
- [Building an app](../../apps/structure/): the tree every app follows, and how it binds to the
  runtime.
- [Crates](../../reference/crates/): every crate, one line each.
- [The standard](../../reference/standard/): the contract as a written spec, with its decisions.
