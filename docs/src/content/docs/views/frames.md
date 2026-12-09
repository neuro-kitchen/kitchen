---
title: Frames
description: "Video and image stacks at the clock's moment, with keypoints, ROIs and masks over them."
---

`VideoView` shows the frame at the clock's moment: it maps the reference time onto the video's
clock, finds the frame shown then, and decodes it off the UI thread (only the latest asked for).
Sources: image sequences, MP4 with H.264 in Rust, anything else through `ffmpeg`, and
`ImageStack`, frames of numbers (a calcium movie, a z-stack) shown over a display range.

`FrameView` adds overlay layers and keeps them in step with the selection:

| Layer | Data | Drawn |
|---|---|---|
| `Keypoints` | per frame: instance, x, y, likelihood; the skeleton's edges | dots and bones; points under the threshold hidden |
| `Rois` | outlines in the frame's pixels | lines in the instance's colour |
| `Masks` | label images (one, or one per frame) | each label's outline, worked out once per mask |

Selected instances are drawn thicker and the rest fade.
