//! Live streams for every app: what a device sends and a viewer shows while it happens.
//!
//! A stream is a run of [`Frame`]s: a block of signal samples, a video access unit, a batch of
//! events. What a frame holds is the app's (its own protocol says how to read `data`); this crate
//! moves frames, and moves them the way live data needs:
//! - [`Delivery::Reliable`]: one ordered stream, nothing lost (recording, programs that need every
//!   sample). The app writes it with its own protocol.
//! - [`Delivery::Deadline`]: every frame on a QUIC stream of its own, dropped before sending or
//!   cancelled (`RESET_STREAM`) once older than its deadline, so a view never drifts behind live
//!   and a late frame never holds up the next (`quic::send_with_deadline`, feature `quic`).
//! - [`Delivery::Datagram`]: QUIC datagrams (RFC 9221), each at most one packet
//!   ([`datagram`]): no retransmission, no head-of-line blocking; a frame with a lost slice is
//!   dropped after its deadline ([`datagram::Reassembler`]).
//!
//! Also: [`clock`] (the offset between two machines' clocks, NTP's four timestamps) and [`media`]
//! (video as data: MP4 H.264 access units, JPEG XS, Vulkan Video support).
//!
//! | Feature | Adds |
//! |---|---|
//! | *(none)* | [`Frame`], [`Delivery`], [`datagram`], [`clock`]; builds for the browser |
//! | `quic` | `quic`: the deadline and datagram deliveries over quinn, QUIC settings (native) |
//! | `socket` | `socket`: low-latency socket options, reporting what the kernel refused |
//! | `mp4` | `media::mp4_source`: an MP4's H.264 as access units |
//! | `jpegxs` | `media::jpegxs` |
//! | `vulkan` | `media::vulkan_video`: what each GPU encodes and decodes (native) |
//! | `full` | all of them |

pub mod clock;
pub mod datagram;
#[cfg(any(feature = "mp4", feature = "jpegxs", feature = "vulkan"))]
pub mod media;
#[cfg(all(feature = "quic", not(target_family = "wasm")))]
pub mod quic;
#[cfg(all(feature = "shm", unix))]
pub mod shm;
#[cfg(feature = "socket")]
pub mod socket;

pub use clock::{ClockEstimate, ClockFit, ClockSample};

/// One frame of a stream.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Frame {
    /// The stream it belongs to, on its connection (the app numbers its streams).
    pub stream: u16,
    /// Frame counter of the stream: a gap means frames were dropped.
    pub sequence: u64,
    /// Its place in the run, in the stream's own units (samples at the stream's rate; frames).
    pub first_sample: u64,
    /// How many units it holds (samples per channel, events, 1 for a video access unit).
    pub count: u32,
    /// The source's clock at `first_sample` (ns, the source's own epoch).
    pub source_time_ns: u64,
    /// The sender's clock when sent (Unix ns): the deadline is measured from it.
    pub sent_unix_ns: u64,
    /// Units the source lost just before `first_sample` (0: none).
    pub lost_before: u64,
    /// Decodable on its own (a video keyframe; every signal block is).
    pub keyframe: bool,
    /// What the frame holds, in the app's layout.
    pub data: Vec<u8>,
}

/// How a stream's frames travel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Delivery {
    /// One ordered stream, nothing lost.
    #[default]
    Reliable,
    /// A stream per frame; frames older than `ms` are dropped or cancelled.
    Deadline { ms: u32 },
    /// QUIC datagrams; incomplete frames older than `ms` are dropped.
    Datagram { ms: u32 },
}

/// The deadline when none is given (ms).
pub const DEFAULT_DEADLINE_MS: u32 = 50;

impl Delivery {
    /// Its deadline in ms (`None` for [`Delivery::Reliable`]); 0 means [`DEFAULT_DEADLINE_MS`].
    pub fn deadline_ms(self) -> Option<u32> {
        match self {
            Self::Reliable => None,
            Self::Deadline { ms } | Self::Datagram { ms } => Some(if ms == 0 { DEFAULT_DEADLINE_MS } else { ms }),
        }
    }
}

/// The clock now (Unix ns).
pub fn unix_now_ns() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos() as u64)
}

/// Whether `frame` is past its deadline of `deadline_ms` at `now_ns` (measured from when it was
/// sent; a frame from a clock ahead of ours is not late).
pub fn is_stale(frame: &Frame, deadline_ms: u32, now_ns: u64) -> bool {
    now_ns.saturating_sub(frame.sent_unix_ns) > u64::from(deadline_ms) * 1_000_000
}

/// What can go wrong moving frames.
#[derive(Debug, thiserror::Error)]
pub enum StreamError {
    #[error("the connection closed: {0}")]
    Closed(String),
    #[error("a frame could not be read: {0}")]
    Malformed(String),
    #[error("{0}")]
    Io(String),
}

pub type StreamResult<T> = Result<T, StreamError>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deadlines_default_and_staleness() {
        assert_eq!(Delivery::Reliable.deadline_ms(), None);
        assert_eq!(Delivery::Deadline { ms: 0 }.deadline_ms(), Some(DEFAULT_DEADLINE_MS));
        assert_eq!(Delivery::Datagram { ms: 5 }.deadline_ms(), Some(5));
        let f = Frame { sent_unix_ns: 1_000_000_000, ..Default::default() };
        assert!(!is_stale(&f, 5, 1_004_000_000));
        assert!(is_stale(&f, 5, 1_006_000_000));
        assert!(!is_stale(&f, 5, 900_000_000), "a sender clock ahead of ours is not late");
    }
}
