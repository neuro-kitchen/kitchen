---
title: The time panel
description: "kitchen-views' time panel: traces, rasters, spectrograms and editable events over one time axis."
---

`TimePanel` stacks lanes over one time axis. It follows the workspace's clock: the cursor is drawn
across every lane, and the clock's visible window is what the lanes show. The wheel zooms time
(Shift: moves it), a drag moves it, a click seeks.

| Lane | Reads | Draws |
|---|---|---|
| `Trace` | a `TraceSource` (min/max envelopes) | a trace per channel, auto-scaled or at a nominal size per unit, offsets removed, a scale bar; or every channel as a heat map |
| `Raster` | rows of event times, each an instance | ticks in the instance's colour; a click selects the row's instance |
| `Spectrogram` | a `SpectrogramSource` | power on the heat map, in dB |
| `Events` | an `EventTrack` | intervals and events: double-click adds, drag moves an edge, Delete removes |

Lanes read through traits, so the same panel draws the scene store's series (`StoreTraces`,
feature `store`: a series of a `kitchen_scene_store::Store` by its entity path), an app's own
reader, or memory (`MemoryTraces`). Each lane is drawn off the UI thread for its window, size, theme and
the selection, and only the latest frame asked for is kept; a lane whose data was not complete (a
pyramid still building) is drawn again shortly.
