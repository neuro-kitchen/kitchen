---
title: CLI and tools
description: "The command line, the separate programs the apps run, and plugins."
---

## `apps/cli`: the command line

kitchen-template writes this tree:

```text
apps/cli/src/
├── main.rs             parse, <px>_runtime::init(), dispatch
├── lib.rs              the commands as a library, so tests call them without a process
└── commands/           one module per command, each with its own arguments
    ├── mod.rs
    ├── run.rs          run a pipeline or one op headless (the same file the Pipeline canvas edits)
    ├── pipeline.rs     the operations, a pipeline's check, the format's JSON Schema
    ├── serve.rs        serve the folder (<px>_runtime::serve::bind)
    ├── session.rs      the project document
    ├── doctor.rs       devices, versions, what is missing
    └── <group>/        a folder when a command has subcommands (dsp-kitchen's net/)
```

The serve and pairing commands by app:

| App | Serve | Pair and list clients |
|---|---|---|
| kitchen-template | `<px> serve` | `<px> serve --pair` shows a one-time code |
| lucem | `lucem runtime` | `lucem clients` |
| dsp-kitchen | `dspk net serve` | `dspk net clients`, `dspk net pair` |

The CLI is an app like the desktop: it sees the packages, never another app. Everything it does
goes through `<px>-runtime`, so a headless run and a run from the desktop leave the same run
record.

## `tools/`: programs the apps run

A tool is a separate program that the app runs and never links, for three reasons:

- **Its licence differs.** An upstream port under GPL (Kilosort) or BSD (StarDist) stays out of
  the app's binary.
- **It releases on its own schedule.** It is published as files of a GitHub release and installed
  through `kitchen_downloads::programs`, checked against the release's manifest.
- **It can fail on its own.** A crash in a tool never takes the app down.

```text
tools/<kind>-<name>/          crate <px>-<kind>-<name>, e.g. tools/sorter-kilosort → <px>-sorter-kilosort
└── src/main.rs               the shared main from packages/<field>/domain/<px>-<kind>-cli
```

The tool speaks JSON lines on stdin and stdout (`kitchen-tools`): `describe` (its operations, with
ports typed as the contract's type and format), `validate` and `run`. The tool side is
`kitchen_tools::tool::serve_stdio`, and the app side is `ToolClient`.

The upstream code itself is a crate in `packages/<field>/<family>/`. `<px>.toml` lists its licence
(`[project.licenses]`), and the layout check refuses any crate other than its program that
links it.

## Plugins

| Kind | Where | Runs as |
|---|---|---|
| App plugin (a domain's screens) | `apps/desktop/plugins/<field>`, `<px>-app-<field>` | linked, on `api/` only |
| Script op | the project's `.<px>/ops/*.py`, `*.rs` | kitchen-scripts' worker, out of process |
| User plugin (ops and recipes) | made from `templates/<px>-plugin-template` | the plugin protocol (`kitchen_tools::plugin`) |
