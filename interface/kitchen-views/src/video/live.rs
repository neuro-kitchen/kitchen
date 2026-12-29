//! Live H.264 (feature `h264`): compressed frames as they arrive from a device or a stream,
//! decoded on a thread of their own into a ring of recent frames a view draws from.
//!
//! Arrival never waits on decoding: [`LiveVideo::push`] queues and returns. When the decoder
//! falls behind, or a frame fails to decode, the frames that depend on a lost one would decode
//! wrong (smeared until the next keyframe); so after any loss every frame is dropped until the
//! next keyframe, and the view keeps the last good picture meanwhile ([`LiveStats::waiting`]).
//! Keyframes are told by the sender (`keyframe`) or found in the bytes (an IDR NAL unit,
//! [`has_idr`]).
//!
//! The ring keeps the newest frames within a byte budget, for a short look back while live.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Instant;

use openh264::decoder::Decoder;
use openh264::formats::YUVSource as _;

use crate::video::Frame;

/// Compressed frames waiting for the decoder before newer ones are dropped.
pub const QUEUE: usize = 8;
/// Decoded frames kept for looking back (bytes): about 30 s of 640×480, 4 s of 1080p at 30 fps.
pub const RING_BYTES: usize = 1 << 30;

/// One compressed access unit, Annex B (start codes), as it arrived.
#[derive(Clone, Debug)]
pub struct EncodedFrame {
    /// The frame's number in the stream (a gap means frames were lost on the way).
    pub index: u64,
    /// On the source's clock, in seconds.
    pub time: f64,
    /// A keyframe (IDR, with its parameter sets): decodable on its own. A sender that does not
    /// know says `false`; the bytes are looked at too.
    pub keyframe: bool,
    pub bytes: Vec<u8>,
}

/// What the live video has done, for a status line and for measuring.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct LiveStats {
    /// Frames decoded.
    pub decoded: u64,
    /// Frames dropped (decoder behind, a gap on the way, waiting for a keyframe, failed).
    pub dropped: u64,
    /// Frames that failed to decode.
    pub failed: u64,
    /// Dropping until the next keyframe.
    pub waiting: bool,
    /// The newest frame's number and time, once one is decoded.
    pub newest: Option<(u64, f64)>,
    /// How long the newest frame took from [`LiveVideo::push`] to decoded (seconds).
    pub decode_latency: Option<f64>,
}

/// Decoded frames, newest last, within a byte budget.
#[derive(Debug)]
struct Ring {
    frames: VecDeque<Frame>,
    used: usize,
    budget: usize,
}

impl Ring {
    fn push(&mut self, frame: Frame) {
        self.used += frame.bytes();
        self.frames.push_back(frame);
        while self.used > self.budget && self.frames.len() > 1 {
            let old = self.frames.pop_front().expect("more than one");
            self.used -= old.bytes();
        }
    }
}

struct Shared {
    ring: Mutex<Ring>,
    stats: Mutex<LiveStats>,
    /// Bumped on every decoded frame: a view redraws when it changes.
    generation: AtomicU64,
    /// Set by the decoder on a failure; the sender side then drops until a keyframe.
    lost: AtomicBool,
}

impl Shared {
    fn stats(&self) -> std::sync::MutexGuard<'_, LiveStats> {
        self.stats.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// A live H.264 stream being decoded. Cloning shares it.
#[derive(Clone)]
pub struct LiveVideo {
    queue: mpsc::SyncSender<(EncodedFrame, Instant)>,
    shared: Arc<Shared>,
    /// The sender's side: dropping until a keyframe, and the last frame number seen.
    gate: Arc<Mutex<Gate>>,
}

#[derive(Default)]
struct Gate {
    waiting: bool,
    last: Option<u64>,
}

impl LiveVideo {
    /// A decoder on its own thread (`name` names it), keeping `ring_bytes` of decoded frames.
    /// Until the first keyframe nothing is decoded (a viewer that joins late starts there).
    pub fn start(name: &str, ring_bytes: usize) -> std::io::Result<Self> {
        let shared = Arc::new(Shared {
            ring: Mutex::new(Ring { frames: VecDeque::new(), used: 0, budget: ring_bytes }),
            stats: Mutex::new(LiveStats { waiting: true, ..LiveStats::default() }),
            generation: AtomicU64::new(0),
            lost: AtomicBool::new(false),
        });
        let (queue, frames) = mpsc::sync_channel::<(EncodedFrame, Instant)>(QUEUE);
        let worker = shared.clone();
        std::thread::Builder::new().name(format!("live video {name}")).spawn(move || decode_loop(&frames, &worker))?;
        Ok(Self { queue, shared, gate: Arc::new(Mutex::new(Gate { waiting: true, last: None })) })
    }

    /// Hands one frame to the decoder; never waits. Dropped (and every frame after it until the
    /// next keyframe) when the decoder is behind, when frames before it were lost, or while
    /// waiting for a keyframe.
    pub fn push(&self, frame: EncodedFrame) {
        let keyframe = frame.keyframe || has_idr(&frame.bytes);
        let mut gate = self.gate.lock().unwrap_or_else(|e| e.into_inner());
        let gap = gate.last.is_some_and(|l| frame.index != l.wrapping_add(1));
        gate.last = Some(frame.index);
        if gap || self.shared.lost.swap(false, Ordering::Relaxed) {
            gate.waiting = true;
        }
        if gate.waiting && !keyframe {
            self.drop_one(true);
            return;
        }
        match self.queue.try_send((frame, Instant::now())) {
            Ok(()) => {
                gate.waiting = false;
                self.shared.stats().waiting = false;
            }
            Err(_) => {
                gate.waiting = true;
                self.drop_one(true);
            }
        }
    }

    fn drop_one(&self, waiting: bool) {
        let mut s = self.shared.stats();
        s.dropped += 1;
        s.waiting = waiting;
    }

    /// What it has done so far.
    pub fn stats(&self) -> LiveStats {
        *self.shared.stats()
    }

    /// Changes on every decoded frame.
    pub fn generation(&self) -> u64 {
        self.shared.generation.load(Ordering::Acquire)
    }

    /// The newest decoded frame.
    pub fn latest(&self) -> Option<Frame> {
        self.shared.ring.lock().unwrap_or_else(|e| e.into_inner()).frames.back().cloned()
    }

    /// The frame shown at `time` (the newest at or before it; the oldest kept when `time` is
    /// before them all).
    pub fn at(&self, time: f64) -> Option<Frame> {
        let ring = self.shared.ring.lock().unwrap_or_else(|e| e.into_inner());
        ring.frames.iter().rev().find(|f| f.time <= time).or_else(|| ring.frames.front()).cloned()
    }

    /// The times kept for looking back: the oldest and newest frame's.
    pub fn span(&self) -> Option<(f64, f64)> {
        let ring = self.shared.ring.lock().unwrap_or_else(|e| e.into_inner());
        Some((ring.frames.front()?.time, ring.frames.back()?.time))
    }
}

fn decode_loop(frames: &mpsc::Receiver<(EncodedFrame, Instant)>, shared: &Shared) {
    let mut decoder = match Decoder::new() {
        Ok(d) => d,
        Err(e) => {
            eprintln!("live video: no H.264 decoder: {e}");
            return;
        }
    };
    while let Ok((frame, arrived)) = frames.recv() {
        match decoder.decode(&frame.bytes) {
            Ok(Some(yuv)) => {
                let (w, h) = yuv.dimensions();
                let mut rgba = vec![0u8; w * h * 4];
                yuv.write_rgba8(&mut rgba);
                let index = usize::try_from(frame.index).unwrap_or(usize::MAX);
                let decoded =
                    Frame { index, time: frame.time, width: w as u32, height: h as u32, rgba: Arc::new(rgba) };
                shared.ring.lock().unwrap_or_else(|e| e.into_inner()).push(decoded);
                let mut s = shared.stats();
                s.decoded += 1;
                s.newest = Some((frame.index, frame.time));
                s.decode_latency = Some(arrived.elapsed().as_secs_f64());
                drop(s);
                shared.generation.fetch_add(1, Ordering::Release);
            }
            // Parameter sets alone, or a frame the decoder holds back: nothing to show yet
            Ok(None) => {}
            Err(_) => {
                let mut s = shared.stats();
                s.failed += 1;
                s.dropped += 1;
                s.waiting = true;
                drop(s);
                shared.lost.store(true, Ordering::Relaxed);
            }
        }
    }
}

/// Whether Annex-B `bytes` hold an IDR slice (NAL unit type 5): decodable on its own, given
/// the parameter sets.
pub fn has_idr(bytes: &[u8]) -> bool {
    let mut i = 0;
    while i + 3 < bytes.len() {
        if bytes[i] == 0 && bytes[i + 1] == 0 && bytes[i + 2] == 1 {
            if bytes[i + 3] & 0x1F == 5 {
                return true;
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    false
}
