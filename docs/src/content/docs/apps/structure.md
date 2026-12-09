---
title: The app tree
description: "The tree every neuro-kitchen app follows, from the top folder down."
---

Every app on kitchen follows one tree. lucem and dsp-kitchen arrived at it separately, and
kitchen-template writes it for a new project. The folder a crate sits in decides what it may
depend on, and `cargo xtask check-layers` checks that in CI. A reader who knows one app can
find their way in another.

`<px>` below is the app's crate prefix (`dspk`, `lucem`). `<field>` is a domain package
(`synapse` for electrophysiology, `histology`).

```text
<app>/
├── <px>.toml                     the layout as data: places, licences, the one build, line limit
├── Cargo.toml                    workspace members in tree order; kitchen from one tag
├── packages/                     libraries: what things do. Never a screen, never a main()
│   ├── hub/lib/<px>-hub          verified downloads of the app's artifacts (knows no domain)
│   ├── <px>/                     the app's core package
│   │   ├── lib/<px>-core         types, shape, errors, `init()`; compute (kitchen-compute) re-exported
│   │   ├── lib/<px>              the facade users import (`<px>::ops::…`)
│   │   ├── lib/<px>-ops          GPU and CPU operations in CubeCL, one folder per family
│   │   ├── domain/<px>-data      the Model: what flows on a pipeline edge; the engine's Domain
│   │   ├── domain/<px>-formats   readers and writers (never write to raw data)
│   │   ├── domain/<px>-pipeline  the ops described to the contract, the Catalog
│   │   └── domain/<px>-session   the project document: plain data, no UI, no device
│   ├── <field>/                  a domain package, on the core
│   │   ├── lib/<px>-<field>      its algorithms
│   │   ├── <family>/<name>       upstream-licensed code, one crate per upstream project
│   │   └── domain/<px>-<…>       its domain types and ops
│   ├── runtime/domain/<px>-runtime   the app on kitchen's runtime: Runner, Local, serve
│   └── python/bindings/<px>-py{,-core,-<field>}   the Python package (maturin)
├── apps/                         how people use the packages; an app never sees another
│   ├── desktop/                  the workbench, MVVM, also built for the browser
│   │   ├── runtime               <px>-app-runtime      data, devices, remotes, platform
│   │   ├── viewmodels            <px>-app-viewmodels   state and commands, no drawing
│   │   ├── api                   <px>-app-api          what plugins see
│   │   ├── views                 <px>-app-views        GPUI drawing only
│   │   ├── app                   <px>-app              the desktop binary
│   │   ├── web                   <px>-app-web          the browser build
│   │   ├── engine-web            <px>-engine-web       the engine in a browser worker
│   │   └── plugins/<field>       <px>-app-<field>      a domain's screens, on api/ only
│   └── cli/                      <px>-cli: src/main.rs, src/lib.rs, src/commands/<cmd>.rs
├── tools/<kind>-<name>/          <px>-<kind>-<name>: programs the apps run, never link
├── benchmarks/                   never published
├── xtask/                        cargo xtask: build, test, check-layers, check-lines, new-op
├── docs/                         the site (Starlight, Bun)
├── deploy/                       Containerfile, the runtime's container, smoke test
└── playground/                   notebooks and scripts against the Python package
```

## The pages that explain each part

- [Packages](../packages/): the package and part rules, and what each core crate holds.
- [Ops](../ops/): the inside of `<px>-ops`, down to `kernels/`.
- [MVVM](../mvvm/): the desktop crates and what each one may do.
- [Binding to kitchen](../binding/): how the runtime, the server, the browser and the frame
  plug into kitchen v0.0.16.
- [Targets](../targets/): desktop, server, browser served and browser alone.
- [CLI and tools](../cli-and-tools/): the command line, separate programs, plugins.
- [Rules](../rules/): what is checked, and the habits that are not checked yet.

## Names

- The crate name follows its folder: `apps/desktop/plugins/histology` is `<px>-app-histology`,
  and `tools/model-sam` is `<px>-model-sam`.
- The layout file is `<px>.toml`. `kitchen.toml` is kitchen's own layer file, which uses a
  different schema.
- A folder per screen, a folder per command group, a folder per op family. A file never goes
  past 1000 lines.
