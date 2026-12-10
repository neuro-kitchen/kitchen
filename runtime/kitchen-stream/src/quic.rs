//! Frames over QUIC (quinn): the settings a lab network wants, and the two deliveries that never
//! let live fall behind ([`crate::Delivery::Deadline`], [`crate::Delivery::Datagram`]). The
//! connection is the app's (its TLS and pairing are `kitchen-network`'s); a reliable stream is
//! the app's own protocol on a stream it opens.
//!
//! Moved from dsp-kitchen `dspk-stream` (live/quic/mod.rs `live_transport_config`, the per-tap
//! pumps of live/quic/server.rs and `TapReceiver` of live/quic/client.rs).

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc::Receiver;

use crate::datagram::{self, Reassembler, Slicer};
use crate::{Frame, StreamError, StreamResult, is_stale, unix_now_ns};

/// The `RESET_STREAM` code of a frame cancelled at its deadline.
pub const ERR_STALE_FRAME: u32 = 0x10;

/// The datagram size when the connection does not say (a safe packet size on any path).
pub const FALLBACK_DATAGRAM: usize = 1200;

/// QUIC settings for live streams on a lab network:
/// - datagrams on (RFC 9221), 4 MB send and receive buffers;
/// - segmentation offload (GSO), fewer system calls per packet where the OS has it;
/// - 1 ms first round-trip estimate (a LAN, not the internet: the first frames are not held back);
/// - 2048 streams in flight one way (a stream per frame for [`crate::Delivery::Deadline`]).
pub fn transport_config() -> Arc<quinn::TransportConfig> {
    let mut t = quinn::TransportConfig::default();
    t.datagram_receive_buffer_size(Some(4 * 1024 * 1024));
    t.datagram_send_buffer_size(4 * 1024 * 1024);
    t.enable_segmentation_offload(true);
    t.initial_rtt(Duration::from_millis(1));
    t.max_concurrent_uni_streams(2048u32.into());
    Arc::new(t)
}

/// Sends `frames` on `connection`, each on a stream of its own, until `frames` ends or the
/// connection closes. A frame already older than `deadline_ms` (since it was sent,
/// [`Frame::sent_unix_ns`]) is dropped; one not written by then is cancelled with
/// [`ERR_STALE_FRAME`]. A late frame never holds up the next.
pub async fn send_with_deadline(connection: quinn::Connection, mut frames: Receiver<Frame>, deadline_ms: u32) {
    let deadline = Duration::from_millis(u64::from(deadline_ms));
    while let Some(frame) = frames.recv().await {
        if connection.close_reason().is_some() {
            break;
        }
        if is_stale(&frame, deadline_ms, unix_now_ns()) {
            continue;
        }
        let c = connection.clone();
        tokio::spawn(async move {
            let Ok(mut s) = c.open_uni().await else { return };
            let bytes = datagram::encode(&frame);
            match tokio::time::timeout(deadline, s.write_all(&bytes)).await {
                Ok(Ok(())) => {
                    let _ = s.finish();
                }
                _ => {
                    let _ = s.reset(quinn::VarInt::from_u32(ERR_STALE_FRAME));
                }
            }
        });
    }
}

/// Sends `frames` on `connection` as datagrams (sliced to the path's datagram size), until
/// `frames` ends or the connection refuses one. A frame already older than `deadline_ms` is
/// dropped. Fails at once when the peer does not take datagrams.
pub async fn send_datagrams(
    connection: quinn::Connection,
    mut frames: Receiver<Frame>,
    deadline_ms: u32,
) -> StreamResult<()> {
    if connection.max_datagram_size().is_none() {
        return Err(StreamError::Io("the peer does not take QUIC datagrams".into()));
    }
    let mut slicer = Slicer::with_capacity(2048);
    while let Some(frame) = frames.recv().await {
        if is_stale(&frame, deadline_ms, unix_now_ns()) {
            continue;
        }
        let size = connection.max_datagram_size().unwrap_or(FALLBACK_DATAGRAM);
        let mut refused = None;
        slicer.slice(&frame, size, |d| match connection.send_datagram(bytes::Bytes::copy_from_slice(d)) {
            Ok(()) => true,
            Err(e) => {
                refused = Some(e.to_string());
                false
            }
        });
        if let Some(e) = refused {
            return Err(StreamError::Closed(e));
        }
    }
    Ok(())
}

/// Frames sent with [`send_with_deadline`], of every stream of the connection (route them by
/// [`Frame::stream`]). Frames cancelled at their deadline are skipped.
pub struct DeadlineReceiver {
    connection: quinn::Connection,
    max_bytes: usize,
}

impl DeadlineReceiver {
    /// Frames of at most `max_bytes` (larger ones are skipped).
    pub fn new(connection: quinn::Connection, max_bytes: usize) -> Self {
        Self { connection, max_bytes }
    }

    /// The next frame; `None` when the connection closed.
    pub async fn next(&mut self) -> StreamResult<Option<Frame>> {
        loop {
            let mut stream = match self.connection.accept_uni().await {
                Ok(s) => s,
                Err(quinn::ConnectionError::ApplicationClosed(_) | quinn::ConnectionError::LocallyClosed) => {
                    return Ok(None);
                }
                Err(e) => return Err(StreamError::Closed(e.to_string())),
            };
            // A reset (stale) frame or one too large: skipped
            if let Ok(bytes) = stream.read_to_end(self.max_bytes).await
                && let Some(frame) = datagram::decode(&bytes)
            {
                return Ok(Some(frame));
            }
        }
    }
}

/// Frames sent with [`send_datagrams`], of every stream of the connection, put back together.
pub struct DatagramReceiver {
    connection: quinn::Connection,
    reassembler: Reassembler,
}

impl DatagramReceiver {
    /// Incomplete frames are dropped after `deadline_ms`.
    pub fn new(connection: quinn::Connection, deadline_ms: u32) -> Self {
        Self { connection, reassembler: Reassembler::new(deadline_ms) }
    }

    /// Frames dropped incomplete so far.
    pub fn expired(&self) -> u64 {
        self.reassembler.expired
    }

    /// The next whole frame; `None` when the connection closed.
    pub async fn next(&mut self) -> StreamResult<Option<Frame>> {
        loop {
            let bytes = match self.connection.read_datagram().await {
                Ok(b) => b,
                Err(quinn::ConnectionError::ApplicationClosed(_) | quinn::ConnectionError::LocallyClosed) => {
                    return Ok(None);
                }
                Err(e) => return Err(StreamError::Closed(e.to_string())),
            };
            if let Some(frame) = self.reassembler.push(&bytes) {
                return Ok(Some(frame));
            }
        }
    }
}
