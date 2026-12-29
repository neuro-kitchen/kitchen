---
title: Panels as scripts
description: "How to write a panel for a neuro-kitchen app: a folder with a panel.json and a main.js."
---

A panel is a folder with two files. `panel.json` says what it is called and which calls it makes;
`main.js` draws it. The app draws it natively beside its own screens, and loads it again when you
save a file. Your work is in the app, not in the panel, so changing or breaking a panel loses
nothing.

```sh
kitchen-panels new open-files --in ~/.config/<app>/panels   # one that works
kitchen-panels types ~/.config/<app>/panels/open-files      # completion in your editor
kitchen-panels check ~/.config/<app>/panels/open-files      # what is wrong, with file and line
```

The app finds it at once: open it from View > Side panels.

## A complete one

`panel.json`:

```json
{
  "id": "open-files",
  "title": "Open files",
  "icon": "file-text",
  "hint": "The open documents: who changed each last, undo and save",
  "sides": ["right", "left", "bottom"],
  "calls": ["docs", "subscribe", "doc.undo", "doc.save"]
}
```

`main.js`:

```js
// The open documents, whatever their kind: who changed each last, with undo and save.
import { View, div } from "gpui-kit";
import { h_flex, v_flex, Button } from "gpui-base";
import { ask, colors, next, save, undo, watch } from "kitchen";

export default class OpenFiles extends View {
  // State is set here, not in class fields
  init(_props, cx) {
    this.docs = new Map(); // by id: { info, by }
    this.message = "Reading…";
    cx.spawn(async (cx) => {
      try {
        const { docs } = await ask("docs");
        for (const info of docs) this.docs.set(info.doc, { info, by: null });
        this.message = null;
        cx.notify(); // draw again: what is shown changed
        await this.follow(cx);
      } catch (error) {
        this.message = error.message;
        cx.notify();
      }
    });
  }

  // Waits for what anybody does: this panel, the app's own screens, an agent
  async follow(cx) {
    const events = await watch({ all_docs: true });
    for (let event; (event = await next(events)); ) {
      if (event.changed !== "doc") continue;
      const { info, by, edits, closed } = event;
      if (closed) this.docs.delete(info.doc);
      else this.docs.set(info.doc, { info, by: edits.length ? by : this.docs.get(info.doc)?.by });
      cx.notify();
    }
  }

  act(work, cx) {
    cx.spawn(async (cx) => {
      try {
        await work();
        this.message = null;
      } catch (error) {
        this.message = error.message;
      }
      cx.notify();
    });
  }

  button(id, text, enabled, click) {
    const c = colors();
    return Button.new(id)
      .h(24).px(8).rounded(5).items_center().justify_center().text_sm()
      .border(1).border_color(c.border).bg(c.control).text_color(c.text)
      .disabled(!enabled)
      .when(!enabled, (el) => el.opacity(0.4))
      .on_click((_event, cx) => click(cx))
      .child(text);
  }

  row({ info, by }) {
    const c = colors();
    const name = info.path.split(/[/\\]/).pop();
    return h_flex().id(`doc-${info.doc}`).gap(6).p(8).border_b(1).border_color(c.border)
      .child(v_flex().flex_1().min_w(0)
        .child(div().text_sm().text_color(c.text).child(info.unsaved ? `${name} (not saved)` : name))
        .child(div().text_xs().text_color(c.text_muted).child(by ? `${by.by}, in ${by.via}` : info.kind)))
      .child(this.button(`undo-${info.doc}`, "Undo", info.can_undo, (cx) => this.act(() => undo(info.doc), cx)))
      .child(this.button(`save-${info.doc}`, "Save", info.unsaved, (cx) => this.act(() => save(info.doc), cx)));
  }

  render(_cx) {
    const c = colors();
    const rows = [...this.docs.values()];
    const message = this.message ?? (rows.length ? null : "No document is open.");
    return v_flex().size_full().bg(c.panel)
      .children(rows.map((doc) => this.row(doc)))
      .when(message !== null, (el) => el.child(div().p(8).text_sm().text_color(c.text_muted).child(message)));
  }
}
```

## panel.json

| Field | What it is |
|---|---|
| `id` | Lower-case letters, digits, `-` and `_`. The layout and the command `panel.<id>` use it. A panel of yours replaces the app's of the same id |
| `title` | The name on its tab |
| `icon` | A Lucide icon the app has: `table`, `list-checks`, `activity`, `chart-column`, `gauge`, `tag` |
| `hint` | What it is for, in one line |
| `sides` | Where it may be: `left`, `right`, `bottom`; its own first |
| `open` | Whether it is open until it is closed |
| `calls` | Every call it makes. Any other is refused, by name |
| `form` | The form of the file and of the module `kitchen` it was written for; left out: 1. A panel of a newer one is refused with a sentence |

`kitchen-panels schema` prints the JSON Schema.

## The module `kitchen`

A script reaches the app through this module only. There are no files, network or programs. What a
call takes and answers is the app's own API in JSON ([the standard](../../reference/standard/), section
6); `ask("methods")` lists the calls of the app that is open and its kinds of document.

| Function | What it does | Lists in `calls` |
|---|---|---|
| `ask(method, body?)` | Makes a call: the app's (`curation.units`) or the runtime's | its name |
| `open_document(kind, path)` | Opens a document, the same one for everyone | `doc.open` |
| `read_document(doc)` | The document now: `{ info, body }` | `doc.get` |
| `edit_document(doc, edits, if_revision?)` | All the edits or none; answers `{ info, made }` | `doc.apply` |
| `undo(doc)`, `redo(doc)` | The last edit, whoever made it | `doc.undo` |
| `save(doc)`, `discard(doc)` | Writes the file, or throws the unsaved edits away | `doc.save`, `doc.discard` |
| `close_document(doc)` | Done with it; what a panel opened closes with the panel | `doc.close` |
| `watch({ docs, all_docs, runs, values })` | Starts watching; answers a number | `subscribe`, not for values |
| `next(watch)` | The next event, when it comes; null once ended | |
| `unwatch(watch)` | Ends it | |
| `values()`, `value(name)`, `set_value(name, value)` | What the app's screens and panels share: the selection, the open file | |
| `notify(message)` | Tells the user, in the status bar | |
| `colors()` | The app's colours, `#rrggbb` | |
| `copy(text)` | Text to the clipboard | |

The types are in `kitchen.d.ts`, which `kitchen-panels types` puts in your editor's reach.

The runtime's calls are `types`, `ops`, `pipeline.check`, `run`, `run.watch`, `run.cancel`, `results`,
`result.array`, `lineage`, `sources`, `source.describe`, `table.open`, `table.close`, `methods`, `docs`,
`doc.open`, `doc.get`, `doc.apply`, `doc.undo`, `doc.save`, `doc.discard`, `doc.close` and `subscribe`.

## Drawing

Elements come from `gpui-kit` (`View`, `div`, `uniform_list`) and `gpui-base` (`h_flex`, `v_flex`,
`Button`).

- Set state in `init`, not in class fields.
- `render` only draws: make calls in `init` or in a click, inside `cx.spawn(async (cx) => ...)`, and
  call `cx.notify()` when what is shown changed.
- An element is used once. Give what can be clicked an id that stays the same.
- Long lists are `uniform_list`: only the rows in view are drawn.
- Ask `colors()` in `render`: they follow the theme.

## When it breaks

- A saved version that does not load or draw is shown as an error with file and line, over the last
  version that worked.
- A script that never returns is stopped: after 2 s while drawing, 5 s in a click, 10 s while loading.
  The window waits meanwhile.
- Ctrl+Alt+0 (or starting the app with `--safe`, or with `KITCHEN_SAFE=1`) brings the built-in
  layout back and turns script panels off. View > Side panels turns them on again.
- `kitchen-panels check` answers 0 when nothing is wrong and 1 when something is. With
  `--methods calls.json` (what `ask("methods")` answers) it also finds calls the app does not have.

A panel is code you run. It cannot read files or reach the network, but it can make the calls it
lists, open a web address in your browser and read some environment variables. Read
`panel.json` and `main.js` before you use someone else's.

## In an app

```rust
let values = kitchen_panels::Values::default();
values.define("units", "The units selected", serde_json::json!([]));
let host = kitchen_panels::Host::new(runtime, || "ana".into())
    .folder(app_panels)       // the app's own
    .own_folder(my_panels)    // the person's
    .values(values);
self.panels = Some(kitchen_panels::Panels::open(host, &shell, cx));
```

An app that opens one project after another starts with `Host::nothing_open(who)` and calls
`panels.set_runtime(Some(runtime), cx)` when one is open.

A browser page has no script panels: the engine does not build there, and the crate is empty.
