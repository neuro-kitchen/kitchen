# kitchen-web

The runtime API from a browser page ([standard §6](../../standard/spec/06-runtime-api.md), decision
0017), compiled for WebAssembly. Built on lucem's `web_client` and dsp-kitchen's `dspk-engine-web`.

- `page`: the page's link, a `kitchen_client::Runtime`.
  - It connects to the server that served the page (`serve_info`, then `connect`): WebTransport
    (`web/kitchen-transport.js`, a stream per call, the server's certificate accepted by its hash),
    else Connect over `fetch` where UDP is blocked.
  - It pairs with a code (the page keeps `new_token()` for next time) or comes back with a token.
  - On the page's main thread, calls are awaited with `call_async` (`call_cancellable_async`: taken
    back). From a worker of a build with threads, `Runtime::call` waits for the answer.
  - `subscribe_async` gives the runtime's events, over either transport; the engine worker has none.
  - A page that closes ends its session when the browser allows it, and `close` does so for a page
    that stays. A page does not connect again by itself.
- `page::start_worker`: the page's own engine worker (`web/engine-worker.js?module=…`) for a page no
  server served. The app's module exports an `Engine` whose `answer(bytes)` is `worker::answer`
  over the app's runtime. The worker owns the GPU and takes the files the user picked
  (`set_files`) and an `OffscreenCanvas` (`set_canvas`). An engine that names a helper module
  (`helper_module()`) gets helpers (`web/helpers.js`, `web/helper-worker.js`, from dsp-kitchen's
  overview helpers): workers on the device's other cores that take its background work
  (`helper_next`, `helper_put`, `helper_failed`), sized to the device and to how fast the page is
  answered. Ship the three scripts next to each other.
- `worker`: the engine's side, plain Rust (tested natively too).
- `web/isolate-sw.js`: cross-origin isolation where a host cannot send the headers (GitHub Pages).
  A `kitchen-server` web root sends them itself.
- `web/start/`: the start page every app shares: the app's mark and name over one progress bar
  for the app's download, or a message saying why the app cannot run in this browser.
  - The app gives only `app.json`: `name`, `title`, `mark.paths` (SVG paths on an 80×80 box),
    `font` (`family`, `file`, `weight`), `colors.dark` / `colors.light` (`bg`, `fg`, `muted`,
    `accent`, `accent-2`, `glow`, `track`), `global` (the object the app reads at start:
    `{drawing, server, renderer, threads}`), `serve_probe` (the file its server answers), `scripts`
    (the app's own page scripts, loaded first), `app.module` / `app.wasm`, `help.threads`.
  - `web/start/stage.sh DIST APP_JSON` copies the page in, writes `.br` and `.gz` beside every
    `.wasm` and `.js`, and fills the module's sizes into `DIST/app.json`. A server that encodes
    sends the `.br`; on a plain host (GitHub Pages) `start.js` fetches the `.gz` and inflates it.

**Two builds.** Without threads, the default: `cargo build --target wasm32-unknown-unknown`, then
`wasm-bindgen --target web`. With threads, the page must be cross-origin isolated, and the module
is built with a nightly toolchain:

```
RUSTFLAGS="-C target-feature=+atomics,+bulk-memory" cargo +nightly build -Z build-std=std,panic_abort --target wasm32-unknown-unknown
```

The threads build is not yet tested here.

**Tested in a browser:** `tests/browser/run.sh` (and the `browser` job in CI) runs the page in headless
Chromium against `kitchen-server`'s `web_check` example:
- over WebTransport and over Connect, the page pairs, lists, runs an op (recorded as the page),
  reads a region of the Zarr result, comes back with its token, and a stranger's token is refused;
- the engine worker gets an OffscreenCanvas and answers.
