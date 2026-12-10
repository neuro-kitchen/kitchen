//! [`Incoming`]: the one owner of what a live connection receives.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use super::{TAG_APP, TAG_FRAME};
use crate::Frame;
use crate::datagram::{self, Reassembler};

/// Frames of one stream, from [`Incoming::frames`]; `None` once the connection closed or the
/// stream was closed.
pub type FrameReceiver = mpsc::Receiver<Frame>;

/// Frames kept for each stream nobody receives yet (a subscription's answer and its first frames
/// may cross); the oldest go first.
const EARLY_FRAMES: usize = 16;
/// Streams with early frames kept at once.
const EARLY_STREAMS: usize = 64;
/// Frames waiting in one stream's channel; a receiver that falls this far behind loses the newest
/// (live data: never block the connection for one slow view).
const CHANNEL_FRAMES: usize = 256;

#[derive(Default)]
struct Routes {
    open: HashMap<u16, mpsc::Sender<Frame>>,
    early: HashMap<u16, VecDeque<Frame>>,
    closed: bool,
}

impl Routes {
    fn route(&mut self, frame: Frame, dropped: &AtomicU64) {
        if self.closed {
            return;
        }
        if let Some(sender) = self.open.get(&frame.stream) {
            if sender.try_send(frame).is_err() {
                dropped.fetch_add(1, Ordering::Relaxed);
            }
            return;
        }
        if self.early.len() >= EARLY_STREAMS && !self.early.contains_key(&frame.stream) {
            dropped.fetch_add(1, Ordering::Relaxed);
            return;
        }
        let early = self.early.entry(frame.stream).or_default();
        if early.len() == EARLY_FRAMES {
            early.pop_front();
            dropped.fetch_add(1, Ordering::Relaxed);
        }
        early.push_back(frame);
    }

    fn close(&mut self) {
        self.closed = true;
        self.open.clear();
        self.early.clear();
    }
}

/// Everything a live connection receives, routed: frames (sent with a deadline, or as datagrams)
/// to the receiver of their stream, and the app's own one-way streams to
/// [`Incoming::next_app_stream`]. One per connection; nothing else may accept its streams or
/// read its datagrams.
pub struct Incoming {
    routes: Arc<Mutex<Routes>>,
    app: tokio::sync::Mutex<mpsc::Receiver<quinn::RecvStream>>,
    dropped: Arc<AtomicU64>,
    expired: Arc<AtomicU64>,
    tasks: [JoinHandle<()>; 2],
}

impl Incoming {
    /// Starts receiving on `connection` (in the current tokio runtime): frames of at most
    /// `max_frame_bytes`, sliced frames dropped when incomplete after `deadline_ms`.
    pub fn start(connection: quinn::Connection, max_frame_bytes: usize, deadline_ms: u32) -> Self {
        let routes = Arc::new(Mutex::new(Routes::default()));
        let dropped = Arc::new(AtomicU64::new(0));
        let expired = Arc::new(AtomicU64::new(0));
        let (app_tx, app_rx) = mpsc::channel(64);

        let streams = {
            let (connection, routes, dropped) = (connection.clone(), routes.clone(), dropped.clone());
            tokio::spawn(async move {
                while let Ok(mut stream) = connection.accept_uni().await {
                    let (routes, dropped, app_tx) = (routes.clone(), dropped.clone(), app_tx.clone());
                    // Each stream read on its own: a slow one never holds up the next
                    tokio::spawn(async move {
                        let mut tag = [0u8; 1];
                        if stream.read_exact(&mut tag).await.is_err() {
                            return;
                        }
                        match tag[0] {
                            TAG_APP => {
                                let _ = app_tx.send(stream).await;
                            }
                            // A frame cancelled at its deadline (reset) is skipped
                            TAG_FRAME => {
                                if let Ok(bytes) = stream.read_to_end(max_frame_bytes).await
                                    && let Some(frame) = datagram::decode(&bytes)
                                {
                                    lock(&routes).route(frame, &dropped);
                                }
                            }
                            _ => {
                                let _ = stream.stop(quinn::VarInt::from_u32(0));
                            }
                        }
                    });
                }
                lock(&routes).close();
            })
        };

        let datagrams = {
            let (routes, dropped, expired) = (routes.clone(), dropped.clone(), expired.clone());
            tokio::spawn(async move {
                let mut reassembler = Reassembler::new(deadline_ms, max_frame_bytes);
                while let Ok(bytes) = connection.read_datagram().await {
                    let frame = reassembler.push(&bytes);
                    expired.store(reassembler.expired, Ordering::Relaxed);
                    if let Some(frame) = frame {
                        lock(&routes).route(frame, &dropped);
                    }
                }
                lock(&routes).close();
            })
        };

        Self { routes, app: tokio::sync::Mutex::new(app_rx), dropped, expired, tasks: [streams, datagrams] }
    }

    /// The frames of `stream` from now on, after any that arrived before this call. Asking again
    /// for the same stream replaces the receiver (the old one ends).
    pub fn frames(&self, stream: u16) -> FrameReceiver {
        let (tx, rx) = mpsc::channel(CHANNEL_FRAMES);
        let mut routes = lock(&self.routes);
        if routes.closed {
            return rx;
        }
        for frame in routes.early.remove(&stream).unwrap_or_default() {
            let _ = tx.try_send(frame);
        }
        routes.open.insert(stream, tx);
        rx
    }

    /// Stops receiving `stream`: its receiver ends, later frames of it are dropped.
    pub fn close(&self, stream: u16) {
        let mut routes = lock(&self.routes);
        routes.open.remove(&stream);
        routes.early.remove(&stream);
    }

    /// The next one-way stream of the app's own protocol (past its tag); `None` once the
    /// connection closed.
    pub async fn next_app_stream(&self) -> Option<quinn::RecvStream> {
        self.app.lock().await.recv().await
    }

    /// Frames dropped so far: a receiver too far behind, or no receiver for long.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::Relaxed)
    }

    /// Sliced frames dropped incomplete so far.
    pub fn expired(&self) -> u64 {
        self.expired.load(Ordering::Relaxed)
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        for task in &self.tasks {
            task.abort();
        }
    }
}

fn lock(routes: &Mutex<Routes>) -> std::sync::MutexGuard<'_, Routes> {
    routes.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn early_frames_are_kept_then_handed_over() {
        let dropped = AtomicU64::new(0);
        let mut routes = Routes::default();
        for i in 0..(EARLY_FRAMES as u64 + 2) {
            routes.route(Frame { stream: 4, sequence: i, ..Default::default() }, &dropped);
        }
        assert_eq!(dropped.load(Ordering::Relaxed), 2, "the oldest two went");
        assert_eq!(routes.early[&4].front().map(|f| f.sequence), Some(2));
        routes.close();
        routes.route(Frame { stream: 4, ..Default::default() }, &dropped);
        assert!(routes.early.is_empty(), "nothing kept once closed");
    }
}
