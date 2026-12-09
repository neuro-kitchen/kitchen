---
title: Rules
description: "What the layout check enforces, and the habits it does not check yet."
---

## Checked in CI

`cargo xtask check-layers` reads `<px>.toml` and `cargo metadata`:

1. **packages → packages.** A package sees itself and the packages before it in
   `[layout] packages`. Inside one package, a part sees itself and the parts before it in
   `[layout] parts`. A package never sees an app.
2. **apps → packages and their own crates**, never another app.
3. **A plugin → the packages and its own app's `api/` only.**
4. **tools → packages only.**
5. **Outside crates by place.** `[places.<part>] forbid` and `allow` refuse crates by name prefix
   (no `gpui` in `domain`, and only the published compute crates in `lib`).
6. **Licences.** Every crate declares the project's licence, or the one that
   `[project.licenses]` names for it.
7. **Exceptions are written down.** A rule broken on purpose is listed in `[rules] exceptions`
   with the reason and the step that removes it. The check also fails when a listed exception no
   longer happens.

`cargo xtask check-lines` keeps every `.rs` file under `max_file_lines` (1000). A file over the
limit is split, or listed in `line_exceptions` until a split pass handles it.

## Not checked yet, followed anyway

- **The desktop chain** `runtime → viewmodels → api → views → app/web`. The check allows any crate
  of the same app.
- **Upstream first.** If a second app needs it, it moves to kitchen. An app's faster code is never
  replaced without measurements.
- **Raw data is never touched.** Ops make new arrays, and saving a derived table makes a new file.
- **Readers keep the data as stored**, in its dtype and units. Conversion is the job of the step
  that uses it.
- **One build.** `cargo xtask build` and `cargo xtask test` (`cargo vb`, `cargo vt`) use one
  profile (`validate`) and one feature set, so the build and the tests share what they compiled.
- **Kernels in `kernels/`**, one per file. Variants go in their own file, behind a selector
  ([Ops](../ops/)).
- **A file under 1000 lines**, a folder per screen, a folder per op family.

The rules for speed, threads, reading, GPUs, drawing and the browser, with the note each comes
from, are on [Performance and data rules](../../learn/performance-and-data/).
