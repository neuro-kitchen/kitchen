# kitchen-scene-store

The runtime side of kitchen-scene: a scene's data opened on demand, answering what views ask at
the resolution they draw.

- **Sources**: `DenseSource`, the trait every series is read through. The standard's fast paths
  ship here: a raw `.bin` with a JSON sidecar (memory-mapped, decoded by channel groups across
  threads) and a 2D Zarr array. An app with its own readers implements the trait and hands the
  store its source.
- **Level of detail**: min/max folds, pipelined reading, and min/max pyramids of whole
  recordings (in memory, or in a file beside the recording, resumable), filled in the background
  nearest the view first. Moved from dsp-kitchen's `dspk::view`; its pyramid files open here.
- **Queries**: `Store::answer(&SceneQuery)`: envelopes and samples of series, rows of tables in a
  time range (with each row's reference time), frames of videos and stacks.

Views reach the store through the runtime's client (in-process on a desktop, over the wire from
a page). The recording is never written: pyramids go to `<dir>/cache/<file>.cache/`.

`cargo run --release --example pyramid -- <file.bin>` times a whole pyramid build.
