//! Frames as QUIC datagrams (RFC 9221): each datagram is a 48-byte little-endian [`Header`] and
//! one slice of the frame's data, at most one packet, so nothing is retransmitted and nothing
//! waits behind a lost packet. A frame larger than a packet is sliced; the [`Reassembler`] puts it
//! back together and drops frames still incomplete after their deadline, so its memory stays
//! bounded.
//!
//! The same header with one slice ([`encode`], [`decode`]) is how a frame travels on its own
//! stream ([`crate::Delivery::Deadline`]).
//!
//! Moved from dsp-kitchen `dspk-stream` (live/quic/datagram.rs), on [`Frame`] instead of dspk's
//! `TapFrame`, with one reassembler for every stream of a connection (it was one per tap and
//! dropped the other taps' datagrams), and the samples lost before a frame carried (the 40-byte
//! header dropped them).

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::Frame;

/// Bytes of [`Header`].
pub const HEADER_BYTES: usize = 48;
/// [`Header::flags`]: the frame is a keyframe.
pub const FLAG_KEYFRAME: u16 = 1 << 0;
/// The smallest slice of data a datagram carries, whatever the path's packet size says.
pub const MIN_SLICE: usize = 64;

/// What every datagram starts with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub stream: u16,
    pub flags: u16,
    /// The frame's sequence, its low 32 bits (enough to tell frames in flight apart).
    pub sequence: u32,
    pub first_sample: u64,
    pub count: u32,
    pub slice: u16,
    pub slices: u16,
    pub source_time_ns: u64,
    pub sent_unix_ns: u64,
    pub lost_before: u64,
}

impl Header {
    fn of(frame: &Frame, slice: u16, slices: u16) -> Self {
        Self {
            stream: frame.stream,
            flags: if frame.keyframe { FLAG_KEYFRAME } else { 0 },
            sequence: frame.sequence as u32,
            first_sample: frame.first_sample,
            count: frame.count,
            slice,
            slices,
            source_time_ns: frame.source_time_ns,
            sent_unix_ns: frame.sent_unix_ns,
            lost_before: frame.lost_before,
        }
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.stream.to_le_bytes());
        out.extend_from_slice(&self.flags.to_le_bytes());
        out.extend_from_slice(&self.sequence.to_le_bytes());
        out.extend_from_slice(&self.first_sample.to_le_bytes());
        out.extend_from_slice(&self.count.to_le_bytes());
        out.extend_from_slice(&self.slice.to_le_bytes());
        out.extend_from_slice(&self.slices.to_le_bytes());
        out.extend_from_slice(&self.source_time_ns.to_le_bytes());
        out.extend_from_slice(&self.sent_unix_ns.to_le_bytes());
        out.extend_from_slice(&self.lost_before.to_le_bytes());
    }

    /// The header and the slice after it; `None` when `buf` is shorter than a header.
    pub fn decode(buf: &[u8]) -> Option<(Self, &[u8])> {
        if buf.len() < HEADER_BYTES {
            return None;
        }
        let u16_at = |i: usize| u16::from_le_bytes([buf[i], buf[i + 1]]);
        let u32_at = |i: usize| u32::from_le_bytes([buf[i], buf[i + 1], buf[i + 2], buf[i + 3]]);
        let u64_at = |i: usize| u64::from_le_bytes(buf[i..i + 8].try_into().unwrap_or_default());
        let header = Self {
            stream: u16_at(0),
            flags: u16_at(2),
            sequence: u32_at(4),
            first_sample: u64_at(8),
            count: u32_at(16),
            slice: u16_at(20),
            slices: u16_at(22),
            source_time_ns: u64_at(24),
            sent_unix_ns: u64_at(32),
            lost_before: u64_at(40),
        };
        Some((header, &buf[HEADER_BYTES..]))
    }

    fn frame(&self, data: Vec<u8>) -> Frame {
        Frame {
            stream: self.stream,
            sequence: u64::from(self.sequence),
            first_sample: self.first_sample,
            count: self.count,
            source_time_ns: self.source_time_ns,
            sent_unix_ns: self.sent_unix_ns,
            lost_before: self.lost_before,
            keyframe: self.flags & FLAG_KEYFRAME != 0,
            data,
        }
    }
}

/// `frame` whole, as one header and its data (a frame on a stream of its own).
pub fn encode(frame: &Frame) -> Vec<u8> {
    let mut out = Vec::with_capacity(HEADER_BYTES + frame.data.len());
    Header::of(frame, 0, 1).encode(&mut out);
    out.extend_from_slice(&frame.data);
    out
}

/// A frame written by [`encode`]; `None` when it is not one (short, or a slice of a larger one).
pub fn decode(buf: &[u8]) -> Option<Frame> {
    let (header, data) = Header::decode(buf)?;
    (header.slices == 1 && header.slice == 0).then(|| header.frame(data.to_vec()))
}

/// Slices of at most `max_datagram` bytes (the path's datagram size), each passed to `emit` in a
/// buffer reused from one to the next (no allocation per datagram on the sending path). `emit`
/// returns false to stop (the connection refused one).
#[derive(Default)]
pub struct Slicer {
    buf: Vec<u8>,
}

impl Slicer {
    pub fn with_capacity(bytes: usize) -> Self {
        Self { buf: Vec::with_capacity(bytes) }
    }

    pub fn slice(&mut self, frame: &Frame, max_datagram: usize, mut emit: impl FnMut(&[u8]) -> bool) {
        let per = max_datagram.saturating_sub(HEADER_BYTES).max(MIN_SLICE);
        let total = frame.data.len();
        let slices = total.div_ceil(per).clamp(1, u16::MAX as usize) as u16;
        for i in 0..slices {
            let start = (i as usize * per).min(total);
            let end = (start + per).min(total);
            self.buf.clear();
            Header::of(frame, i, slices).encode(&mut self.buf);
            self.buf.extend_from_slice(&frame.data[start..end]);
            if !emit(&self.buf) {
                break;
            }
        }
    }
}

/// `frame` sliced into datagrams of at most `max_datagram` bytes.
pub fn slices(frame: &Frame, max_datagram: usize) -> Vec<Vec<u8>> {
    let mut out = Vec::new();
    Slicer::default().slice(frame, max_datagram, |d| {
        out.push(d.to_vec());
        true
    });
    out
}

struct Partial {
    header: Header,
    slices: Vec<Option<Vec<u8>>>,
    received: usize,
    started: Instant,
}

/// Puts sliced frames back together, for every stream of a connection. A frame still incomplete
/// after the deadline is dropped (counted in [`Reassembler::expired`]); at most
/// [`Reassembler::MAX_IN_FLIGHT`] frames are kept, the oldest dropped first.
pub struct Reassembler {
    deadline: Duration,
    in_flight: HashMap<(u16, u32), Partial>,
    /// Frames dropped incomplete.
    pub expired: u64,
}

impl Reassembler {
    /// Frames kept while incomplete.
    pub const MAX_IN_FLIGHT: usize = 64;

    /// Incomplete frames are dropped after `deadline_ms` (0: [`crate::DEFAULT_DEADLINE_MS`]).
    pub fn new(deadline_ms: u32) -> Self {
        let ms = if deadline_ms == 0 { crate::DEFAULT_DEADLINE_MS } else { deadline_ms };
        Self { deadline: Duration::from_millis(u64::from(ms)), in_flight: HashMap::new(), expired: 0 }
    }

    /// One datagram; the frame when it was its last missing slice.
    pub fn push(&mut self, datagram: &[u8]) -> Option<Frame> {
        self.push_at(datagram, Instant::now())
    }

    fn push_at(&mut self, datagram: &[u8], now: Instant) -> Option<Frame> {
        let (header, data) = Header::decode(datagram)?;
        if header.slices == 0 || header.slice >= header.slices {
            return None;
        }
        // One slice: the whole frame, nothing kept
        if header.slices == 1 {
            return Some(header.frame(data.to_vec()));
        }
        let before = self.in_flight.len();
        self.in_flight.retain(|_, p| now.duration_since(p.started) <= self.deadline);
        self.expired += (before - self.in_flight.len()) as u64;
        let key = (header.stream, header.sequence);
        if self.in_flight.len() >= Self::MAX_IN_FLIGHT
            && !self.in_flight.contains_key(&key)
            && let Some(oldest) = self.in_flight.iter().min_by_key(|(_, p)| p.started).map(|(k, _)| *k)
        {
            self.in_flight.remove(&oldest);
            self.expired += 1;
        }
        let partial = self.in_flight.entry(key).or_insert_with(|| Partial {
            header,
            slices: vec![None; header.slices as usize],
            received: 0,
            started: now,
        });
        let i = header.slice as usize;
        if i < partial.slices.len() && partial.slices[i].is_none() {
            partial.slices[i] = Some(data.to_vec());
            partial.received += 1;
        }
        if partial.received < partial.slices.len() {
            return None;
        }
        let done = self.in_flight.remove(&key)?;
        let data = done.slices.into_iter().flatten().flatten().collect();
        Some(done.header.frame(data))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(stream: u16, sequence: u64, bytes: usize) -> Frame {
        Frame {
            stream,
            sequence,
            first_sample: 999,
            count: 1,
            source_time_ns: 123_456,
            sent_unix_ns: 789_000,
            lost_before: 3,
            keyframe: true,
            data: (0..bytes).map(|i| (i % 251) as u8).collect(),
        }
    }

    #[test]
    fn sliced_out_of_order_and_put_back() {
        let f = frame(7, 42, 2500);
        let parts = slices(&f, 1000);
        assert_eq!(parts.len(), 3);
        assert!(parts.iter().all(|p| p.len() <= 1000));
        let mut r = Reassembler::new(100);
        assert!(r.push(&parts[2]).is_none());
        assert!(r.push(&parts[0]).is_none());
        assert_eq!(r.push(&parts[1]), Some(f.clone()));
        // One packet: no reassembly
        let small = Frame { data: vec![1, 2, 3, 4], ..f };
        assert_eq!(r.push(&slices(&small, 1200)[0]), Some(small));
    }

    #[test]
    fn streams_of_one_connection_are_kept_apart() {
        let (a, b) = (frame(1, 5, 2000), frame(2, 5, 2000));
        let (pa, pb) = (slices(&a, 1100), slices(&b, 1100));
        let mut r = Reassembler::new(100);
        assert!(r.push(&pa[0]).is_none());
        assert!(r.push(&pb[0]).is_none());
        assert_eq!(r.push(&pb[1]), Some(b));
        assert_eq!(r.push(&pa[1]), Some(a));
    }

    #[test]
    fn incomplete_frames_expire() {
        let parts = slices(&frame(1, 1, 2000), 1100);
        let mut r = Reassembler::new(10);
        let t0 = Instant::now();
        assert!(r.push_at(&parts[0], t0).is_none());
        // Its second slice arrives after the deadline: the first was dropped, the frame never completes
        assert!(r.push_at(&parts[1], t0 + Duration::from_millis(20)).is_none());
        assert_eq!(r.expired, 1);
    }

    #[test]
    fn a_whole_frame_round_trips() {
        let f = frame(3, 9, 300);
        assert_eq!(decode(&encode(&f)), Some(f.clone()));
        assert_eq!(decode(&slices(&frame(3, 9, 3000), 1000)[0]), None, "a slice is not a whole frame");
    }
}
