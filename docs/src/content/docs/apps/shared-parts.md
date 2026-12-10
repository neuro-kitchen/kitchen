---
title: Shared parts
description: "The start screen, the Code workspace, Code on the table and the project's Python environment: the same in every app."
---

These parts look and work the same in every app. The app supplies its own content (its name, its
samples, its tables) and kitchen draws the rest.

## The start screen: `kitchen_shell::home`

`Home` is a builder the app renders when nothing is open:

```rust
use kitchen_shell::home::{Home, HomeAction, HomeEntry, HomeList};

Home::new("garnish", "Statistics on tables")
    .action(HomeAction::new("open", IconName::FolderOpen, "Open table…", open))   // the first is primary
    .list(HomeList::new("Recent").empty("Nothing opened yet").entries(recent))
    .list(HomeList::new("Samples").entries(samples))
```

| Part | What it is |
|---|---|
| `HomeAction::new(id, icon, label, run)` | A button. `.tooltip(text)` |
| `HomeList::new(title)` | A titled list (Recent, Samples, datasets): at most 8 rows (`LIST_ROWS`), hidden when empty unless `.empty(text)` is set |
| `HomeEntry::new(icon, label, detail, open)` | One row of a list |
| `.logo`, `.font`, `.walkthrough`, `.notice`, `.hint` | The app's logo and font, a guided tour, a notice line, a hint under the lists |

## The Code workspace: `kitchen_editor::CodeWorkspace`

| Area | What it holds |
|---|---|
| Scripts (left) | The project's scripts in folders. **+** makes a new script, the folder button a new folder; a new script left as its template is not kept |
| Editor (middle) | Highlighting, errors on their lines, completions and hover help (ty for Python, rust-analyzer for Rust: Programs › Language servers). The script's tab shows **Save** while there are unsaved edits |
| Dock (under the editor) | **Output** (what the last run printed, its result, its errors) and **Console** (cells tried on the app's tables, the variables). One shows at a time; its header stays when closed, and its top edge drags it taller |

A script's header (`kitchen:` lines at its top) says what it becomes: with `command`, a command in
the menus, the search and an agent's tools; with `node`, a pipeline step whose ports are the app's
types.

## Code on the table: `ConsoleView::for_table`

The Console on a table is a view the app places in its dock, beside the table. A step runs on the rows shown, and its
answer is the table shown next. Steps are kept, opened again, and **Convert to script** writes
them as one script that the app opens in its Code view.

There is one Console per project (`kitchen_editor::Session`): the Code view's Console and the
table's are views on it, each with its own history. Python's variables and the SQL answers
(`q1`, `q2`…) are shared between them.

Every step reads the table as it was before the steps, never changed by them; a step's answer
is shown in its place, and Restart or Clear shows the table before the steps again
(`ConsoleEvent::Reset`).

| Language | The table before the steps | The answer |
|---|---|---|
| Python | `df` (a Polars frame when Polars is installed) | `result` (else `df`, the step's own copy); `send(table, "name")` sends any other table |
| Rust | `df: Table` (not mutable) | `let result = …;`; `send(&table, "name")?` |
| SQL | the table `t`; earlier answers `q1`, `q2`… | the query's rows |

SQL runs in an SQL program found on the machine, as Python runs in `python3`: DuckDB (`duckdb`)
or DataFusion's `datafusion-cli`, or the one `$KITCHEN_SQL` names. No SQL engine is built into
kitchen-scripts or the apps; without a program, an SQL step says what to install.

The app implements `TableHost` (`rows`: the rows shown; `script_path`: where Convert to script
writes, in the Code view's folder; `columns`: the column names of the table before the steps
and which hold numbers) and handles `ConsoleEvent::Answer`, `Convert`, `Status`, `Plot` and
`Reset`.

The examples are written for the table: each names its own columns (a measure, `area…`
first, and a grouping, a `class` column first), and its answer's card offers a plot of it: a
button that sends `ConsoleEvent::Plot { kind, mapping }`. A plot never opens on its own. An app can still give its own text
(`ConsoleView::example`).

## Plots of a table: `kitchen_plot::catalog` and `kitchen_plot::table`

Every app lists the same plots. `catalog::PlotKind` is the list (38 kinds by family:
distribution, correlation, ranking, part of a whole, evolution, flow), each with its name, hint
and the columns it takes by role (`inputs()`: X, Y, Z, Groups, Columns). An app draws its plot
pickers and column fields from it; nothing else lists plots.

`table::resolve(kind, &chosen, &columns)` fills the inputs not chosen (a number column named
`area…` first; `class` for plots that compare groups), and `table::chart(kind, &mapping,
&columns, &rows, &ink)` draws the ones kitchen-plot draws live (`PlotKind::drawn_live()`):
histogram, density, ECDF, box, violin, bar (mean ± 95 % CI, or the rows per group), scatter,
hexbin, 2-D density, line, time series, connected scatter, area, heatmap and correlogram.
Figures of every kind (for papers) are lienzo's.

## The project's Python environment: `kitchen_services::python_env`

Scripts, the Console and Python steps run in the first of:

1. the environment attached to the project (Settings › Python tools › **This project**; kept in
   `project.<app>.json`, any folder: a venv shared by several projects, a conda env);
2. the project's own `.venv`;
3. the one activated in the shell the app started from (`$VIRTUAL_ENV`);
4. the one chosen for **Every project** in the same section.

The app says which project is open with `kitchen_shell::python_env::set_project(Some(folder))`.

## The project folder: `kitchen_services::project`

A project is the folder its data is in. `ProjectLayout::of_data(recording, "dspk")` names its
places; the app never builds these paths itself:

| Place | What |
|---|---|
| `project.<app>.json` (`project.dspk.json`, `project.lucem.json`) | beside the data: the data files and every result the work made, paths relative to it; opening it loads everything listed |
| `results/` | what the work makes, unless the user picks another folder (`results_dir`) |
| `.<app>/session.json` | the app's session |
| `.<app>/cache/` | what can be made again (indexes, pyramids, video proxies), git-ignored |

`ProjectFile` reads and writes the project file: `record_data`, `record_result` (a `ResultFile`:
path, kind, the files it came from, the app that made it, when), `forget_result`, `results_of(kind)`.
The app's own keys share the file and are kept. Raw data is never written: derived data goes
beside it.

## Keys shown while Ctrl is held: `kitchen_ui::widgets::key_hint`

A control with a key shows it as a chip while the command modifier is held (Ctrl; ⌘ on macOS)
and the window has focus, and hides it when it is let go: `key_hint(key, window, cx)` keeps the
chip's space, so nothing moves. `set_show_keys(ShowKeys::Always, cx)` keeps chips shown. The
shell frame redraws on the modifier for every app on it and shows each workspace button's key
over its corner while Ctrl is down; a view outside the frame wraps its root in
`redraw_on_modifiers`.
