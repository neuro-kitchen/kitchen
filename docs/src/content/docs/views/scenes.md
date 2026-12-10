---
title: Scenes
description: "kitchen-scene and kitchen-scene-store: the scene.json manifest, entities and ids, the store answering views at their resolution."
---

## The manifest

A session's `scene.json` lists its entities. Each has a path (`/ephys/ap`), a UUIDv7 id kept
across renames, an archetype (series, events, keypoints, video, image stack, segmentation…), the
contract `Type` of its data, where it is stored (`Storage { format, path, array }`), its
components (which column is the instance, the position), how its time is known (`TimeSource`: an
index, a column, a frame table, or none), its alignment, unit and the result it came from.

`Scene::check()` lists mistakes (paths outside the folder, a missing component, a timeline the
scene lacks); `Scene::from_json` migrates older versions. The schema is
`standard/schemas/scene.json`; the draft spec is the standard's
[scenes chapter](https://github.com/neuro-kitchen/kitchen/blob/versions/v0.0.16/standard/spec/08-scenes.md).

## The store

`kitchen_scene_store::Store::open(folder)` reads `scene.json` and answers `SceneQuery`s (an
entity, a `TimeQuery`, a resolution, channels):

| Answer | For |
|---|---|
| `Envelope` | a series at a resolution: `[min, max]` per pixel column and channel |
| `Samples` | a series at full resolution, or the sample at a time |
| `Rows` | table rows in the time asked for, with their reference times |
| `Frames` | the frames of a video or stack in that time |

Zoomed out, envelopes come from a min/max **pyramid** built once beside the file (mmapped,
resumable); zoomed in, from the samples.

## Reading fast

The store reads only the standard's fast paths: raw `.bin` with a JSON sidecar (mmapped, any
dtype, values scaled into the unit) and Zarr. An NWB file's series in Zarr (format `nwb-zarr`,
array `/acquisition/<name>/data`) reads too: its rate from `starting_time`, its axes from
`_ARRAY_DIMENSIONS`, its values scaled by `conversion` and `offset`, volts shown in µV.
Decoded Zarr chunks are kept (least recently used out first), so a view zoomed in past the
pyramid does not decode the same chunk on every redraw. `Store::series_shape` gives a series'
channels, samples, rate, unit and span before anything is drawn. Other formats are an app's: it implements
`DenseSource` (`shape`, `read`, `read_native`) and hands it over with `Store::give_source`.
Readers keep the stored dtype; raw data is never written.
