---
title: Views and plots
description: "One model for every view: plots with an optional time binding, entities and ids, one clock, one selection."
---

Every view an app shows (a trace, a raster, a histogram, a video with keypoints, an image stack)
is drawn from the same model:

- **A plot is a scene of marks drawn from data; time is an optional binding.** A static
  histogram and a histogram of the last two seconds are the same chart, with a different binding.
- **Everything shown is an entity** (`/session/cam0/keypoints`) with a stable id. Its parts are
  instances (a unit, a ROI, a body part). One selection per workspace highlights them in every view.
- **One clock per workspace**: a cursor and a visible window in seconds of the reference clock.
  Each source maps its own time onto it (a frame-time table, a sample rate, an alignment fitted from
  sync pulses), so a video frame, a spike and a behaviour tag line up.
- **Data in the standards**: dense arrays in Zarr or raw `.bin` with a JSON sidecar, tables in
  Parquet, video kept as it is with its frame times; a `scene.json` lists what is where.

## The crates

| Crate | Layer | Holds |
|---|---|---|
| `kitchen-time` | data | Timelines, each source's time index, alignments, frame times, time bindings |
| `kitchen-scene` | data | Entity paths and ids, components and archetypes, the `scene.json` manifest, queries, the selection, envelopes |
| `kitchen-scene-store` | runtime | A scene's data answered at the resolution a view draws: pyramids, envelopes, rows and frames by time |
| `kitchen-plot` | interface | Live charts: the model, the builders, CPU drawing, zoom, pan, lasso; GPUI behind `gpui` |
| `kitchen-views` | interface | The dock, the clock, the selection, the time panel, plot and frame views, blueprints |

Live plots are kitchen's (zoom, lasso, selection, time). Publication figures (SVG, PDF, PNG) are
[lienzo](https://github.com/neuro-kitchen/lienzo)'s, a grammar of graphics with its own job.

## In this section

- [Time and sync](/kitchen/views/time/): timelines, indexes, alignments, bindings.
- [Scenes](/kitchen/views/scenes/): the manifest, the store, reading fast.
- [Charts](/kitchen/views/charts/): every chart, how it is drawn, how it is picked.
- [The time panel](/kitchen/views/time-panel/): traces, rasters, spectrograms, events.
- [Frames](/kitchen/views/frames/): video and image stacks with keypoints, ROIs and masks.
- [Linking views](/kitchen/views/linking/): one clock, one selection, blueprints.
