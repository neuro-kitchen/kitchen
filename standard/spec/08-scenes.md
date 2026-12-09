# 8. Scenes

*Draft, from kitchen-scene (v0.0.16). Not yet reviewed under [GOVERNANCE](../GOVERNANCE.md).*

A scene says which results of a session line up in time, and how. It does not standardize how
anything is drawn: it is the index a viewer, an app or an agent reads to find a session's data and
put it on one clock.

## 8.1 The manifest

`scene.json`, in the session's folder ([schema](../schemas/scene.json)):

```json
{
  "version": 1,
  "name": "mouse-12 session 3",
  "timelines": [{"name": "time", "kind": "seconds"}],
  "entities": [
    {"path": "/ephys/ap", "id": "0190c1f2-…", "archetype": "series", "type": "signal",
     "storage": {"format": "raw", "path": "ap.bin"}},
    {"path": "/ephys/spikes", "id": "0190c1f3-…", "archetype": "events", "type": "events",
     "storage": {"format": "parquet", "path": "spikes.parquet"},
     "components": {"instance": "unit"},
     "time": {"from": "column", "column": "t"}},
    {"path": "/behaviour/cam0", "id": "0190c1f4-…", "archetype": "video", "type": "video",
     "storage": {"format": "mp4", "path": "cam0.mp4"},
     "time": {"from": "frame_table", "path": "cam0.times.parquet"},
     "alignment": {"slope": 1.000025, "offset": 12.3, "pulses": 54, "rms": 0.0002, "max": 0.0004, "ambiguous": false}}
  ]
}
```

- **An entity** has a path (where people see it, `/`-separated) and an id (a UUIDv7, kept when
  the path changes: links, selections and run records keep the id).
- **Its type and storage** are the contract's ([§1](01-types.md), [§3](03-results.md)): a type,
  a format, a path relative to the manifest; `result` may give the result's content id, whose run
  record says how it was made. Data stays in its own files; a scene never rewrites them.
- **Its archetype** says what it is drawn as (`series`, `events`, `intervals`, `points`,
  `keypoints`, `image`, `image_stack`, `video`, `segmentation`, `table`), and so which components
  it carries (`time`, `value`, `channel`, `instance`, `position2d`, `label`, `class`,
  `confidence`, …). `components` maps a component to a table column where the name differs.

## 8.2 Time

- Every scene has a **reference timeline** (`time`, seconds). Other timelines (frame numbers,
  trials) may be listed.
- An entity's **time** comes from one place: an index stated in the manifest (a rate and a start,
  or timestamps, as NWB stores them), a column of its table, or a frame-time table beside a
  video. Absent: the entity is not in time (an image, an embedding).
- Its **alignment** maps its own clock onto the reference: `t_reference = slope · t + offset`,
  fitted from sync pulses both recorded, with the fit's residuals kept so a viewer can say how
  well it is aligned. Absent: it is on the reference clock already.

## 8.3 Asking

A viewer asks for an entity, a part of time (everything, the latest item at a time, a range) and
a resolution (every item, or at most so many columns: a series then answers with a min/max
envelope). A view states how it follows the clock (static, at the cursor, a window around it, the
visible range, everything up to the cursor); a plot without time is a plot bound `static`.

## 8.4 Versions

`version` is the manifest format's. A reader migrates older versions forward and refuses newer
ones, naming the version it read.
