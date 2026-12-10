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

- `quic::transport_config()`: QUIC settings for a lab network (datagrams on, segmentation
  offload, a 1 ms first round-trip estimate, many streams in flight).
- `socket::tune()`: ECN `ECT(1)` (L4S), `SO_BUSY_POLL`, buffer sizes on the UDP socket of a QUIC
  endpoint; returns each option the kernel refused.
- `clock`: the offset between two machines' clocks from four timestamps (as NTP), the best of
  the recent exchanges.

The connection is the app's (TLS and pairing: `kitchen-network`).

Moved from dsp-kitchen `dspk-stream` (2026-12-10). dsp-kitchen's device protocol keeps its
messages, server, client and director, and sends its frames through this crate.
