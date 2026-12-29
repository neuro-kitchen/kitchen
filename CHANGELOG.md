# Changelog

All notable changes to kitchen are written here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions follow
[Semantic Versioning](https://semver.org/) once releases start.

## [Unreleased]

### Added

- **kitchen-shell: `closing`.** An app registers what is unsaved (`closing::register`); the close
  button, the system's close request and Quit then ask: Cancel, Close without saving, Save and close.
- **kitchen-contract: `Pipeline::version_key`**: the hash of what decides a pipeline's numbers.
- **The core API: documents, events, views, methods** (`runtime.proto`, standard §6.4 to §6.7;
  additions only). An app registers its kinds of document (`Kind`, `Document`); the runtime keeps the
  open ones, with revisions, undo and who made each edit, and everyone who opens one works on the same.
  `subscribe` tells of changes to documents and runs as they happen; `source.view` answers what a
  screen shows; `methods` describes an app's own calls with JSON Schemas. In process (`Local`), over
  WebTransport (`Remote`), and over gRPC, gRPC-Web and Connect (`Watch`).
- **kitchen-client: `conformance`** (feature): the standard's rules as tests, for any runtime.
- **A lost connection is not a goodbye** (standard §6.5). The server keeps a lost client's documents
  open for `ServerOptions::grace` (10 minutes), undo included; one that leaves is done at once.
  `Reconnecting`: a `Remote` that comes back by itself, to the same documents and subscriptions. A
  call that changes something is never sent twice.
- **`doc.discard`** throws a document's unsaved edits away (`Documents::discard`).
- **kitchen-web**: pages subscribe to changes and cancel calls.
- **kitchen-mcp** (new): the core API as MCP tools, so an agent works on the same documents, runs and
  views as the open app. kitchen-chat's own MCP server is this one now.
- **kitchen-panels** (new): side panels written as scripts, reloaded when their file is saved. A script
  reaches the app through the calls its `panel.json` lists and nothing else; one that fails or never
  ends is stopped and the app goes on (`--safe` starts without them). `kitchen-panels check` and
  `types` for whoever writes one. The script engine (gpui-shell) is behind this crate alone.
- **kitchen-shell: layouts** kept in a file, and places for panels an app does not know beforehand.
- **kitchen-client: an app's own work as runs** (`Runner::app_start`, `AppRun`): the runtime starts it,
  tells how far it is, cancels and records it. `Limit` keeps a client to the files it may name.
- **`Change::Overview`**: a stored overview of a signal, told as it is made.
- **kitchen-contract: op versions** (`OpSpec.version`, `versions`): what each version changed. A
  manifest's file has a form version, and a newer one is refused, not guessed at.
- **kitchen-server: the view asked for last is sent first** (`SourceView.order`).
- A call no longer wanted is cancelled (`call_cancellable`, a reset stream, a lost session), and the
  runtime stops working on it.

### Fixed

- **A chart was empty until something else drew it again** (`ChartView`), and a video kept its old place
  after its view changed size: both asked for another frame during one, which GPUI ignores.
- The app's keys did nothing once the view that had the keyboard was gone.
- Connecting to a server failed about once in 500 times ("connection closed by peer: 261"): `Remote` tries
  again when the handshake was garbled (wtransport's issue 331).
- **kitchen-client: a pipeline's results were reused after a built-in or tool op changed.** The run
  key now holds the version of every op that leads to an output, and no longer changes when a node is
  moved or renamed.
- **kitchen-server: a dropped `Remote` tells the server.** Its threads stopped before the close was
  sent, so the server kept the session, and its calls, until it timed out.

## [0.0.18] - 2026-12-28

### Added

- **kitchen-stream: clock drift.** `ClockSample.at_ns`; `ClockEstimate::fit()` → `ClockFit`
  (offset, rate in ppm, residual) by least squares over the quieter half of ten minutes of
  exchanges; `device_time` / `client_time`. A 20 ppm drift through 5 ms of queueing is found
  within 0.5 ppm (test).
- **kitchen-stream: `shm`** (feature, Unix): a broadcast ring of frames in shared memory for
  programs on the same machine (seqlock slots; readers at their own pace, losses counted, never
  a torn frame); `datagram::encode_into`, `datagram::whole_header`.
- **kitchen-views: live H.264** (feature `h264`). `video::live::LiveVideo` decodes compressed
  frames as they arrive, on a thread of its own, into a ring of recent frames within a byte
  budget. Pushing never waits. After any loss (decoder behind, a gap on the way, a failed frame)
  it drops until the next keyframe, so no smeared pictures, and says so (`LiveStats`).
  `LiveVideoView` draws the newest frame, or holds one from the ring, with size, rate, drops and
  decode latency in its status line.
- **`kitchen-stream`** (runtime): live frames for every app, moved from dsp-kitchen's
  `dspk-stream`. A `Frame` delivered reliably, with a per-frame deadline (a QUIC stream each,
  cancelled when late), or as QUIC datagrams (sliced to the packet size, reassembled, incomplete
  frames dropped after the deadline); QUIC settings for a lab network; socket options (busy
  polling, buffers) that report what the kernel refused; the clock offset between two
  machines; video as data with no drawing: an MP4's H.264 as access units for streaming, JPEG XS,
  Vulkan Video support per GPU. Each part is a feature (`quic`, `socket`, `mp4`, `jpegxs`,
  `vulkan`, `full`); with none it builds for the browser. Changed on the way, each with a test:
  one receiver per connection (`quic::Incoming`: one-way streams are tagged, frames handed to
  their stream's receiver; dspk-stream's subscriptions read every stream and datagram of the
  connection and lost each other's frames); a 52-byte datagram header with the whole 64-bit
  sequence (it was cut to 32); a frame needing more than 65 535 datagrams refused (`TooLarge`;
  it was cut silently); reassembly bounded by a largest frame; no ECN `ECT(1)` mark (quinn sets
  each packet's ECN itself, and RFC 9331 wants a scalable congestion control for it); socket
  buffers read back (the kernel caps them without an error). Checked bit for bit: every field
  at its extremes over datagrams and a real QUIC connection; MP4 access units against ffmpeg.
- `kitchen-views::live_ring`: the last seconds of a live signal for drawing (min/max blocks).
  Fixed on the way from dsp-kitchen's `UiRollingRing`: samples after a gap keep their place,
  empty and all-NaN columns read as nothing (not 0), −∞ is an extreme, NaN is never counted in
  the histogram, and the block still filling is counted.

### Fixed

- **kitchen-stream: reassembly copies each slice once**, straight to its place in the frame's
  buffer (it kept a buffer per slice and joined them byte by byte); measured in
  `what_reassembly_costs_before_and_now`.
- `ProjectLayout::of_data`: data in a project's `results/` (a Write output being sorted) belongs
  to that project, so its results go beside it, not in `results/results/`. A data folder named
  `results` with its own project file stays its own project.

### Changed

- **The web apps' start page is one progress bar** under the app's mark and name: the rows of
  checks, the megabytes and Skip are gone. A graphics check that hangs is given 3 s when WebGL2 can
  draw. Messages show only when the app cannot run. `app.json`'s `engine_label` is no longer read.
- **GPUI 0.3.0 from its own repository** (zed-industries/gpui), through gpui-kit 1.2.0, instead of
  the gpui-pre snapshots; every other dependency at its latest stable version.

## [0.0.17] - 2026-12-10

### Added

- **Video at the exact frame, answering in under a millisecond** (`kitchen-views` video):
  - A packet index on open (`VideoIndex`: every frame's own timestamp, keyframe and byte
    position; cached in the app's cache folder): frames are numbered by their times, never the
    nominal rate, and a jump decodes from the keyframe before it. Tested: a frame reached by a
    jump is byte-identical to the frame reached in order.
  - The view shows the best picture it has at once and better ones as they come: a thumbnail
    (`video::thumbs`, every frame small in memory), the proxy's frame (`video::proxy`, feature
    `h264`: the video re-encoded once as H.264 with every frame a keyframe, beside the project;
    0.93 ms a jump on the 119 fps fixture), then the original's exact frame once the cursor
    rests. The status line says `preview` or `proxy` when it is not the original's frame
    (`VideoView::use_proxy`, `VideoView::shown_quality`, `Quality`).
  - Each decoder runs on a thread of its own, so video never waits behind other background
    work; frames are decoded ahead on both sides of the cursor, and ahead while playing.
- **Trace lanes over kitchen-scene-store** (`kitchen-views` feature `store`, `StoreTraces`), and
  the `tandem` example: a project folder's NWB Zarr recording and video on one clock.
- **NWB Zarr series read in their units** (`kitchen-scene-store` `ZarrSignal`): an
  ElectricalSeries' rate from `starting_time`, its axes from `_ARRAY_DIMENSIONS`, volts shown in
  µV; `Store::series_shape`.
- **Key chips show while Ctrl (⌘) is held** (`kitchen-ui` `key_hint`, `ShowKeys`; the shell frame
  shows each workspace's key over its button while Ctrl is down).

### Changed

- **One project file per app, with its results** (`kitchen-services::project`): `project.<app>.json`
  (`project.dspk.json`, …) beside the data replaces `project.json`. It lists what the work made
  (`ResultFile`: path, kind, the data it came from, made by, when; `record_result`,
  `forget_result`, `results_of`), paths relative to the project, and `results_dir` when the user
  keeps results elsewhere. The app's own keys share the file and are kept (`ProjectFile::app`).

### Fixed

- **Video through ffmpeg 9 opens again**: `-vsync` was removed there; `-fps_mode passthrough`.
- **Zoomed in past the pyramid, a redraw no longer decodes its chunk again** (`ZarrSignal` keeps
  decoded chunks): 130 ms → 2.9 ms a redraw on a gzip NWB recording, 385 channels.

- **A long option in a dropdown ends in "…" inside its row** (`kitchen-ui` `MenuSelect`): a long
  preset name in the Pipeline Inspector widened its row and spilled over the label.
- **The release can publish every crate again:** `kitchen-ui`'s `kitchen-table` dev-dependency is
  path-only (the dev-dependency cycle stopped `cargo publish --workspace` for 0.0.16).

## [0.0.16] - 2026-12-09

### Added

- **Dedicated table surface (`interface/kitchen-table`) and renamed `data/kitchen-dataframe`**:
  `data/kitchen-table` is renamed to `data/kitchen-dataframe` (and gains `parse_filters`); the
  interactive GPUI table moves out of `kitchen-ui` into `interface/kitchen-table` with modular
  files (<350 lines each), `DataFrameRows`, row/cell color rules (`RowColorizer`), header context
  menu, and async cached row thumbnails (`ThumbnailProvider`, `ThumbnailState`).
- **Computers pair on the session** (`kitchen-network`, `kitchen-server`): `WebHello::PairCertificate`
  and `Remote::pair_certificate`: SPAKE2 with the code, the computer's own key, a certificate the
  authority signs, and the same session let in as the new client. No pairing port.
- **Pairing links** (`kitchen-network::pair::PairLink`): one line with the address, the code and the
  certificate's hash (`https://host:port/#pair=…&cert=…[&at=…]`); the code stays after `#`, never
  sent to a server.
- **Admin commands' core** (`kitchen-server::admin`): `show_secret` (a terminal or a new private file,
  never a log), `ask_secret`, `computer_name`, `Running` (`serve.json`: where a running server is, for
  a whole link; `keep`/`RunningGuard` and `remove` clean it up on shutdown) and `pairing_text`.
- **Paired servers** (`kitchen-server::remotes`): kept per app in `~/.config/<app>/servers/`, pairing
  by link, enrolled identity files, one shared session per address.
- **Page sign-in** (`kitchen-web::sign_in`): the link's code (taken out of the address bar), the kept
  token, then the app's form or `prompt()`.
- **Page files** (`kitchen-web` `web/files.js`): picking files and folders, drops
  (`kitchenFiles`); staged and loaded by the start page with `kitchen-transport.js`.
- **Threads on every target** (`kitchen-threads`, from dsp-kitchen's view pool): rayon on a desktop or
  a server, a pool of web workers in a page built with threads, one thread elsewhere; `run`, `join`,
  `map`, `threads`.
- **The start screen** (`kitchen-shell::home`): `Home`, `HomeAction`, `HomeList`, `HomeEntry`; one
  start screen for every app.
- **Code on the table** (`kitchen-editor::table_code`): `TableCode` and `TableCodeHost`: Python,
  Rust and SQL steps on the rows shown, kept, opened again and exported as one script.
- **The Code workspace**: folders in the scripts tree; a dock under the editor with Output and
  Console; **+** makes a script, Save shows in the tab while there are unsaved edits; a new script
  left as its template is not kept; the language servers page (Programs › Language servers),
  inline completions, stubs, Console tables; SQL highlighting.
- **The project's Python environment** (`kitchen-services::python_env`): attached to the project
  (Settings › Python tools › This project), then its `.venv`, `$VIRTUAL_ENV`, then the one for every
  project.
- **The project folder** (`kitchen-services::project::ProjectLayout`): `project.json`, `.<app>/`,
  `results/`, the same in every app.
- **SQL steps** (`kitchen-dataframe`, feature `sql`): through DataFusion.
- **Opening windows** (`kitchen-ui::window`): `open`, `open_then`, `ready` for gpui-kit 0.13's
  windows that open on a later turn of the event loop.
- **Live plots** (`kitchen-plot`), **time** (`kitchen-time`), **the scene** (`kitchen-scene`) and
  **the scene store** (`kitchen-scene-store`); in `kitchen-views`, the time panel, plot and frame
  views, one selection and blueprints. Densities, quantiles, bandwidths, ECDF and bin counts come
  from kitchen-math.
- **The Pipeline workspace**: Add output in the inspector; `PipelineHost::source_editor`.
- **The frame** (`kitchen-shell`): Settings in groups with setting rows and Help links; the
  Programs window; the menu row names the workspace and holds its controls.
- **`kitchen-ui`**: `RangeInput` (the part of a recording to work on), `key_chip`.
- **`kitchen-downloads`**: installed versions, offline verify and remove of a released program.
- **The documentation site** (`docs/`, Starlight): Learn, Building an app, Views and plots,
  Reference.

- **Helpers for an engine page's background work** (`kitchen-web` `web/helpers.js`,
  `helper-worker.js`): plain workers beside a single-thread engine (CubeCL in the browser cannot
  run with threads); the engine hands units out (`helper_module`, `helper_next`, `helper_put`,
  `helper_failed`), their number follows the page's answer times. The engine worker calls
  `_initialize` once (inventory registrations on wasm).
- **`kitchen_threads::install`**: rayon code runs on this target's pool (the browser's when there is
  one), with no serial copy of it.
- **The Console on a table as a view** (`kitchen-editor::ConsoleView::for_table`): one Console
  `Session` per project (`kitchen-scripts`), shared by the Code view and every table's Console;
  examples written for the table's columns, each ending with a plot (`ConsoleEvent::Plot`);
  Convert to script; SQL cells.
- **The plot catalogue** (`kitchen-plot::catalog`): 38 kinds by family and their inputs, and table
  plots (`kitchen-plot::table`: resolve a mapping, draw).
- **The Code workspace's editor**: scripts as tabs, split right/down, breadcrumbs, a go bar,
  find/replace, code zoom, cells framed and run above/below, Problems by file, Open in editor.
- **`kitchen-xtask`**: `cargo vb | vt | vc | vr`, the build runner every repository shares.

### Changed

- **An authority issues under its CA's own name** (`kitchen-network`): read from `ca.pem`, not from
  the service this process set, so a CA made before `set_service` (or by another build) still
  chains its clients' certificates.
- **TLS configs require `set_service` in debug builds** (`kitchen-network`): building QUIC TLS
  settings before `set_service` now triggers a debug assertion instead of silently negotiating the
  default `"kitchen"` ALPN.
- **gpui-kit 0.13**: windows open on a later turn of the event loop; apps and tests open them
  through `kitchen-ui::window`.
- **Pages are served with `Referrer-Policy: no-referrer`** (`kitchen-server`).
- **A page's answers are decoded with the waiting slot's lock let go** (`kitchen-web`, from
  dsp-kitchen); `tests/framed.test.mjs` checks a large answer never holds the page for 100 ms.

## [0.0.15] - 2026-12-03

### Changed

- **TLS on aws-lc-rs** (`kitchen-network`, `kitchen-server`, `kitchen-downloads`): rustls, QUIC,
  WebTransport and downloads use the aws-lc-rs provider instead of ring, with post-quantum key
  exchange (X25519MLKEM768) first. ring stays in the browser build only.

## [0.0.14] - 2026-12-03

### Added

- **Tables that keep their view** (`kitchen-ui`): `TableView::update_data` shows new rows and keeps the sort,
  filter and selection; `set_sort` sets the sort.
- **View-only documents** (`kitchen-editor`): an app can show text beside the scripts that cannot be edited.

## [0.0.13] - 2026-12-02

### Added

- **Tables by rows** (`kitchen-client`, `kitchen-wire`): `table.open` (a table the folder holds, the
  app's steps applied: its rows and columns), `table.range` (the rows a screen shows, sorted and
  filtered by the screen's view, as Arrow IPC, compressed on the wire) and `table.close`; answered by
  an app's `Runner` (`table_open`, `table_range`, `table_close`), over every transport. A screen never
  holds the whole table.
- **Tables a page at a time** (`kitchen-ui`): `TableView::set_source` shows rows a `RowSource` gives
  (a server's, a large table's), 256 at a time off the UI thread, keeping those near the screen;
  sorting and the toolbar's filter go to the source, summaries come from the app.
- **Bigger than memory** (`kitchen-table`, feature `mapped`): a Parquet file opens with nothing
  converted and a column's file is written when first used; free disk space is checked before
  converting (`need_space`); `mapped::open_with` fills column files from any reader in pieces; steps
  on a mapped table run in batches into a `step-<hash>` folder, reused, with the Arrow engine's answers.
  A `Table` reads a mapped column on first use (`is_loaded`, `in_batches`).
- **Tables larger than memory** (`kitchen-table`, feature `mapped`): columns in memory-mapped Arrow
  files, opened on threads of their own with progress and cancel (`mapped::open` gives a `Task`: a
  future, or joined); `Cache` keeps their folder under a limit.
- **Console** (`kitchen-scripts`, `kitchen-editor`): Python kept alive and compiled Rust cells on the
  app's tables by name, columns mapped read-only, a variables list, `send(table, "name")`.
  A cell cannot read the app's channel (`input()` is an error), Stop ends a Rust compile too, long
  outputs show their end, and files left for a week are removed.
- **Rust scripts over tables** (`kitchen-scripts`): `inputs.table("table")?`, number and text columns, mapped. Python
  scripts get the same columns (`"format": "columns"`).
- **Pipeline inspector** (`kitchen-pipeline`): `PipelineHost::hides_param`.
- **An edited script runs again in a pipeline** (`kitchen-client`): its version is in the run key.
- **Table steps and engines** (`kitchen-table`): `Step` (a table change as data) and the `Engine`
  trait, with an Arrow engine on every target and a Polars one natively (feature `polars`);
  column summaries with histograms (`Table::summary`); feature `schema` for JSON Schemas.
- **The shared start page** (`kitchen-web` `web/start/`): the app's mark and name, then Drawing,
  Threads, Compute and the app's download with its progress, for every app's web build. The app
  gives `app.json` (name, mark, colours, font, its files); the download starts at once and the
  checks run beside it; Skip stops waiting on a check that hangs (a WebGPU adapter request).
  `web/start/stage.sh` copies the page into an app's build, writes `.br` and `.gz` beside every
  `.wasm` and `.js` and fills the module's sizes in; on a host that sends files as they are
  (GitHub Pages, a plain file server) the page fetches the `.gz` and inflates it, so the app
  travels compressed everywhere.
- **`kitchen_downloads::programs`**: released programs an app installs and finds (`ReleasedProgram`:
  the app, its data folder's variable, the release's base URL; install checked against the
  manifest's SHA-256 and size; locate next to the app, then the installed one), shared by
  dsp-kitchen's sorters and lucem's plugins.
- **DiffView** (kitchen-ui): split (side-by-side) mode, word-level spans on changed lines, the
  Patience algorithm for code (`Diff::code`, `DiffAlgorithm`), a snapshot timeline
  (`SnapshotRef`), review comments on lines (`DiffComment`, `DiffLineAnchor`) with self-contained
  comment context windows (`CommentContextSnippet`, `Diff::context_snippet`), and 24 px touch
  targets with icon+text hunk decision marks; gallery page and tests.
- **Recipes** (kitchen-pipeline): `RecipeEntry` gains `version` and `labels` (shown as `v1` and
  chips; `RecipeEntry::new`, `.version()`, `.labels()`); a card drags onto the canvas;
  `PipelineHost::recipes_place` shows where the person's library is.
- **Code in the browser** (kitchen-editor): scripts through a `ScriptStore`: files on the desktop
  (`FileStore`, as before), memory in the browser (`MemoryStore`, each save handed to the app);
  `CodeWorkspace::with_store(dir, store, ops, …)`. Without files there is no external editor, no
  watching and no git marks.
- **Decorated operations are nodes** (kitchen-editor): with the app's `kitchen_scripts::Options`,
  a script whose function carries `@<app>.op` is a pipeline node (its ports from the signature)
  without a `kitchen: node` header line, so "Add to pipeline" works on it.
- **`CodeWorkspace::set_async_runner`** (kitchen-editor): a run awaited on the UI thread, given the
  script's text (a page whose scripts run on its server); **`open_path`** opens a script by path
  (an app's "Open in Code").
- **ParamEditor** (kitchen-ui): numbers one level down (a script's `params`) are fields too
  (`params/limit`).

### Changed

- `Table::batch`, `to_batch` and `into_batch` return `TableResult<RecordBatch>`: a column may be read
  from disk.
- `RecipeEntry` has two more fields: build it with `RecipeEntry::new(...)`.
- clippy 1.100's suggestions applied (no behaviour change).

### Security

- A paired client names only files in the served folder: run sources, previews, exports, tables
  (`Runtime::call_from_client`, `for_clients`). Hidden files (the server's keys, its store, scripts)
  are refused, and an export makes a new file only. Before, a client with control could name any file.

### Fixed

- **Large answers over WebTransport** (`kitchen-web`): the page copied everything received so far at
  each piece of an answer, on its main thread (tens of MB froze it for seconds); now it does not.

## [0.0.12] - 2026-12-01

### Added

- **`kitchen-table`** (`data/kitchen-table`, published): one table for lucem, garnish and
  dsp-kitchen, on Arrow arrays (arrow-rs 60.2), on native and on `wasm32-unknown-unknown`
  (dsp-kitchen plan 52, "Tables"):
  - `Table`: a `RecordBatch` and each column's role (measure, group, id), unit and label, kept in
    the Arrow field metadata so Parquet carries them; `values`, `labels`, `text`, `groups`,
    `axis_label`, `stats` (garnish's table);
  - `TableView`: each cell's text and number, typed filters (`> 10`, `10..50`, `= Tumor`,
    `!= Tumor`, text), search, sort, CSV out and in (lucem's table view);
  - `order` and `rows_in_order`: the row order a view asks for, as indices (dspk's table);
  - Parquet from and to bytes everywhere and files off wasm; Snappy by default; on wasm the
    pure-Rust codecs (Snappy, gzip, LZ4, Brotli), off wasm zstd too;
  - two engines behind one API: arrow compute kernels always (sort, filter, take, casts,
    summaries), and with the `polars` feature (native only; Polars 0.55.2) `query`, `group_by`,
    `join`, `to_polars` / `from_polars` through the Arrow C Data Interface (zero-copy for numbers;
    text as views over the same bytes).
- **The kitchen-ui table's options**, each off by default (today's table unchanged):
  `TableOptions` (summary open, folded or off; single or multiple row selection, reported as
  `TableEvent::RowsSelected`; a toolbar line with a filter menu on one text column and the row
  and selection counts, `TableEvent::FilterChanged`; compact), row marks
  (`TableView::set_row_colors`), bar cells (`Column::bar`, `Column::bar_range`), and
  `TableStyle` (density, stripes or grid lines, header style, mono or proportional numbers and
  text, selection and hover colours, bar colour; its default follows the theme). Plain functions
  for tests and other front ends: `view_order`, `distinct_text`, `click_selection`. With the
  `kitchen-table` feature, `TableData::from_table` and `TableData::roles_of` feed it a
  kitchen-table table.
- The gallery's **Table** page: a sorting's units (row marks, label filter, selection, amplitude
  as bars, summary folded) and a compact "Similar units" list; its headless test.

### Changed

- **The `contract/` layer is `data/`** (folder and `kitchen.toml` layer): it holds
  kitchen-contract and kitchen-table. Crate names are unchanged; `runtime.proto` is at
  `data/proto/`.
- kitchen-ui: `Column` has a `bar` field, and `TableEvent` two more variants (code that builds a
  `Column` literally or matches `TableEvent` exhaustively changes); table rows have the id
  `<table id>-row-<position>`.

## [0.0.11] - 2026-12-01

### Added

- **The Pipeline workspace takes what dsp-kitchen's canvas had** (dsp-kitchen plan 50, batch K1),
  each through a `PipelineHost` method with a default, so an app that does not use it changes
  nothing:
  - cards with the operation's parameters as rows (`CardStyle::Params`): numbers dragged to step
    them (by a hundredth of their range, or by their size) or clicked to type one, choices from a
    menu, switches; at most four rows and "+N more";
  - dots flowing along the edges into a running node, off with `reduced_motion`;
  - a left pane with **Layers** (the graph as a tree per source, folding) and **Recipes**
    (`recipes()`: this project's, built in, the person's library; Apply; the nodes that use one);
  - **presets** of an operation's parameters in the inspector (`presets(op)`);
  - the app's own **parameter editor** in the inspector (`param_editor`: dsp-kitchen's channel
    table);
  - an operation's **help** in the inspector (`op_help`: links to its docs, source and GPU kernel,
    and its Markdown explainer);
  - the tool bar **docked** at the top, bottom, left or right (`ToolbarDock`, Pipeline › Tool
    bar), and under 760 px the side panes **float** over the canvas;
  - **shown and written outputs** (`output_kind`: `view:<id>` is shown in a view, not written).
- `examples/pipeline_gallery.rs`: the workspace on a dsp-kitchen-shaped catalog (band-pass, notch,
  CAR, remap, crossings, a view and a written output); `tests/gallery.rs` drives it headless.
  `scripts/check-all.sh` stage B tests kitchen-pipeline.

## [0.0.10] - 2026-11-29

Kitchen follows the standard (phase 2): the contract, the runtime and the interface, in layers.

### Published

- On crates.io from this version: `kitchen-contract`, `kitchen-downloads`, `kitchen-services` and
  `kitchen-tools` (kitchen-shell depends on them), with `kitchen-ui`, `kitchen-views` and
  `kitchen-shell`. The other crates come from the git tag.

### Changed

- **Compute is its own repository** (decision 0018):
  [kitchen-compute](https://github.com/neuro-kitchen/kitchen-compute), with its history.
  `compute/` leaves kitchen, and the workspace takes `kitchen-compute` from its `v0.0.1` tag;
  CubeCL is no longer a dependency of kitchen. Compute's tests (the CPU backend, the GPU) and the
  GPU porting spec (#51) are there; `scripts/check-all.sh` keeps stages A and B. The Colab
  notebook is removed: GPU tests run on a machine with a GPU.
- **Compute is a layer of its own** (decision 0018): `kitchen-compute` moves to `compute/`, below
  the contract, ahead of its own repository. CUDA, wgpu and the CPU are called *backends* there
  (`configure_backend`; `<PREFIX>_BACKEND` and `<PREFIX>_TEST_BACKENDS`, the older `_RUNTIME`
  names still read); "runtime" is kept for kitchen's back end.
- **Three layers** (phase 2, step 1: moves only): the crates live in `runtime/` and `interface/`,
  with `contract/` for the contract crate to come; `cargo xtask check-layers` checks in CI that
  dependencies point down only (`kitchen.toml`), with one known exception (`kitchen-plugin`'s
  Settings page on `kitchen-ui`).
- **Renamed** (not on crates.io): `kitchen-net` → `kitchen-network`, `kitchen-hub` →
  `kitchen-downloads`, `kitchen-code` → `kitchen-editor`, `kitchen-agent` → `kitchen-chat`. The
  editor's action namespace (`kitchen_code::…`, used by key bindings) is unchanged.
- **The standard** moved into `standard/` (decisions 0014–0016).

### Added

- **The runtime API from a browser page** (`kitchen-web`): the page's link to the server that
  served it, over WebTransport (through `web/kitchen-transport.js`) or Connect over `fetch` where
  UDP is blocked, pairing or coming back with a token, a `Runtime` like any other; the page's own
  engine worker (`web/engine-worker.js`) with the files picked and an `OffscreenCanvas`; the
  isolation service worker. `kitchen-server` serves `/kitchen-serve.json`, a web root
  cross-origin isolated (for a build with threads), and `Session/Welcome` for Connect. Tested in
  headless Chromium in CI. `kitchen-client`'s in-process runtime is left out of WebAssembly builds.
- **Who gets into a server** (`kitchen-server`): a computer with a client certificate from the
  server's authority comes in by it (mutual TLS) on WebTransport and on TCP, as it does over QUIC
  (`Remote::connect_with_certificate`, `WebHello::Certificate`); pages still come in by token or
  code. Pairing with a code also works over HTTP (`Pairing/Start`, `Pairing/Finish`), where UDP is
  blocked. Answers that steer (a run's state, lists, cancel) go before bulk ones (a result's
  bytes, regions) on a session.
- **Stored results read by range** (phase 2, step 4e): `result.array` (a Zarr folder's array: element
  type, shape, chunk shape) and `result.range` (a region of it, little-endian in C order) in the
  client, on the wire (an `ArrayInfo`, and the region as a `Chunk`, raw, lz4 or zstd as asked) and so
  on every transport; `kitchen-store::arrays` reads Zarr v2 and v3, sharded or not (zarrs, as
  dsp-kitchen). A folder is never read whole; a region is at most 48 MiB.
- **The runtime API on TCP** (`kitchen-server`, phase 2, step 4d): the same calls over Connect
  (protobuf, or JSON by protobuf's mapping), gRPC over HTTP/2 and gRPC-Web, on the WebTransport
  port's number: one unary method, `kitchen.runtime.v1.Runtime/Call` (now in `runtime.proto`), the
  token as a bearer header. Plain HTTP on loopback only, else TLS from the server's authority.
  Checked with Python's grpcio; `--example serve` runs a demo server.
- **The runtime API served** (`kitchen-server`, phase 2, step 4c): a WebTransport endpoint over
  HTTP/3 answering the calls with any `Runtime`, as lucem-stream serves its pages: its own 14-day
  certificate told by its hash, a token or a pairing code on the session's first stream, then one
  stream per call answered concurrently on a blocking pool. The server records the person it let
  in; running, cancelling and exporting need control (`RuntimeError::Forbidden` otherwise).
  `Remote` makes the same calls from a program, as a `Runtime`. Example 01 runs through it.
- **The runtime API on the wire** (`kitchen-wire` and `contract/proto/kitchen/runtime/v1/runtime.proto`,
  phase 2, step 4b): the calls and answers as protobuf (package `kitchen.runtime.v1`), documents as
  their JSON inside (dsp-kitchen's convention), data chunks for arrays (raw, with dtype, shape,
  region and level) and tables (Arrow IPC), lz4 or zstd per chunk in pure Rust, and
  dsp-kitchen's framing (a 4-byte length, bounded before allocating). A test compares the protocol
  with the committed snapshot (`runtime.lock.json`): fields may be added, never renumbered,
  retyped or removed.
- **The runtime API's client** (`kitchen-client`, phase 2, step 4a): the calls of the standard's
  §6.1 as data (`Request`, `Answer`, `Caller`: what every transport will carry), the `Runtime`
  trait with typed helpers, and `Local`, the in-process runtime: ops from the app's catalog
  (`fillable_by`, search), runs on compute workers apart from the caller with `run.watch` and
  `run.cancel`, batches, the app's `Runner` doing the work, outputs kept in the store with run
  records, identical runs reused by run key (never with effects, never a cancelled run's), results
  with `from`, lineage, export. The store's lineage names the run that made a result, not a run
  that reused it.
- **Documents in JSON or TOML** (`kitchen_contract::documents`, decision 0017): pipelines, recipes,
  op descriptions and settings read from `.json` or `.toml` in every app, into the same document;
  a document's content id is the hash of its canonical JSON, so the format never changes an id.
- **Tools** (phase 2, step 3d): kitchen-plugin and kitchen-tool become `kitchen-tools` (`plugin`,
  `tool`). Tool ports and results are the contract's type and format (tool protocol 2; version 1
  named artifact kinds), and tool run keys hash the same fields as before. The plugin manager's
  Settings page moves to kitchen-shell (`plugins_view`, with the `plugin-gallery` example), so no
  runtime crate draws anything and the layer check runs without exceptions. kitchen-store drops
  the artifact kinds and the tools' provenance files: a run's history is the contract's
  `RunRecord`.
- **Services** (phase 2, step 3c): `kitchen-services` takes what kitchen-shell kept without drawing
  it: jobs, people and script environments (whole), the activity log (as plain `Entry` records;
  the shell converts them for kitchen-ui's timeline), and what the Changes panel compares
  (baselines, normalised JSON, the last commit). kitchen-shell re-exports `jobs`, `env` and
  `people`, so apps keep their paths.
- **The store** (phase 2, step 3b): kitchen-artifacts becomes `kitchen-store`, with the
  workspace next to the data: run records as JSON files in `.<app>/runs/` (written once), results
  kept by reference in `.<app>/results/` and checked when read, lineage back to the sources and
  forward ("what was made from this?"), and export with the run record beside the file. The
  orchestrator keeps the same records in SQLite.
- **The engine and script ops** (phase 2, step 3a): kitchen-pipeline splits into
  `kitchen-engine` (the `Domain` walk, `Operation`, the engine; the contract's names re-exported, the
  old ones as aliases) and `kitchen-scripts` (reading, checking, warm workers, the Python
  decorators, and running a script file once, moved from kitchen-editor). A checked script runs
  (decision 0016): `ConfirmPolicy::Off` is the default, the confirming policies are kept for v0.2.
- **The contract crate** (`kitchen-contract`, phase 2, step 2): the standard as Rust types.
  `Type` (shared names and `app:name`) and `Format`, merging kitchen-pipeline's port types and
  kitchen-artifacts' kinds (`types::from_kind` reads the old kinds); `OpSpec` with a version from 1,
  `Margin` (was `Context`), `finish`, `effects` and availability, and the `Recipe` source; the
  catalog with `fillable_by`; `Pipeline` (was `Graph`; `kitchen_pipeline` still reads as `version`)
  and its check, which names a chain when it meets another app's op; `ContentId`, canonical JSON,
  `ResultRecord`, `RunRecord`, `RunKey`. JSON Schemas generated into `standard/schemas/`, the
  standard's examples as test fixtures. kitchen-pipeline and kitchen-artifacts use it: their old
  names (`PortType`, `Context`, `Graph`, `ArtifactId`) are aliases now, not definitions. Tool run
  keys are unchanged.

## [0.0.9] - 2026-11-26

Every crate the apps share is in kitchen now, built and tested together, on the latest libraries.
Apps take them from the tag `v0.0.9`; `kitchen-ui`, `kitchen-views` and `kitchen-shell` are also
on crates.io.

### Added

- **The compute layer** (`kitchen-compute`): run-time choice of a CubeCL runtime
  (`ComputeTarget`), device lifetime (`configure_runtime`, `shutdown_devices`, `exit_now`),
  launch geometry with its position helpers, autotune helpers, pinned choices for reproducible
  runs, device-synchronised timing, and the 32-bit buffer limit. Merged from dsp-kitchen's
  `dspk-core` and lucem's `lucem-core`; environment variables keep each project's names through
  `set_env_prefix`. Tested on the CPU runtime; the CUDA and wgpu tests run on Colab
  (`notebooks/gpu-tests.ipynb`).
- **The network layer** (`kitchen-net`): a server's own certificate authority and client registry
  (certificates and tokens, revocation), TLS for QUIC (mutual TLS, pairing connections, a
  project's own protocols), and pairing with a short code over SPAKE2 (the server's side, a
  computer's ending in a certificate, a browser's ending in a token). Merged from dsp-kitchen's
  and lucem's stream crates; each project keeps its names on the wire through `set_service`.
- **The pipeline** (`kitchen-pipeline`): operations as data (`OpSpec`), the catalog an app offers,
  graphs with typed ports, the engine that runs a graph piece by piece over the data an app walks
  (`Domain`), and scripts in Python and Rust that declare themselves with decorators, are checked,
  and run only once confirmed.
- **Views the apps share** (`kitchen-views`): the dock (moved from kitchen-shell, which
  re-exports it), one time cursor per workspace, clocks aligned by sync pulses, video from image
  sequences or MP4 (H.264 decoded in Rust, feature `h264`) with keypoints over it.
- **The Code workspace** (`kitchen-code`): scripts that become commands or pipeline steps, with
  header lines, change marks, an external editor and completions from a language server. Scripts
  moved here from kitchen-shell.
- **Artifacts** (`kitchen-artifacts`): what the tools read and write as the orchestrator sees it:
  kinds (`zarr/nwb`, `table/parquet`, `raw/*`), content identity of files and Zarr stores,
  provenance records written next to each artifact, and run keys so a finished run is reused.
- **Headless tools** (`kitchen-tool`): how the orchestrator drives a tool without its window:
  `describe`, `validate` and `run` over the plugin protocol; `HeadlessTool` and `serve_stdio` for
  a tool, `ToolClient` for the orchestrator.
- **Plugin servers from any command line** (`PluginProcess::start_command`): `dspk tool serve`, or
  a tool started through `podman run`.
- **The Design System's tokens** (`kitchen-ui`): neutrals with a slight cool bias; `canvas`,
  `grid` and `info`; the selection (accent up to 16% with a 1 px edge, lower only where muted
  text would fall under 4.5:1) and the focus ring; the Okabe–Ito data colours; the palettes
  `TEAL` (lucem), `PAPRIKA`, `AMBER` and `COBALT`; IBM Plex Sans and Mono when an app ships them;
  the standard icons (views, Pipeline, Code, the file picker's places). Contrast tests cover
  every colour pair in both themes and every accent.
- **The frame** (`kitchen-shell`): the title bar in the order File · Edit · View · Help, the app's
  views, then search, Pipeline and Code and the theme; Open… (Ctrl/⌘+O) for apps that say what
  they open; narrow windows fold views to icons (under 1100 px), side panes into the Panels
  drawer (under 900 px) and the menus into one button (under 560 px); keys Ctrl/⌘+1…9, +Alt+P,
  +Alt+C, +\, +Q. `examples/frame` is a stand-in dsp-kitchen.
- **The file picker** (`kitchen-shell`): a folder model with unit tests, and its popup, with
  accessible roles on rows and places.
- **CI** (`.github/workflows/ci.yml`): stages A–C of `scripts/check-all.sh` on every pull request.
- **GPU tests on Colab** (`notebooks/gpu-tests.ipynb`).

### Changed

- **Latest libraries:** gpui-kit 0.11, jiff 1.0, toml_edit 0.25.21, rmcp 3.12,
  agent-client-protocol 5.6, sysinfo 0.40, sha2 0.11.2 and the rest of the lock file.
  `getrandom` stays at 0.2.
- `kitchen-views` is published with `kitchen-shell`, which depends on it.
- `EOSIN` is a deprecated alias of `TEAL`.

## [0.0.8] - 2026-11-18

### Added

- **Key bindings the user edits** (`kitchen_shell::keys`): `keybindings.toml` in the app's
  configuration folder, a key or a list of keys per command, in sections (`[commands]` for the
  registry's, one per part of an app with its own keys). `load_keybindings`, `resolve` (a
  section's keys against its defaults), `bind_commands` (the registry's commands, from
  `[commands]`), `write_default_keybindings` (every default, when the file is missing),
  `take_notices` (what could not be read: the default is kept), `parse_key`. Moved from
  dsp-kitchen, so lucem and dsp-kitchen read the same file format.

### Fixed

- **A click on an overlay no longer reaches what is under it** (`Shell::set_overlay`): the
  overlay sits on an occluding layer.

## [0.0.7] - 2026-11-17

### Added

- **People** (`kitchen_shell::people`): who works in the app: people (a name, optionally an
  affiliation and an ORCID iD, checked), the one working now, or a guest (recorded as `guest`,
  no name). Kept in a JSON file the app names (`people::load`); no passwords. With
  `ShellSpec::people`, the title bar shows a person button (pick someone, a guest, People…) and
  Settings ends with a People section (add, work as, forget). Commands `people.use`,
  `people.manage`.
- **What a session made**: each activity names who it was done for (`Activity::by`: the person
  working, or `guest`); `activity::view_of(title, keep, cx)` is a timeline of the activities a
  filter keeps, and `activity::made` keeps what was made (jobs, activities that produced files)
  rather than every command. The log stays in memory for the app's session, written nowhere.

### Changed

- `Activity` has a new field, `by` (struct literals add it or `..Default::default()`).

## [0.0.6] - 2026-11-17

### Added

- **`scrub_field`**: a number shown as `‹ value ›` that steps when dragged left or right (as
  `scrub_label`) and, pressed and let go without moving, calls `on_click` so the app swaps in its
  own text input to type the value. In the gallery beside the scrub label.

### Fixed

- **The title bar fits narrow windows** (a phone, a browser made small): below 1100 px the
  project name is left to the app's status bar and the remote shows as an icon; below 640 px the
  workspaces show only their icons and the layout toggles and the theme move into a "More" menu.
  Before, the controls on the right were pushed out of the window and could not be reached.
  `TitleFit` (and `TITLE_COMPACT_W`, `TITLE_NARROW_W`) names the three widths.

## [0.0.5] - 2026-11-16

### Changed

- Dependencies updated: gpui-kit 0.10.0 (GPUI snapshot 0.3.12), jiff 1.0 (`Zoned` is now
  `ZonedDateTime`), agent-client-protocol 5.3, rmcp 3.10, ureq, sysinfo and the lock file.

### Fixed

- `kitchen-ui` and `kitchen-shell` build for the browser (`wasm32-unknown-unknown`): no tree-sitter
  grammars there (the code view is plain text), gpui-kit's web asset source, `web-time` for the
  activity clock. A browser build needs nightly Rust: gpui's web platform depends on
  `wasm_thread`, which uses the unstable `stdarch_wasm_atomic_wait`.
- In a browser the component icons are embedded (gpui-kit's downloader failed on every frame and
  logged each time); an app can also give the address they are served from
  (`AppAssets::served_from`).

## [0.0.4] - 2026-11-13

### Added

- Jobs leave an outcome (`JobHandle::finish`: what they found, or why they failed), kept after they
  end; a command that starts a job returns `{"job": id}` (`jobs::job_reply`). The MCP host then
  answers the agent when the job ends, with that outcome, instead of at once with `null`.
- A command can return an image (`{"image": {"data": base64, "mime_type": …}}`): the MCP host
  sends it as image content, so an agent can look at it.
- `kitchen-shell` is published on crates.io too (0.0.3 published by hand on 2026-11-12, from the
  v0.0.3 tag with this packaging: README, licence texts, keywords); the release workflow
  publishes it from now on (it needs its trusted publisher on crates.io: this repository,
  `release.yml`, environment `crates-io`). Apps that publish their own crates take kitchen-ui and
  kitchen-shell from crates.io.
- Agents see each command under a tool name MCP clients accept (`hist.find_cells` →
  `hist_find_cells`; `tool_name`); a call by either name reaches the command. Antigravity refused
  every dotted name, which left the chat's agent without lumen's tools.
- `AgentWorkspace::set_preamble`: what the agent is told before the first prompt of each session
  (where it works, what is open, which tools act in the app).
- `kitchen-ui` timeline (`timeline`): an episodic memory of the work (after Scott Jenson's
  prototype): what the person and the agent did, by lane, as bars coloured by kind, as wide as
  they lasted and as tall as they were busy, on an hour axis; a card on hover; a click shows the
  episode's context cards: each action, where it came from and what it produced. Many actions
  are summarised into a few episodes (`episodes`: same-kind neighbours merge, the shortest fold
  into their neighbours), or shown one by one. A gallery page and a headless test.
- `kitchen-shell` activity log (`activity`): every command run (who: the person or an agent; how:
  menu, key, search, title bar, agent; its arguments in short and its result), the time in each
  workspace, every job from start to end, and what a step produced; `activity::view` is a
  timeline that follows it. `Registry::run_as` records; the frame, the jobs and the MCP host feed
  it by themselves.
- `kitchen-agent` ACP client (`acp`): the chat's agent is any program speaking the Agent Client
  Protocol (`agy acp`, Claude Code's adapter), started by the app with its MCP servers; prompts,
  cancel, new sessions; streamed answers, its own tool calls and its permission questions come
  back as `AcpUpdate`s. The agent keeps its own login: no key in the app.
- `AgentWorkspace::connect`: the conversation runs on a connected ACP agent; the agent's questions
  show above the prompt with its options; the model chip names it.
- `kitchen-agent` bridge as a library function (`bridge::bridge_stdio`), so an app's own program
  can be its MCP server for an agent (`kitchen-mcp-bridge` uses it).
- `kitchen-shell` project environments (`env`): the Python venv of a project's scripts (its own,
  the active one or the app's default; version and packages read without running it), made and
  synced by uv from `pyproject.toml` and `uv.lock`; the Rust workspace and `rust-toolchain.toml`.

## [0.0.3] - 2026-11-12

### Added

- `kitchen-shell` menus that follow the app: `MenuItem::Run` (a command run with arguments under
  its own title: an entry per image, per recent file, per model) and `MenuItem::Provided` (the
  entries a provider makes when the menu opens, `Registry::provide`); `Shell::set_menus` replaces
  a workspace's menu row; long menus scroll.
- `kitchen-shell` window frame (from lumen's and dsp-kitchen's): rounded corners while the window
  floats, square when maximised, full screen or tiled; it resizes from its own edge
  (`resize_edge`, `frame_rounded`); no shadow margin.
- `Shell::set_overlay`: one view of the app's over everything (a help sheet, a dialog);
  `Shell::workspace_id`.

### Changed

- README: an app using `kitchen-shell` (or any crate besides `kitchen-ui`) takes `kitchen-ui` from
  the same git tag, not crates.io: the shell depends on it by path inside this repository, and
  two copies would mean two `Theme` globals.

## [0.0.2] - 2026-11-12

### Changed

- Version 0.0.2 for every crate; the README says how an app depends on kitchen-ui from
  crates.io and the other crates from the tag, and how a release is made.
- CodeQL runs through GitHub's default setup (enforced by the organisation since the repository
  went public); the repository's own `codeql.yml`, which clashed with it, is removed.

### Added

- Release workflow (`release.yml`, as dsp-kitchen's): on a `v*` tag, the tag is checked against
  the workspace version and the changelog, the crates are packaged and checked by cargo-deny,
  the `publish = true` crates go to crates.io by trusted publishing (environment `crates-io`,
  approved by a reviewer), and the GitHub release takes this section as its notes.
- `kitchen-shell` crate. Command registry: an app declares each command once (`CommandSpec`:
  id, title, icon, hint, group, key, JSON Schema of its arguments, `enabled` with the reason
  when not, `checked` for toggles, `run`), and the `Registry` builds from that one list the menus
  (`MenuSpec`, submenus; a command that cannot run is greyed with its reason), the key bindings
  (`RunCommand`) and the search. Typed commands (`CommandSpec::with_args`) publish their schema
  and refuse arguments that do not read.
- `kitchen-shell` search (Ctrl+K): every command by group, title, hint or key; disabled ones
  listed greyed with the reason; ↑ ↓ Enter, Esc.
- `kitchen-shell` view container (from lumen's): a dock of views dragged into splits
  (`new_dock`, `add_beside`), `Arrangement` (tabs, side by side, stacked, grid) with `arrange`,
  the buttons in a view's tab (`tab_buttons`: its kinds and "+", 24 px targets), and the "Add view
  or container" dialog (`AddViewDialog`) over the kinds a workspace offers (`ViewOption`, greyed
  with the reason when unavailable).
- `kitchen-shell` frame (`Shell` from a `ShellSpec`): a title bar with the app's menu and Help,
  the workspace switcher (`WorkspaceSpec`), the project, the remote button (`RemoteSpec`), layout
  toggles (commands as icon buttons) and the theme; the current workspace's menu row; the
  workspace as a card on the chrome; a status bar with the status line, the running jobs (each
  with a cancel button) and CPU and memory meters; Settings (Ctrl+,) with a built-in Appearance
  section (theme, accent, text size) and the sections an app registers (`SettingsSection`); the
  search. The frame registers its own commands (`shell.search`, `shell.settings`, `shell.theme`,
  `shell.workspace.<id>` on Ctrl+1–9) and tells the app when the look changes (`ShellEvent`).
  A search over one kind of command (`open_search_with`: Process ▸ "Find an operation…"), and
  the app's own readings in the status bar (`ShellSpec::status_items`).
- `kitchen-shell` job registry (`jobs`, from lumen's): kind, name, progress and a cancel flag;
  one GPU job at a time; a job ends when its handle drops.
- `kitchen-hub` crate (lumen's and dsp-kitchen's hubs in one): an `Artifact` (id, family, file,
  URI on `hf://`, `gh://`, `zenodo://`, `https://` or `file://`, SHA-256, size) is fetched into
  the app's cache (`Hub::for_app`), hashed while it streams and committed only when hash and size
  match; progress and cancel; a cache index for `status` without hashing, `verify`, `remove`,
  `clean`, `disk_use`; `.tgz` archives unpacked once.
- `kitchen-plugin` crate (from lumen's model plugins): the JSON-lines protocol (`CoreRequest`,
  `Event`), manifests with the app's own fields (`PluginInfo`: protocol version, licence,
  capabilities, runtime status) and the handshake (`compatible`), discovery per app
  (`PluginKind`: prefix, folders, `$ENV`), a server client (`PluginProcess`), the `Manager`
  (install from a file or a verified download, update, remove with its downloads, disk use) and
  its Settings page (`ui::PluginsPage`); a gallery example over demo plugins.
- `kitchen-shell` Changes panel (`ChangesPanel`, on kitchen-ui's `DiffView`): watches the files
  that say what a project is (`session.json`, `pipeline.json`, `project.json`) and shows what
  changed as diffs compared by key, long arrays as one summary line; against the last save, the
  session's start or the last git commit (`Baseline`, refused with the reason outside a
  repository); a count of changed lines for a badge (`ChangesEvent::Changed`,
  `WorkspaceSpec::badge`); an agent's proposed change (`propose`) reviewed with Accept / Reject
  per hunk and written with only the accepted hunks (`apply_proposal`; JSON stays valid).
- `kitchen-shell` Scripts workspace (`ScriptsWorkspace`, on kitchen-ui's `CodeView`): a tree of
  Python and Rust scripts, the editor (errors marked on their lines: Python tracebacks, Rust
  compiler messages), a run panel (output, the JSON result, errors); runs off the UI thread as a
  job, with `{"args", "context"}` on the script's stdin (the context is what the app says is
  shown). A header (`# kitchen: command = …`, `hint`, `args` as JSON Schema, `node = in …; out …`)
  makes a script a command (`register`: in menus, search and an agent's tools) and a pipeline
  node with typed ports checked against the app's types (`nodes`); new scripts from a template.
- `kitchen-agent` crate. MCP host (`McpHost`, rmcp 3.9): the app's registered commands are an
  agent's tools (schemas and read-only hints from the registry), run in the app's window under a
  `Policy` (run anything; only read; or read freely and ask the person for the rest, allowed or
  denied in the workspace), every call recorded (`CallRecord`); served over any byte stream
  (`serve_io`), stdio, or a local socket (`McpHost::listen`) that MCP clients reach through the
  `kitchen-mcp-bridge` program. No API keys anywhere.
- `kitchen-agent` workspace (`AgentWorkspace`, on kitchen-ui's `ChatPane`): saved sessions
  (conversation and calls as JSON), the conversation with every tool call and the calls waiting
  for the person, the Changes panel or the project's files beside it; "Open in Agents"
  (`open_command`) and the Agents section of Settings (`settings_section`); a gallery with a
  scripted agent (no model).
- README: the five crates, what each holds and how to try it.
- Each crate's example has its own name (`shell-gallery`, `plugin-gallery`, `agent-gallery`;
  kitchen-ui keeps `gallery`), so a workspace build has no output name collision.
- `kitchen-ui` `CodeView`: gpui-kit's code editor (tree-sitter: Rust, Python and JSON), read-only
  or editable (`CodeChanged`), line numbers, current line, selection and copy; errors
  (`(line, message)`) get a red gutter mark, an underline with the message on hover, and a list
  under the code whose entries go to their line.
- `kitchen-ui` `DiffView` and the `diff` model (on `similar`): added and removed lines on green
  and red tints, old and new line numbers, hunk headers, unchanged runs folded behind
  "⋯ N unchanged lines"; a JSON mode comparing by key (sorted keys, long arrays as one summary
  line such as `cells: 2,539 → 2,712`); optional Accept / Reject per hunk (`HunkDecision`) and
  `Diff::apply` for the accepted hunks of a text.
- `kitchen-ui` `TextView`: wrapped, selectable light markdown with highlighted fenced code;
  text can stream in.
- `kitchen-ui` `chat::ChatPane`: user, agent and tool-call rows (a tool call opens to its JSON
  arguments and result), streamed agent text, a prompt box (Enter sends, Shift+Enter is a
  newline, Send becomes Stop while the agent runs), context chips and an empty state; it emits
  `ChatEvent::Send` / `Stop`, and `ChatMessage` is serializable for a session file.
- Theme: diff line tints (`diff_added`, `diff_removed`, checked for contrast in both themes), the
  code editor's colours and a monospace size two steps under the base text.
- Gallery pages for code, diffs and text, and for the chat; the headless test draws them in both
  themes, accepts and rejects hunks, and sends prompts from the chat pane.

## [0.0.1] - 2026-11-11

### Added

- Cargo workspace with the `kitchen-ui` crate (gpui-kit 0.9.1).
- The `kitchen-ui` package carries the MIT and Apache-2.0 licence texts.
- `kitchen-ui` design tokens: spacing on the 8 px grid, type scale (15 px base), radii by tier,
  pane gaps; shared neutrals (plain greys) and status colours for light and dark, checked for
  WCAG contrast; the accent `Palette` an app supplies (`LIME` for dsp-kitchen, `EOSIN` for the
  imaging app); `apply` hands them to gpui-kit's theme.
- `kitchen-ui` widgets: `Section`, `row`, `slider`, `MenuSelect`, `stepper`, `scrub_label`,
  `swatch`, `EmptyState`, `icon_button`.
- `kitchen-ui` parameter editor, generic over any op that serializes to JSON (`Params`).
- `kitchen-ui` icon bundling (`AppAssets`) and the check an app runs over its sources
  (`assert_icons_bundled`, aliased icon names included).
- Widget gallery example (`cargo run -p kitchen-ui --example gallery`) and a headless UI test.
- `kitchen-ui` accents: lumen's eosin rose (`Palette::EOSIN`) next to dsp-kitchen's lime; a user
  accent of any colour (`Look::accent`, an `Rgb` stored as `"#rrggbb"` in an app's preferences),
  turned into light and dark accents that keep the hue and pass WCAG contrast; the
  `AccentPicker` widget (the app's accent, suggested swatches, any colour), shown in the gallery.
- README: how an app depends on kitchen (git tag, local override, access while private).
- `kitchen-ui` is ready for crates.io: its own README, repository, keywords and category (not yet
  published).
- README: what kitchen is and the planned crates.
- `.gitignore`: local notes, data, model weights, secrets and build output stay out of git.
- Licences: `LICENSE-MIT` and `LICENSE-APACHE` (MIT OR Apache-2.0).
- `SECURITY.md`: how to report a vulnerability.
- Dependabot: weekly cargo and GitHub Actions updates, minor and patch grouped.
- Supply-chain checks: cargo-deny (`deny.toml`) on pushes, pull requests and weekly.
- CodeQL scanning of the Rust sources and workflows, run once the repository is public.
