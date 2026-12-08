---
title: Binding to kitchen
description: "How an app plugs into kitchen v0.0.16: names, domain, ops, runner, local runtime, server, browser, frame."
---

This page follows one call from a view-model down to the GPU and back. It also names the kitchen
type at each step and the crate of the app that provides it. The names are those of kitchen
v0.0.16. `lucem-runtime` is the reference implementation, and dsp-kitchen is moving onto the same
path.

```text
 view-model ─┐   page ─┐    notebook / agent ─┐
             ▼         ▼                      ▼
        kitchen_client::Runtime  (one trait: types, ops, run, watch, wait, results, range, …)
             │                     │                                  │
   in-process: Local      over the network: kitchen_server::Remote   in a browser: kitchen_web::page
             │                     │ WebTransport / Connect / gRPC     │ or the page's engine worker
             │                     ▼                                  ▼
             │          kitchen_server::Server ── Arc<dyn Runtime> ── Local (on the server)
             ▼
   Local ── catalog (kitchen_contract::Catalog) ── store (kitchen_store::Workspace, .<px>/)
             │
             ▼  a Job on a compute worker
   <px>-runtime: Runner ──► kitchen_engine::Engine<D> ──► D: Domain (<px>-data / <px>-formats)
                                    │                     pieces: tiles / windows, with margins
                                    ▼
                         Operation<D> (<px>-pipeline) ──► <px>-ops (CubeCL) on the device
                         ScriptOp (kitchen-scripts)  ──► a Python or Rust worker, out of process
```

## 1. The app's names: `kitchen_network::set_service`

Every program first says what the app is called on the wire: the ALPN protocols, the pairing
identities, the WebTransport path (`/<px>`), the token's name, and where paired servers are
kept. Each app keeps its own names, so existing pairings keep working.

```rust
// packages/runtime/domain/<px>-runtime/src/lib.rs
pub const SERVICE: kitchen_network::Service = kitchen_network::Service {
    name: "<px>",
    alpn: b"<px>-stream/1",
    pair_alpn: b"<px>-pair/1",
};

/// Puts the app's names in place; every program calls it first.
pub fn init() {
    let ours = kitchen_network::set_service(SERVICE);
    debug_assert!(ours, "another project's service was set first");
}
```

`apps/desktop/app/src/main.rs`, `apps/desktop/web/src/lib.rs`, `apps/cli/src/main.rs` and
the Python module each call `<px>_runtime::init()` before anything else.

## 2. The data: `kitchen_engine::Domain`

The app says how its data is walked. The engine runs the ops piece by piece and never loads the
whole thing.

```rust
// packages/<px>/domain/<px>-data (the trait's use) and <px>-formats (a reader implementing it)
impl kitchen_engine::Domain for Recording {
    type Data = Value;                        // what flows on an edge: an array on the device, a table
    fn name(&self) -> &str { "<px>" }
    fn port_types(&self) -> Vec<PortType> { … }          // the contract's shared types it carries
    fn pieces(&self, graph: &Graph, margin: Context) -> Result<Vec<Piece>> {
        kitchen_engine::domain::windows(…)               // or domain::tiles for images
    }
    fn read(&self, name: &str, ty: &PortType, piece: &Piece) -> Result<Value> { … }
    fn trim(&self, data: Value, ty: &PortType, piece: &Piece) -> Result<Value> { … } // drop the margin
    fn write(&mut self, name: &str, ty: &PortType, piece: &Piece, data: Value) -> Result<()> { … }
    fn finish(&mut self) -> Result<()> { … }             // join what crossed piece borders
    fn exchange(&self) -> Option<&dyn Exchange<Value>> { … } // arrays ↔ files, for script ops
}
```

## 3. The ops: `kitchen_engine::Operation`

Each op is described to the contract (`OpSpec`: version, ports, parameters, margin), and it runs
on a `Call` that carries its inputs and parameters for one piece. The description is the
contract's, and the work is done by `<px>-ops`.

```rust
// packages/<px>/domain/<px>-pipeline
impl Operation<Recording> for Bandpass {
    fn spec(&self) -> &OpSpec { &self.spec }
    fn margin(&self, params: &BTreeMap<String, ParamValue>, d: &Recording) -> Context { … } // filter taps
    fn run(&self, mut call: Call<'_, Recording>) -> Result<BTreeMap<String, Value>, String> {
        let x = call.take("signal")?;                    // inputs by port name
        let low = call.number("low")?;                   // parameters, checked, defaults filled
        Ok([("signal".into(), <px>_ops::filter::bandpass(x, low, …)?)].into())
    }
}

pub fn catalog() -> kitchen_contract::Catalog { … } // every op's OpSpec, by family
```

Script ops need no code in the app. `kitchen_scripts` reads `.<px>/ops/*.py` and `*.rs`,
checks them in a separate process, and runs them as `ScriptOp`, an `Operation` like any other.

## 4. The runner: `kitchen_client::Runner`

`Runner` is the one trait the app implements for its runtime. It runs a `Job` on a compute
worker: a pipeline or one op, its inputs (source name → file), its parameters, and an empty
output folder.

```rust
// packages/runtime/domain/<px>-runtime
impl kitchen_client::Runner for PxRunner {
    fn run(&self, job: &Job, cancel: &Cancel, progress: &mut dyn FnMut(usize, usize))
        -> Result<Vec<Produced>, String>
    {
        let mut domain = Recording::open(&job.inputs["recording"])?;
        let engine = kitchen_engine::Engine::new(&domain);   // with the app's ops registered
        engine.run(&graph, &mut domain, &cancel, &mut |p| progress(p.done, p.pieces))?;
        // what it wrote into job.out_dir
    }
    // optional: sources, describe, source_range, preview, table_open/range/close, app_call
}
```

## 5. The in-process runtime: `kitchen_client::Local`

`Local` is the `Runtime` on this computer. It holds the catalog, keeps results and run records in
`<folder>/.<px>/` (kitchen-store), reuses identical runs, and runs jobs on its workers.

```rust
pub fn local(folder: &Path, target: ComputeTarget, workers: usize) -> Result<Local, RuntimeError> {
    let scripts = scripts(folder);                               // kitchen-scripts
    let catalog = catalog_with(&scripts);                        // <px>-pipeline's + the scripts'
    let runner = Arc::new(PxRunner::new(target, folder, scripts));
    Local::new("<px>", catalog, folder, runner, workers)
}
```

The desktop's view-models hold an `Arc<Local>` and call it through the `Runtime` trait. A test
does the same without a window.

## 6. Serving it: `kitchen_server::Server`

The same `Local`, served. The server has its own certificate authority in `.<px>/authority`,
clients pair with a one-time code (SPAKE2) or come back with a token, and every call is one
stream.

```rust
pub fn bind(options: &ServeOptions, target: ComputeTarget) -> Result<(Server, Arc<Authority>), String> {
    init();
    let runtime: Arc<dyn Runtime> = Arc::new(local(&options.folder, target, options.workers)?);
    let authority = Arc::new(Authority::open_or_create(&options.folder.join(".<px>/authority"))?);
    let http = if options.bind.ip().is_loopback() { Http::Plain } else { Http::Authority };
    let server = Server::bind(
        ServerOptions { bind: options.bind, names: …, server_name: …, http, web_root: options.web_root.clone() },
        authority.clone(),
        runtime,
    )?;
    Ok((server, authority))
}
```

The CLI's serve command calls this (`<px> serve` in kitchen-template, `lucem runtime`, `dspk net
serve`). `kitchen_server::admin` covers the running state, the
pairing code shown once on a terminal, and the computer's name.

## 7. Calling a server: `kitchen_server::Remote`

On the other side, `Remote` is the `Runtime` trait over a session, so a desktop calls a paired
server exactly as it calls `Local`. `kitchen_server::remotes` keeps the paired servers in
`~/.config/<px>/servers/` and pairs with a code or a link. The desktop's
`runtime/src/platform/desktop_remote.rs` wraps it.

## 8. In a browser: `kitchen_web`

- **Served by a server:** `kitchen_web::sign_in::sign_in` (the link's code, the kept token, or a
  form), then `kitchen_web::page::PageLink`, a `Runtime` over WebTransport with Connect as the
  fallback. `runtime/src/platform/web_remote.rs` wraps it.
- **Alone (GitHub Pages):** the page starts its own engine worker. `<px>-engine-web` answers the
  same calls with `kitchen_web::worker::answer(runtime, bytes)` on the files the user picked.
- **The page:** `kitchen-web/web/start/` is the start page every app shares, branded by the app's
  `app.json`. `stage.sh` puts it into the app's built `dist/`.

## 9. The frame

The desktop and web binaries draw the same views. See [MVVM](../mvvm/) for `ShellSpec`, the
command registry, `PipelineHost` and the shared workspaces.

## Checklist for a new app

1. `<px>-runtime`: `SERVICE`, `init()`, the `Runner`, `local()`, `serve::bind()`.
2. `<px>-data` and `<px>-formats`: the `Domain` for each kind of source.
3. `<px>-pipeline`: an `Operation` and an `OpSpec` per op, and `catalog()`.
4. `apps/desktop/runtime/src/platform/`: `desktop.rs`, `desktop_remote.rs`, `web.rs`,
   `web_remote.rs`, all with the same names.
5. `apps/desktop/views/src/app/setup.rs`: `ShellSpec`, the registry, a `PipelineHost`.
6. `apps/cli`: serve, pairing, `run`.
