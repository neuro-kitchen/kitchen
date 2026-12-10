# kitchen-media

Video as data, with no drawing: what a device needs to send video and a viewer to receive it,
without pulling in the UI.

- `mp4_source`: an MP4's H.264 video as a stream of access units (Annex-B, the parameter sets
  before every keyframe so a viewer that joins late decodes from the next one), with their
  timestamps; no decoding or re-encoding.
- `jpegxs` (feature `jpegxs`): JPEG XS, every frame on its own. Pure Rust and scalar for now:
  82 ms to encode a 400×450 frame on the reference laptop, so for archive and tests, not live.
- `vulkan_video` (feature `vulkan`, native): which GPUs encode and decode H.264 / H.265 / AV1
  through Vulkan Video, a test of creating an encode session, and a benchmark through the
  system's `ffmpeg`. No encoder of our own yet.

Drawing and decoding video to show it stays in `kitchen-views`. Moved from dsp-kitchen
`dspk-stream` (2026-12-10).
