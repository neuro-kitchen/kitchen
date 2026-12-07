---
title: Views and plots
description: "One model for every view: plots with an optional time binding, entities and ids, one clock, one selection."
---

:::note[In progress]
This section is being written with the crates it describes (kitchen-time, kitchen-scene,
kitchen-plot, kitchen-views), in the v0.0.16 cycle.
:::

Every view an app shows (a trace, a raster, a histogram, a video with keypoints, an image stack)
is drawn from the same model:

- **A plot is a scene of marks drawn from data; time is an optional binding.** A static
  histogram and a histogram of the last two seconds are the same chart, with a different binding.
- **Everything shown is an entity** (`/session/cam0/keypoints`) with a stable id. Its parts are
  instances (a unit, a ROI, a body part). One selection per workspace highlights them in every view.
- **One clock per workspace**: a cursor and a visible window in seconds of the reference clock.
  Each source maps its own time onto it (a frame-time table, a sample rate, an alignment fitted from
  sync pulses), so a video frame, a spike and a behaviour tag line up.
- **Data in the standards**: dense arrays in Zarr, tables in Arrow / Parquet, video kept as it is
  with its frame times; a `scene.json` lists what is where.

Live plots are kitchen's (zoom, lasso, selection, time). Publication figures (SVG, PDF, PNG) are
garnish's, a separate pipeline with its own job.
