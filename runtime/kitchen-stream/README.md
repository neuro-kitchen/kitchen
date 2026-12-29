# kitchen-stream

Live streams for the neuro-kitchen apps: what a device sends and a viewer shows while it
happens. A stream is a run of `Frame`s (a block of signal samples, a video access unit, a batch
of events); what a frame holds is the app's, this crate moves it.

| Delivery | How | For |
|---|---|---|
| `Reliable` | one ordered stream, written with the app's own protocol | recording, programs that need every sample |
| `Deadline { ms }` | a QUIC stream per frame; dropped or cancelled once older than `ms` | live views: never behind, a late frame never holds up the next |
| `Datagram { ms }` | QUIC datagrams (RFC 9221), sliced to the packet size, reassembled; incomplete frames dropped after `ms` | the lowest delay: no retransmission, no head-of-line blocking |

Also:

- `quic::transport_config()` (feature `quic`): QUIC settings for a lab network (datagrams on, segmentation
  offload, a 1 ms first round-trip estimate, many streams in flight).
- `socket::tune()` (feature `socket`): `SO_BUSY_POLL` and buffer sizes on the UDP socket of a QUIC
  endpoint; returns each option the kernel refused.
- `clock`: the offset between two machines' clocks from four timestamps (as NTP), and the rate
  between them: `ClockEstimate::fit()` fits a line through ten minutes of exchanges (the quieter
  half, as LSL), so ±20 ppm (1.7 s a day) is corrected, not only today's offset.
- `shm` (feature `shm`, Unix): frames between programs on one machine through a broadcast ring
  in shared memory (`/dev/shm`): one writer that never waits, any number of readers at their
  own pace, a reader that falls behind told how many frames it lost, never a torn frame.

On the receiving side, one `quic::Incoming` per connection accepts every one-way stream and
reads every datagram: it routes frames to the receiver of their stream (`frames(stream)`, with the
few that arrived before anyone asked) and hands the app its own streams (`next_app_stream`; the
sender opens them with `quic::open_app_stream`). Each one-way stream starts with a byte saying
which it is, so two subscriptions never take each other's frames.

The connection is the app's (TLS and pairing: `kitchen-network`).

Moved from dsp-kitchen `dspk-stream` (2026-12-10). dsp-kitchen's device protocol keeps its
messages, server, client and director, and sends its frames through this crate.

Video as data, with no drawing (`media`): an MP4's H.264 as access units for streaming (Annex-B,
parameter sets before every keyframe), JPEG XS (pure Rust and scalar for now: 42 ms to encode and 24–27 ms to
decode a 400×450 frame on the reference laptop, measured 2026-12-10, so archive and tests, not live), and which GPUs encode and
decode through Vulkan Video. Drawing and decoding video to show it stays in `kitchen-views`.

## Features

| Feature | Adds |
|---|---|
| *(none)* | `Frame`, `Delivery`, datagram framing and reassembly, clock offset; builds for the browser |
| `quic` | the deadline and datagram deliveries over quinn, QUIC settings (native) |
| `socket` | low-latency socket options, reporting what the kernel refused |
| `mp4` | an MP4's H.264 as access units |
| `jpegxs` | JPEG XS |
| `vulkan` | what each GPU encodes and decodes through Vulkan Video (native) |
| `shm` | the shared-memory ring between programs on one machine (Unix) |
| `full` | all of them |

Tests run with none, `quic`, and `full`, so no part leans on another without saying so.
