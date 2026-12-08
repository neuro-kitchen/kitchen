---
title: Checks and the one build
description: "cargo xtask in kitchen and in every app, and the files it reads."
---

## In kitchen

| Command | Does |
|---|---|
| `cargo xtask check-layers` | Every crate is in one layer of `kitchen.toml` (`data`, `runtime`, `interface`, `tools`), and its dependencies point down |
| `cargo xtask check-lines` | No `.rs` file reaches 1000 lines (`line_exceptions` is empty) |
| `cargo vb` / `cargo vt` | The one build and its tests, profile `validate` |

## In an app

| Command | Does |
|---|---|
| `cargo xtask build` (`cargo vb`) | The workspace with the profile and features of `<px>.toml`'s `[build]` |
| `cargo xtask test` (`cargo vt`) | The tests with the same profile and features: nothing is compiled twice |
| `cargo xtask check-layers` | The rules on the [Rules](../../apps/rules/) page |
| `cargo xtask check-lines` | Files under `max_file_lines` |
| `cargo xtask clippy` | Clippy with the one build's profile and features |
| `cargo xtask new-op <family> [name]` | Writes an op family's folder ([Ops](../../apps/ops/)); in apps made from kitchen-template |

Narrow tests by name (`cargo vt -- <test name>`), not by `-p`. Narrowing by package changes the
feature set, which compiles everything again.

## `<px>.toml`

```toml
[project]
name = "<app>"
env_prefix = "<PX>"
license = "MIT OR Apache-2.0"

[project.licenses]                 # crates under another licence
"<px>-sorter-kilosort" = "GPL-3.0-only"

[build]
profile = "validate"
exclude = ["<px>-py"]              # built by maturin

[layout]
packages = ["hub", "<px>", "<field>", "runtime", "python"]
parts = ["lib", "<family>", "domain", "bindings"]

[places.lib]
forbid = ["kitchen-", "gpui"]
allow = ["kitchen-compute", "kitchen-math", "kitchen-threads", "kitchen-dataframe", "kitchen-downloads"]

[places.domain]
forbid = ["gpui", "kitchen-ui", "kitchen-table", "kitchen-shell", "kitchen-views", "kitchen-pipeline", "kitchen-editor"]

[rules]
exceptions = []
max_file_lines = 1000
line_exceptions = []
```

lucem's and dsp-kitchen's xtasks read this same schema and differ only in the file's name. Next,
one xtask in kitchen will read it, and the apps will call that instead of keeping copies.
