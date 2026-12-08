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

## Code on the table: `kitchen_editor::table_code`

`TableCode` is a pane the app places under a table. A step runs on the rows shown, and its answer
is the table shown next. Steps are kept, opened again, and exported as one script.

| Language | The rows are | The answer |
|---|---|---|
| Python | `df` (a Polars frame when Polars is installed) | `result`, or `df`; `send(table, "name")` sends any other table |
| Rust | `df: Table` | `df`; `send(&table, "name")?` |
| SQL | the table `t` (kitchen-dataframe's SQL step, feature `sql`) | the query's rows |

The app implements `TableCodeHost` (`rows`: the rows shown; `export_path`: where an export goes),
can replace the examples with its own column names (`TableCode::example`), and shows each answer
when it gets `TableCodeEvent`.

## The project's Python environment: `kitchen_services::python_env`

Scripts, the Console and Python steps run in the first of:

1. the environment attached to the project (Settings › Python tools › **This project**; kept in
   `project.json`, any folder: a venv shared by several projects, a conda env);
2. the project's own `.venv`;
3. the one activated in the shell the app started from (`$VIRTUAL_ENV`);
4. the one chosen for **Every project** in the same section.

The app says which project is open with `kitchen_shell::python_env::set_project(Some(folder))`.
