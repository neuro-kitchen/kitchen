//! Frames over QUIC (quinn): the settings a lab network wants, and the two deliveries that never
//! let live fall behind ([`crate::Delivery::Deadline`], [`crate::Delivery::Datagram`]). The
//! connection is the app's (its TLS and pairing are `kitchen-network`'s); a reliable stream is
//! the app's own protocol on a stream it opens.
//!
//! Every one-way stream on a live connection starts with a byte saying whose it is:
//! [`TAG_FRAME`] (a frame sent with a deadline) or [`TAG_APP`] (the app's own protocol: open it
//! with [`open_app_stream`]). One [`Incoming`] per connection accepts them all and reads every
//! datagram, routes frames by [`Frame::stream`], and hands the app its own streams: two
//! subscriptions never take each other's frames or streams.
//!
//! Moved from dsp-kitchen `dspk-stream` (live/quic/mod.rs `live_transport_config`, the per-tap
//! pumps of live/quic/server.rs and `TapReceiver` of live/quic/client.rs). There, each
//! subscription accepted every stream and read every datagram of the connection, so two
//! subscriptions dropped each other's frames, and one could take the stream a new subscription
//! waited for.

mod incoming;

pub use incoming::{FrameReceiver, Incoming};

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::mpsc::Receiver;

use crate::datagram::{self, Slicer};
use crate::{Frame, StreamError, StreamResult, is_stale, unix_now_ns};

/// First byte of a one-way stream holding one frame ([`send_with_deadline`]).
pub const TAG_FRAME: u8 = b'F';
/// First byte of a one-way stream of the app's own protocol ([`open_app_stream`]).
pub const TAG_APP: u8 = b'A';

/// Opens a one-way stream for the app's own protocol on a live connection: the peer's
/// [`Incoming::next_app_stream`] hands it over, past its tag.
pub async fn open_app_stream(connection: &quinn::Connection) -> StreamResult<quinn::SendStream> {
    let mut stream = connection.open_uni().await.map_err(|e| StreamError::Closed(e.to_string()))?;
    stream.write_all(&[TAG_APP]).await.map_err(|e| StreamError::Closed(e.to_string()))?;
    Ok(stream)
}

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
            let mut bytes = Vec::with_capacity(1 + datagram::HEADER_BYTES + frame.data.len());
            bytes.push(TAG_FRAME);
            bytes.extend_from_slice(&datagram::encode(&frame));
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
/// dropped. Fails at once when the peer does not take datagrams, and on a frame needing more than
/// [`datagram::MAX_SLICES`] datagrams ([`datagram::TooLarge`]).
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
        // A frame too large for datagrams is the sender's mistake: said, never cut
        slicer
            .slice(&frame, size, |d| match connection.send_datagram(bytes::Bytes::copy_from_slice(d)) {
                Ok(()) => true,
                Err(e) => {
                    refused = Some(e.to_string());
                    false
                }
            })
            .map_err(|e| StreamError::Malformed(e.to_string()))?;
        if let Some(e) = refused {
            return Err(StreamError::Closed(e));
        }
    }
    Ok(())
}
