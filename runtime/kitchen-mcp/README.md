# kitchen-mcp

A runtime ([kitchen-client](../kitchen-client)) as an MCP server: an agent opens, edits and saves the
app's documents and makes the app's own calls, with no window open. Nothing is written per app: the
tools come from what the runtime says of itself (`methods`, its kinds of document, its ops).

```rust
let tools = RuntimeTools::new(local, "ana")?;
serve_stdio(tools.server("dspk", env!("CARGO_PKG_VERSION"), "Spike sorting.")).await?;
```

| Tool | When | Does |
|---|---|---|
| `docs`, `doc_open`, `doc_get`, `doc_undo`, `doc_redo`, `doc_save`, `doc_discard`, `doc_close` | the app has kinds of document | the documents |
| `<kind>_edit` (`curation_edit`) | one per kind | edits applied together or not at all; its schema has the kind's edits |
| `curation_units`, ... | one per method the app declares | the app's own call, its schema the tool's |
| `sources`, `source_describe` | always | what the folder holds |
| `ops`, `run`, `run_watch`, `run_cancel` | the app has ops | runs of one op |
| `methods` | always | every call and kind with all its schemas, answers too |

- Every call is a client's (`call_from_client`): files stay in the runtime's folder, hidden ones are
  refused. What an agent changes is recorded as made by the name given, through `mcp`.
- A refused call is a tool error with the runtime's own sentence.
- Tools that only read say so (`readOnlyHint`), so a client may run them without asking.
- When the client goes, the documents it opened are closed. One with unsaved edits stays open in the
  runtime, and is lost when the program ends.

`server` is the protocol alone (`McpServer` over any `Tools`): kitchen-chat serves an app's
commands through it.
