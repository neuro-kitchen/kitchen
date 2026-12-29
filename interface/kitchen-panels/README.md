# kitchen-panels

Panels of a neuro-kitchen app written as scripts and drawn natively. A panel is a folder with a
`panel.json` and a `main.js`; it reaches the app only through its runtime
([kitchen-client](../../runtime/kitchen-client)), with the calls it lists and no others.

```sh
kitchen-panels new <name>          # one that works
kitchen-panels check <folder>      # what is wrong, with file and line; 0, 1 or 2
kitchen-panels types <folder>      # completion for main.js in an editor
```

The guide is [Panels as scripts](https://neuro-kitchen.github.io/kitchen/apps/panels/).

The engine is gpui-shell, which is young: it is pinned, and no type of it is in this crate's API.
For a browser the crate is empty.

Licensed under MIT or Apache-2.0, at your option.
