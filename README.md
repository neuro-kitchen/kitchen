# kitchen

[![crates.io](https://img.shields.io/crates/v/kitchen-shell.svg?label=crates.io)](https://crates.io/crates/kitchen-shell)
[![docs.rs](https://img.shields.io/docsrs/kitchen-shell)](https://docs.rs/kitchen-shell)
[![CI](https://github.com/neuro-kitchen/kitchen/actions/workflows/ci.yml/badge.svg)](https://github.com/neuro-kitchen/kitchen/actions/workflows/ci.yml)
[![Licence: MIT OR Apache-2.0](https://img.shields.io/badge/licence-MIT%20OR%20Apache--2.0-blue.svg)](#licence)
[![Discord](https://img.shields.io/badge/Discord-join-5865F2?logo=discord&logoColor=white)](https://discord.gg/BSNxQrhVJ8)

kitchen is the foundation of the neuro-kitchen apps: one contract, one runtime and one interface
for scientific desktop and browser apps in Rust. An app brings its data and its operations;
kitchen checks and runs them over data too large to hold at once, serves them to a desktop, a
browser or a notebook, and draws them in the same frame with the same menus, search, keys and
Settings everywhere.

## What you can do with it

- **Describe operations and pipelines** with typed ports and parameters, checked before they run
  ([the standard](https://neuro-kitchen.github.io/kitchen/reference/standard/)).
- **Run pipelines piece by piece** over tiles or windows, with margins, progress, cancel and a run
  record for every result ([binding to kitchen](https://neuro-kitchen.github.io/kitchen/apps/binding/)).
- **Serve the same calls** in-process, over WebTransport or gRPC with pairing codes, and to a
  browser page ([targets](https://neuro-kitchen.github.io/kitchen/apps/targets/)).
- **Work with tables** on Arrow: filters, sorts, summaries, Parquet, SQL steps, and a table view
  with column summaries ([crates](https://neuro-kitchen.github.io/kitchen/reference/crates/)).
- **Plot live**: histograms, KDEs, scatter, rasters, PSTHs, probe layouts, with zoom, pan and lasso
  on one shared selection ([charts](https://neuro-kitchen.github.io/kitchen/views/charts/)).
- **Line up time**: one clock per workspace, sources aligned by sync pulses, video and keypoints
  at the cursor ([time and sync](https://neuro-kitchen.github.io/kitchen/views/time/)).
- **Give every app the same frame**: commands, search (Ctrl+K), keys, Settings, jobs, a start
  screen, and the Code, Pipeline and agent workspaces
  ([shared parts](https://neuro-kitchen.github.io/kitchen/apps/shared-parts/)).
- **Let agents drive the app**: every registered command is an MCP tool.

## Apps built on kitchen

| App | For |
|---|---|
| [dsp-kitchen](https://github.com/neuro-kitchen/dsp-kitchen) | Electrophysiology: signal processing, spike sorting, curation |
| [lucem](https://github.com/neuro-kitchen/lucem) | Microscopy and whole-slide images: tiles, segmentation, histology |
| garnish | Statistics on tables, with figures from [lienzo](https://github.com/neuro-kitchen/lienzo) (not released yet) |
| [kitchen-template](https://github.com/neuro-kitchen/kitchen-template) | A new app with this structure, ready to build (`cargo generate`) |

## Quick start

```sh
cargo add kitchen-dataframe@0.0.16
```

```rust
// From kitchen-dataframe's crate docs (data/kitchen-dataframe/src/lib.rs), run as a doctest
use kitchen_dataframe::{ColumnData, ColumnMeta, Compression, Only, Role, Table, TableView};

fn main() -> Result<(), kitchen_dataframe::TableError> {
    let units = Table::from_columns(vec![
        ("unit", ColumnData::U32(vec![0, 1, 2])),
        ("label", ColumnData::Text(vec!["good".into(), "mua".into(), "good".into()])),
        ("rate", ColumnData::F64(vec![4.0, 9.5, 1.25])),
    ])?
    .with_meta("rate", ColumnMeta::role(Role::Measure).unit("Hz"))?;

    let good = Only { column: "label", value: "good" };
    assert_eq!(kitchen_dataframe::order(&units, "unit", "rate", true, Some(good))?, [0, 2]);
    let view = TableView::of(&units);
    assert_eq!(view.order(&[(2, "> 2".into())], "", None), [0, 1]);
    let bytes = units.to_parquet(Compression::default())?;
    assert_eq!(Table::from_parquet(bytes)?.axis_label("rate"), "rate (Hz)");
    Ok(())
}
```

To see the interface, clone the repository and run a gallery:

```sh
cargo run -p kitchen-ui --example gallery          # tokens, widgets, code and diff views
cargo run -p kitchen-shell --example frame         # a whole app's frame
cargo run -p kitchen-editor --example code-gallery # the Code workspace
```

Take every kitchen crate from one source: all from crates.io, or all from the git tag `v0.0.16`
(two copies of `kitchen-ui` would be two `Theme` globals). Some crates are on git only; the
[crates page](https://neuro-kitchen.github.io/kitchen/reference/crates/) lists which, and
[Using kitchen](https://neuro-kitchen.github.io/kitchen/learn/using-kitchen/) shows the
`[workspace.dependencies]` block and how to work on kitchen and an app together.

## Links

| | |
|---|---|
| Guide | <https://neuro-kitchen.github.io/kitchen/> |
| API | [docs.rs](https://docs.rs/kitchen-shell) (one page per crate) |
| How the repository is organized | [Crates and organization](https://neuro-kitchen.github.io/kitchen/reference/crates/) |
| The standard (Strata, a working name) | [`standard/`](standard/README.md), its [roadmap](standard/roadmap.md) |
| Examples | each crate's `examples/` folder; the [Try it](https://neuro-kitchen.github.io/kitchen/reference/crates/#try-it) table |
| Discord | <https://discord.gg/BSNxQrhVJ8> |
| Security | [SECURITY.md](SECURITY.md) |

## Contributing

Issues and pull requests are welcome; ask first on Discord for anything large. `docs/plans/` holds
the plans in progress.

### Building

`scripts/check-all.sh` builds and tests the workspace the way CI does: stage A (no GUI), then
stage B (GUI). No stage needs a GPU; GPU tests are in kitchen-compute and kitchen-math.

### Releasing

Version branches and pull requests into `main`, as dsp-kitchen: the workspace version and a
`## [x.y.z] - date` section of `CHANGELOG.md` are set in the release pull request; after the merge,
tag the merge commit `vx.y.z` and push the tag. `.github/workflows/release.yml` checks the tag
against the version, packages the crates, publishes the `publish = true` ones to crates.io by
trusted publishing (environment `crates-io`, approved by a reviewer) and makes the GitHub release
from the changelog section.

## Licence

MIT OR Apache-2.0 ([LICENSE-MIT](LICENSE-MIT), [LICENSE-APACHE](LICENSE-APACHE)).
