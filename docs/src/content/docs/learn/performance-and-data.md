---
title: Performance and data rules
description: "What dsp-kitchen, lucem and garnish learned about speed, threads, reading, GPUs, drawing and the browser, as rules."
---

Every rule here was paid for in one of the apps. Each names the note it comes from (in the
neuro-kitchen `knowledge/` folder), where the measurements and the story are.

## Working

| Rule | From |
|---|---|
| **Measure before changing.** A baseline with the same harness before and after; profile before fixing: the assumed cost is often not the cost (plot drawing was 1–6 ms of a slow path). | cubecl/05, dsp-kitchen/v0.0.11-lessons §8 |
| **Fidelity first.** Every optimization has a test that the optimized path gives the same result (bit-exact, or within stated rounding) as the plain one. | dsp-kitchen/processing-speed-plan §0 |
| **Write a phase, then build once.** | dsp-kitchen/processing-speed-plan §0 |
| **Tests compare against a host reference in f64**, never against the old device code; odd sizes (1 000 003, 1), every dtype offered, every autotune candidate. A missing reference fails. | cubecl/05, dsp-kitchen/gpu-lessons §1 |
| **Measure on every device** (discrete GPU on CUDA and wgpu, integrated GPU, CPU runtime), in a fresh process after autotuning, on realistic data; check outputs in benchmarks, not only times. | cubecl/05 |
| **No silent constants.** Every tuning number is a named constant with a doc saying what it trades. | dsp-kitchen/gpu-lessons §1 |
| **State what was not checked** next to what was. | dsp-kitchen/v0.0.11-lessons §8 |

## Data

| Rule | From |
|---|---|
| **Readers return the stored values in their own dtype**; conversion belongs to the step that needs it. Generic code keeps the element type (`F: Float`). | dsp-kitchen/gpu-lessons §1; decision of 2026-12-02 |
| **Units belong to each source** (a recording, a channel); never assume int16 or µV. | decision of 2026-12-02 |
| **Fast paths only for `.bin` and Zarr**; other formats are converted (NWB Zarr) rather than optimized. | decision of 2026-12-02 |
| **Raw data is never written.** An op is non-destructive; a run writes new files. | decision of 2026-12-02 |
| **Read only what is shown**: Zarr by chunk, Parquet by column, on first use; sharded chunks (few large files, an index read once). | kitchen/03, lucem/latency-large-images |
| **Split a format feature by what it needs** (a file system, threads), not by what it is. | dsp-kitchen/v0.0.11-lessons §10, v0.0.12 §10 |

## Threads

| Rule | From |
|---|---|
| **The UI thread draws; work runs elsewhere.** Expensive drawing (a plot's image) is made off the UI thread and handed over as an image. | ui/02 (patterns) |
| **One shared pool** (kitchen-threads: rayon on desktop and server, web workers in a page) for host work; never a pool per feature. | dsp-kitchen `view/pool.rs`, ui/02 |
| **Decode on the thread that asked; release a lock before decoding.** | kitchen v0.0.16 (from dsp-kitchen) |
| **Compute once, draw many**: data for a chart is computed once per change of what is selected; zoom and pan only redraw. Redraw only when the key changes (pointer, range, pixel size). | ui/03 (speed) |
| **Views not showing do no work** (each view model knows its home workspace). | ui/02 (traps) |

## GPU

| Rule | From |
|---|---|
| **A memory budget from the device, not a count**: an override, else the device's report, else a conservative default; half of it for views; our own allocations counted against it; degrade (coarser) rather than fail. | dsp-kitchen/gpu-memory-budget |
| **One GPU, several uses, by lease**: live work owns it; interactive work is best effort (falls back to the CPU); a batch job is exclusive and releases kept memory when done. | dsp-kitchen/gpu-lease |
| **Display and compute on separate GPUs when there are two**; roles chosen in Settings. | lucem/gpu-roles-and-memory |
| **Keep data on the device between steps**; reduce on the device (a zoomed-out view reads back an envelope, not samples); read-back rings so the next read is in flight. | dsp-kitchen/processed-views |
| **Exact alternatives in one autotune set**, the naive kernel kept as a candidate; a size threshold is wrong on some device. | cubecl/04 |
| **32-bit indices**, sizes checked where they are chosen; programs end with `exit_now` (the driver's teardown races); libraries never call it. | dsp-kitchen/gpu-lessons §7, kitchen-compute |
| **Treat a speed-up at the largest sizes as suspect** until the output is checked: CubeCL can fail silently on memory. | cubecl/04 |

## Drawing big data

| Rule | From |
|---|---|
| **Never blank**: draw the best level already loaded, scaled, while finer parts arrive; while a processed overview builds, unbuilt parts are drawn raw and marked. | lucem/latency-large-images, dsp-kitchen/processed-views |
| **Levels of detail by what one pixel shows**: min/max envelopes for signals, pyramids for images, tiles for everything wider than one block (no window cap). | dsp-kitchen/processed-views, lucem/latency-large-images |
| **Centre first, superseded requests dropped, prefetch in the direction of motion**, many tiles per message. | lucem/latency-large-images |
| **Raw values on the GPU, colour at draw time** (contrast and colour maps in a shader or a small LUT), not re-uploaded on every display change. | lucem/game-engine-lessons |
| **An upload budget per frame**; tiles that move (live), a playout delay for smooth flow, push rather than poll. | dsp-kitchen/live-display, lucem/game-engine-lessons |
| **Axes and labels as text over the plot image**, so they stay sharp; draw at 1.5× and let the UI scale down; one image per row for tall grids (texture limits). | ui/03, ui/02 |
| **Keep a replaced image one more frame** (no flicker). | ui/02 (traps) |
| **Measure the target**: time to first paint, time to sharp, frame time while panning; 100 ms feels instant, 60 fps while moving. | lucem/latency-large-images |

## The browser

| Rule | From |
|---|---|
| **The page shows; it does not hold the data**: it asks for what is on screen and gets only that. | kitchen/03 |
| **The main thread may not wait** (`Atomics.wait` traps): no contended locks, no blocking device reads there; only `read_async`. | dsp-kitchen/v0.0.11-lessons §6 |
| **A WebGPU device belongs to the thread that made it**: compute runs in its own worker (the engine worker). | dsp-kitchen/v0.0.11-lessons §10 |
| **rayon adopts the first calling thread**: start the worker pool from a worker, never from the page's thread. | dsp-kitchen/v0.0.11-lessons §6 |
| **Name the linker's constructor function** (`__wasm_call_ctors`), or every export pays for it. | dsp-kitchen/v0.0.11-lessons §6 |
| **Never serve a debug build**; compress (Brotli); a loader checks the browser before anything large downloads. | dsp-kitchen/v0.0.11-lessons §4, §10 |
| **Headless Chrome is not the user's Chrome** (no WebGPU, other pixel ratio): measure in the real one. | dsp-kitchen/v0.0.11-lessons §7, v0.0.12 §3 |
