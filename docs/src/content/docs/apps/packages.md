---
title: Packages
description: "packages/<package>/<part>/<crate>, the order rules, and what each core crate holds."
---

`packages/` holds the app's libraries. A library never draws and has no `main()`, so the same
code serves the desktop, the server, the command line, a notebook and the browser.

## Packages and parts

Every library sits at `packages/<package>/<part>/<crate>`. `<px>.toml` lists the packages and
the parts in order:

```toml
[layout]
packages = ["hub", "<px>", "<field>", "runtime", "python"]
parts    = ["lib", "<family>", "domain", "bindings"]
```

- A package sees itself and the packages listed before it. `<field>` sees `<px>`, and `runtime`
  sees both. A package never sees an app.
- Inside a package, a part sees itself and the parts listed before it. `domain` sees `lib`, and
  `lib` never sees `domain`.
- Each part has a list of outside crates it may not use (`[places.<part>]`). `lib` may use only
  kitchen's published compute libraries, so it stays usable from a notebook without the runtime.

| Part | Holds | May use from kitchen |
|---|---|---|
| `lib` | Compute: ops, algorithms, the facade | kitchen-compute, kitchen-math, kitchen-threads, kitchen-dataframe, kitchen-downloads |
| `<family>` (`sorters`, `families`) | Upstream code under its own licence, one crate per upstream project. Only its own program in `tools/` links it | kitchen-compute, kitchen-math, kitchen-threads |
| `domain` | Data, formats, ops described to the contract, the session, the runtime | Anything below interface/: no gpui, no kitchen-ui, -table, -shell, -views, -pipeline, -editor |
| `bindings` | Python bindings | No gpui and no interface crates |

## The core package, crate by crate

| Crate | Part | Holds | Never |
|---|---|---|---|
| `<px>` | lib | The facade: re-exports, one feature per stable area | Code of its own beyond glue |
| `<px>-core` | lib | The base types, shape and errors, `init()` (the compute prefix), and `kitchen-compute` re-exported as `<px>_core::compute` | Domain concepts (they belong to the field), I/O |
| `<px>-ops` | lib | Operations in CubeCL, CPU references, autotune ([Ops](../ops/)) | I/O, the contract, the engine |
| `<px>-data` | domain | The Model: the values on a pipeline edge (`Value`, `PortType`, named by the contract's shared types), and the engine's `Domain` for the app's data | Readers for particular file formats |
| `<px>-formats` | domain | Readers and writers. A reader returns stored values in their own dtype and with their own units; conversion is the job of the step that needs it | Writing to raw data |
| `<px>-pipeline` | domain | Every op as a `kitchen_engine::Operation` with its `OpSpec`, and the `Catalog` | GPU code (that is `<px>-ops`) |
| `<px>-session` | domain | The project document: what is open, the processing graph, annotations, as versioned JSON with migrations | UI state, devices |
| `<px>-runtime` | runtime/domain | The app on kitchen's runtime: `SERVICE` and `init()`, the `Runner`, `local()`, `serve::bind()` ([Binding](../binding/)) | Drawing |
| `<px>-hub` | hub/lib | The app's artifacts (weights, data, released programs) on kitchen-downloads | Domain knowledge |
| `<px>-py*` | python/bindings | `<px>-py` is the one extension; `-core` and `-<field>` register into it | Their own runtime: they call `<px>-runtime` |

## A domain package

A field gets its own package once it has algorithms of its own, like `synapse` in dsp-kitchen
(electrophysiology: detection, sorting, curation) and `histology` in lucem. It follows the same
parts:

- `lib/<px>-<field>`: its algorithms, on `<px>-ops`.
- `domain/<px>-<field-name>`: its types and ops for the pipeline.
- `<family>/<name>`: upstream ports under their licence, run as separate programs (`tools/`).
- `domain/<px>-<family>-cli`: the shared `main` those programs use.
