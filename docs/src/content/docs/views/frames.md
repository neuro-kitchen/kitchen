---
title: Frames
description: "Video and image stacks at the clock's moment, with keypoints, ROIs and masks over them."
---

`VideoView` shows the frame at the clock's moment: it maps the reference time onto the video's
clock and finds the frame shown then. Sources: image sequences, MP4 with H.264 decoded in Rust
(feature `h264`, OpenH264), anything else through the system's `ffmpeg` (run as its own process,
so its licence stays outside), and `ImageStack`, frames of numbers (a calcium movie, a z-stack)
shown over a display range.

## The exact frame

A video opened through `ffmpeg` gets a **packet index** on open (`VideoIndex`: every frame's own
timestamp, whether it is a keyframe, where its bytes are), kept in the app's cache folder
(`.<app>/cache/<file>.video-index.json`) and rebuilt when the file changes. Frames are numbered by
their own timestamps, never by the nominal rate: a file labelled 60 fps that averages less, a
variable rate and dropped frames all stay as recorded. A jump decodes from the keyframe before
the frame asked for (or goes on forward when that is closer), so the frame reached by a jump is
the frame reached by playing: the tests check it byte for byte.

## Answering at once

The view shows the best picture it has **at once** and better ones as they come:

| Picture | What | When |
|---|---|---|
| Thumbnail | every frame small, in memory (`video::thumbs`, one `ffmpeg` pass, a byte budget; every k-th frame for long videos) | at once, while nothing better is ready |
| Proxy | the video re-encoded once as H.264 with **every frame a keyframe**, in the cache (`video::proxy`, feature `h264`); one in-process decode a frame | while the cursor moves (under a millisecond at camera sizes) |
| Original | the recording's own frame | once the cursor rests (40 ms) |

What is shown at rest is always the original's frame; the status line says `preview` or `proxy`
while it is not. An app turns the proxy on with `VideoView::use_proxy(cache_dir)`; the
recording is never touched. Around the shown frame the proxy's frames on both sides are decoded
ahead; while the clock plays, the original's next frames.

Each decoder (the original's, the proxy's) runs on a thread of its own with a job queue, so video
never waits behind other background work (the time panel's lanes); frames queued ahead are
skipped as soon as another frame is wanted. Frames are made ready to draw where they are
decoded, never on the UI thread.

Measured on a 45 s, 119 fps MPEG-4 Part 2 video (400 × 450): a proxy jump 0.93 ms (median), the
proxy made in 4.5 s; a thumbnail looked up in 0.045 ms; the original through `ffmpeg` 0.7 ms a
frame playing, about 180 ms a jump (most of it the process's start).

## A recording and its video

The playground's `tandem` (`playground/01_video_tandem`) opens a project folder's
`project.<app>.json`, its NWB Zarr recording and its video, and shows the video above the traces,
all on one clock:

```sh
cargo vr tandem -- path/to/folder
```

`FrameView` adds overlay layers and keeps them in step with the selection:

| Layer | Data | Drawn |
|---|---|---|
| `Keypoints` | per frame: instance, x, y, likelihood; the skeleton's edges | dots and bones; points under the threshold hidden |
| `Rois` | outlines in the frame's pixels | lines in the instance's colour |
| `Masks` | label images (one, or one per frame) | each label's outline, worked out once per mask |

Selected instances are drawn thicker and the rest fade.
