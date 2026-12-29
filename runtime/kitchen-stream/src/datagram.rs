//! Frames as QUIC datagrams (RFC 9221): each datagram is a 52-byte little-endian [`Header`] and
//! one slice of the frame's data, at most one packet, so nothing is retransmitted and nothing
//! waits behind a lost packet. A frame larger than a packet is sliced (at most [`MAX_SLICES`]); the
//! [`Reassembler`] puts it back together and drops frames still incomplete after their deadline,
//! or larger than it accepts, so its memory stays bounded.
//!
//! Every field of a [`Frame`] and every byte of its data arrive exactly as sent: nothing is
//! narrowed, and a frame that cannot be sent whole is refused ([`TooLarge`]), never cut.
//!
//! The same header with one slice ([`encode`], [`decode`]) is how a frame travels on its own
//! stream ([`crate::Delivery::Deadline`]).
//!
//! Moved from dsp-kitchen `dspk-stream` (live/quic/datagram.rs), on [`Frame`] instead of dspk's
//! `TapFrame`. Changed on the way: one reassembler for every stream of a connection (it was one
//! per tap and dropped the other taps' datagrams); the samples lost before a frame are carried;
//! the whole 64-bit sequence is carried (it kept 32 bits); a frame needing more than 65 535 slices
//! is refused (the count was clamped and the end of the data silently dropped); the reassembler
//! has a size limit.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use crate::Frame;

/// Bytes of [`Header`].
pub const HEADER_BYTES: usize = 52;
/// [`Header::flags`]: the frame is a keyframe.
pub const FLAG_KEYFRAME: u16 = 1 << 0;
/// The smallest slice of data a datagram carries, whatever the path's packet size says.
pub const MIN_SLICE: usize = 64;
/// The most slices one frame may have (the header counts them in 16 bits).
pub const MAX_SLICES: usize = u16::MAX as usize;

/// What every datagram starts with. Layout (little-endian): stream u16 @0, flags u16 @2, slice
/// u16 @4, slices u16 @6, count u32 @8, sequence u64 @12, first_sample u64 @20, source_time_ns u64
/// @28, sent_unix_ns u64 @36, lost_before u64 @44.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub stream: u16,
    pub flags: u16,
    pub slice: u16,
    pub slices: u16,
    pub count: u32,
    pub sequence: u64,
    pub first_sample: u64,
    pub source_time_ns: u64,
    pub sent_unix_ns: u64,
    pub lost_before: u64,
}

impl Header {
    fn of(frame: &Frame, slice: u16, slices: u16) -> Self {
        Self {
            stream: frame.stream,
            flags: if frame.keyframe { FLAG_KEYFRAME } else { 0 },
            slice,
            slices,
            count: frame.count,
            sequence: frame.sequence,
            first_sample: frame.first_sample,
            source_time_ns: frame.source_time_ns,
            sent_unix_ns: frame.sent_unix_ns,
            lost_before: frame.lost_before,
        }
    }

    pub fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.stream.to_le_bytes());
        out.extend_from_slice(&self.flags.to_le_bytes());
        out.extend_from_slice(&self.slice.to_le_bytes());
        out.extend_from_slice(&self.slices.to_le_bytes());
        out.extend_from_slice(&self.count.to_le_bytes());
        out.extend_from_slice(&self.sequence.to_le_bytes());
        out.extend_from_slice(&self.first_sample.to_le_bytes());
        out.extend_from_slice(&self.source_time_ns.to_le_bytes());
        out.extend_from_slice(&self.sent_unix_ns.to_le_bytes());
        out.extend_from_slice(&self.lost_before.to_le_bytes());
    }

    /// The header and the slice after it; `None` when `buf` is shorter than a header.
    pub fn decode(buf: &[u8]) -> Option<(Self, &[u8])> {
        let head: &[u8; HEADER_BYTES] = buf.get(..HEADER_BYTES)?.try_into().ok()?;
        let u16_at = |i: usize| u16::from_le_bytes([head[i], head[i + 1]]);
        let u32_at = |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
        let u64_at = |i: usize| {
            let mut b = [0u8; 8];
            b.copy_from_slice(&head[i..i + 8]);
            u64::from_le_bytes(b)
        };
        let header = Self {
            stream: u16_at(0),
            flags: u16_at(2),
            slice: u16_at(4),
            slices: u16_at(6),
            count: u32_at(8),
            sequence: u64_at(12),
            first_sample: u64_at(20),
            source_time_ns: u64_at(28),
            sent_unix_ns: u64_at(36),
            lost_before: u64_at(44),
        };
        Some((header, &buf[HEADER_BYTES..]))
    }

    fn frame(&self, data: Vec<u8>) -> Frame {
        Frame {
            stream: self.stream,
            sequence: self.sequence,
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
    encode_into(frame, &mut out);
    out
}

/// The header [`encode`] puts before a whole frame's data.
pub fn whole_header(frame: &Frame) -> [u8; HEADER_BYTES] {
    let mut out = Vec::with_capacity(HEADER_BYTES);
    Header::of(frame, 0, 1).encode(&mut out);
    out.try_into().expect("a header is HEADER_BYTES")
}

/// [`encode`] into `out` (cleared first), reusing its memory.
pub fn encode_into(frame: &Frame, out: &mut Vec<u8>) {
    out.clear();
    Header::of(frame, 0, 1).encode(out);
    out.extend_from_slice(&frame.data);
}

/// A frame written by [`encode`]; `None` when it is not one (short, or a slice of a larger one).
pub fn decode(buf: &[u8]) -> Option<Frame> {
    let (header, data) = Header::decode(buf)?;
    (header.slices == 1 && header.slice == 0).then(|| header.frame(data.to_vec()))
}

/// A frame that needs more than [`MAX_SLICES`] datagrams at this datagram size: send it on a
/// stream, or split it at the source (video in slices of lines, signals in shorter blocks).
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("a frame of {bytes} bytes needs {slices} datagrams of {max_datagram} bytes (at most {MAX_SLICES})")]
pub struct TooLarge {
    pub bytes: usize,
    pub slices: usize,
    pub max_datagram: usize,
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

    /// Sends `frame` as datagrams through `emit`; nothing is sent when it is [`TooLarge`].
    pub fn slice(
        &mut self,
        frame: &Frame,
        max_datagram: usize,
        mut emit: impl FnMut(&[u8]) -> bool,
    ) -> Result<(), TooLarge> {
        let per = max_datagram.saturating_sub(HEADER_BYTES).max(MIN_SLICE);
        let total = frame.data.len();
        let needed = total.div_ceil(per).max(1);
        if needed > MAX_SLICES {
            return Err(TooLarge { bytes: total, slices: needed, max_datagram });
        }
        let slices = needed as u16;
        for i in 0..slices {
            let start = i as usize * per;
            let end = (start + per).min(total);
            self.buf.clear();
            Header::of(frame, i, slices).encode(&mut self.buf);
            self.buf.extend_from_slice(&frame.data[start..end]);
            if !emit(&self.buf) {
                break;
            }
        }
        Ok(())
    }
}

/// `frame` sliced into datagrams of at most `max_datagram` bytes.
pub fn slices(frame: &Frame, max_datagram: usize) -> Result<Vec<Vec<u8>>, TooLarge> {
    let mut out = Vec::new();
    Slicer::default().slice(frame, max_datagram, |d| {
        out.push(d.to_vec());
        true
    })?;
    Ok(out)
}

/// A frame being put back together: one buffer for its data, each slice copied straight to its
/// place (every slice but the last has the same length, the sender's `per`; known from the
/// first such slice to arrive, the last one held until then).
struct Partial {
    header: Header,
    data: Vec<u8>,
    /// The slices' length (every one but the last), once a slice other than the last arrived.
    per: Option<usize>,
    /// The last slice, while `per` is not known yet.
    last: Option<Vec<u8>>,
    /// The last slice's length, once placed.
    last_len: Option<usize>,
    have: Vec<bool>,
    received: usize,
    started: Instant,
}

impl Partial {
    fn new(header: Header, started: Instant) -> Self {
        Self {
            header,
            data: Vec::new(),
            per: None,
            last: None,
            last_len: None,
            have: vec![false; header.slices as usize],
            received: 0,
            started,
        }
    }

    /// Places slice `i`; `Err` when it cannot be part of this frame (a length that disagrees) or
    /// the frame grows past `max` bytes.
    fn place(&mut self, i: usize, slice: &[u8], max: usize) -> Result<(), ()> {
        let n = self.have.len();
        let is_last = i + 1 == n;
        if !is_last {
            match self.per {
                Some(per) if per != slice.len() => return Err(()),
                Some(_) => {}
                None => {
                    let per = slice.len();
                    // The frame is at least every full slice and one byte of the last
                    if per == 0 || per * (n - 1) >= max {
                        return Err(());
                    }
                    self.per = Some(per);
                    self.data.reserve_exact(per * n);
                    self.data.resize(per * (n - 1), 0);
                    if let Some(last) = self.last.take() {
                        self.put_last(&last, max)?;
                    }
                }
            }
            let at = i * self.per.expect("set above");
            self.data[at..at + slice.len()].copy_from_slice(slice);
        } else if self.per.is_some() {
            self.put_last(slice, max)?;
        } else {
            if slice.len() > max {
                return Err(());
            }
            self.last = Some(slice.to_vec());
        }
        self.have[i] = true;
        self.received += 1;
        Ok(())
    }

    fn put_last(&mut self, slice: &[u8], max: usize) -> Result<(), ()> {
        let per = self.per.expect("known");
        if slice.len() > per || per * (self.have.len() - 1) + slice.len() > max {
            return Err(());
        }
        self.data.extend_from_slice(slice);
        self.last_len = Some(slice.len());
        Ok(())
    }
}

/// Puts sliced frames back together, for every stream of a connection. A frame still incomplete
/// after the deadline, or growing past the largest frame accepted, is dropped (counted in
/// [`Reassembler::expired`]); at most [`Reassembler::MAX_IN_FLIGHT`] frames are kept, the oldest
/// dropped first.
pub struct Reassembler {
    deadline: Duration,
    max_frame_bytes: usize,
    in_flight: HashMap<(u16, u64), Partial>,
    /// Frames dropped incomplete.
    pub expired: u64,
}

impl Reassembler {
    /// Frames kept while incomplete.
    pub const MAX_IN_FLIGHT: usize = 64;

    /// Incomplete frames are dropped after `deadline_ms` (0: [`crate::DEFAULT_DEADLINE_MS`]);
    /// frames larger than `max_frame_bytes` are dropped.
    pub fn new(deadline_ms: u32, max_frame_bytes: usize) -> Self {
        let ms = if deadline_ms == 0 { crate::DEFAULT_DEADLINE_MS } else { deadline_ms };
        Self { deadline: Duration::from_millis(u64::from(ms)), max_frame_bytes, in_flight: HashMap::new(), expired: 0 }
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
            if data.len() > self.max_frame_bytes {
                self.expired += 1;
                return None;
            }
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
        let partial = self.in_flight.entry(key).or_insert_with(|| Partial::new(header, now));
        // A slice that disagrees with the frame's first one (another slice count or fields) is
        // not part of it
        let mut same = header;
        same.slice = partial.header.slice;
        if same != partial.header {
            return None;
        }
        let i = header.slice as usize;
        if !partial.have[i] && partial.place(i, data, self.max_frame_bytes).is_err() {
            self.in_flight.remove(&key);
            self.expired += 1;
            return None;
        }
        if partial.received < partial.have.len() {
            return None;
        }
        let done = self.in_flight.remove(&key)?;
        Some(done.header.frame(done.data))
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

    fn parts(f: &Frame, max_datagram: usize) -> Vec<Vec<u8>> {
        slices(f, max_datagram).expect("fits")
    }

    /// f32 samples whose bits a careless path changes: NaNs with payloads, both zeros, subnormals,
    /// infinities, extremes; as a signal's bytes.
    fn awkward_samples(n: usize) -> Vec<u8> {
        let special = [
            f32::from_bits(0x7fc0_0001), // quiet NaN with a payload
            f32::from_bits(0x7f80_0001), // signalling NaN
            f32::from_bits(0xffc0_1234), // negative NaN
            -0.0,
            0.0,
            f32::from_bits(1),           // smallest subnormal
            f32::from_bits(0x8000_0001), // negative subnormal
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::MAX,
            f32::MIN_POSITIVE,
            1.0e-40,
        ];
        (0..n).flat_map(|i| special[i % special.len()].to_bits().to_le_bytes()).collect()
    }

    #[test]
    fn every_field_and_bit_arrives_as_sent() {
        let extremes = Frame {
            stream: u16::MAX,
            sequence: u64::MAX,
            first_sample: u64::MAX - 1,
            count: u32::MAX,
            source_time_ns: u64::MAX,
            sent_unix_ns: 0,
            lost_before: u64::MAX,
            keyframe: false,
            data: awkward_samples(10_007),
        };
        for max_datagram in [HEADER_BYTES + MIN_SLICE, 117, 1200, 1452, 9000, 65_527] {
            let mut sent = parts(&extremes, max_datagram);
            assert!(sent.iter().all(|d| d.len() <= max_datagram.max(HEADER_BYTES + MIN_SLICE)));
            // Arrive backwards, every slice of a sliced frame twice. (A frame in one datagram is
            // not looked at again: QUIC drops duplicate packets before the app sees them,
            // RFC 9000 §12.3.)
            sent.reverse();
            let times = if sent.len() > 1 { 2 } else { 1 };
            let doubled: Vec<&Vec<u8>> = sent.iter().flat_map(|d| std::iter::repeat_n(d, times)).collect();
            let mut r = Reassembler::new(1000, usize::MAX);
            let got: Vec<Frame> = doubled.iter().filter_map(|d| r.push(d)).collect();
            assert_eq!(got.len(), 1, "one frame at {max_datagram} B");
            assert_eq!(got[0], extremes, "every field at {max_datagram} B");
            let bits = |b: &[u8]| -> Vec<u32> { b.as_chunks::<4>().0.iter().map(|c| u32::from_le_bytes(*c)).collect() };
            assert_eq!(bits(&got[0].data), bits(&extremes.data), "every sample's bits");
        }
        assert_eq!(decode(&encode(&extremes)), Some(extremes), "on a stream of its own");
    }

    #[test]
    fn a_frame_too_large_is_refused_never_cut() {
        let max_datagram = HEADER_BYTES + MIN_SLICE;
        let fits = Frame { data: vec![7; MAX_SLICES * MIN_SLICE], ..Default::default() };
        assert_eq!(parts(&fits, max_datagram).len(), MAX_SLICES);
        let over = Frame { data: vec![7; MAX_SLICES * MIN_SLICE + 1], ..Default::default() };
        let mut sent = 0;
        let refused = Slicer::default().slice(&over, max_datagram, |_| {
            sent += 1;
            true
        });
        assert_eq!(refused, Err(TooLarge { bytes: over.data.len(), slices: MAX_SLICES + 1, max_datagram }));
        assert_eq!(sent, 0, "nothing of it is sent");
    }

    #[test]
    fn the_reassembler_keeps_to_its_limit() {
        let mut r = Reassembler::new(1000, 2500);
        let fits = frame(1, 1, 2500);
        let got: Vec<Frame> = parts(&fits, 1000).iter().filter_map(|d| r.push(d)).collect();
        assert_eq!(got, [fits]);
        let over = frame(1, 2, 2501);
        assert!(parts(&over, 1000).iter().all(|d| r.push(d).is_none()));
        assert!(r.push(&encode(&frame(1, 3, 2501))).is_none(), "nor whole");
        assert_eq!(r.expired, 2);
    }

    #[test]
    fn slices_that_disagree_are_not_mixed() {
        let a = frame(1, 5, 2000);
        let b = Frame { first_sample: 1, ..a.clone() };
        let (pa, pb) = (parts(&a, 1100), parts(&b, 1100));
        let mut r = Reassembler::new(1000, usize::MAX);
        assert!(r.push(&pa[0]).is_none());
        assert!(r.push(&pb[1]).is_none(), "same stream and sequence, another frame");
        assert_eq!(r.push(&pa[1]), Some(a));
    }

    #[test]
    fn sliced_out_of_order_and_put_back() {
        let f = frame(7, 42, 2500);
        let sent = parts(&f, 1000);
        assert_eq!(sent.len(), 3);
        let mut r = Reassembler::new(100, usize::MAX);
        assert!(r.push(&sent[2]).is_none());
        assert!(r.push(&sent[0]).is_none());
        assert_eq!(r.push(&sent[1]), Some(f.clone()));
        let small = Frame { data: vec![1, 2, 3, 4], ..f };
        assert_eq!(r.push(&parts(&small, 1200)[0]), Some(small), "one packet: no reassembly");
    }

    #[test]
    fn streams_of_one_connection_are_kept_apart() {
        let (a, b) = (frame(1, 5, 2000), frame(2, 5, 2000));
        let (pa, pb) = (parts(&a, 1100), parts(&b, 1100));
        let mut r = Reassembler::new(100, usize::MAX);
        assert!(r.push(&pa[0]).is_none());
        assert!(r.push(&pb[0]).is_none());
        assert_eq!(r.push(&pb[1]), Some(b));
        assert_eq!(r.push(&pa[1]), Some(a));
    }

    #[test]
    fn incomplete_frames_expire() {
        let sent = parts(&frame(1, 1, 2000), 1100);
        let mut r = Reassembler::new(10, usize::MAX);
        let t0 = Instant::now();
        assert!(r.push_at(&sent[0], t0).is_none());
        // Its second slice arrives after the deadline: the first was dropped, the frame never completes
        assert!(r.push_at(&sent[1], t0 + Duration::from_millis(20)).is_none());
        assert_eq!(r.expired, 1);
    }

    /// The reassembly this replaced (2026-12-10): a buffer per slice, joined byte by byte.
    fn reassembled_before(datagrams: &[Vec<u8>]) -> Option<Frame> {
        let mut slices: Vec<Option<Vec<u8>>> = Vec::new();
        let mut header = None;
        for d in datagrams {
            let (h, data) = Header::decode(d)?;
            if slices.is_empty() {
                slices = vec![None; h.slices as usize];
                header = Some(h);
            }
            slices[h.slice as usize] = Some(data.to_vec());
        }
        let data = slices.into_iter().flatten().flatten().collect();
        Some(header?.frame(data))
    }

    /// What reassembly costs, before and now, on a Neuropixels block (385 channels × 30 samples of
    /// int16, 23 100 B: 20 datagrams of 1 200 B) and a 1 MB video access unit; printed. The same
    /// frames come out of both.
    #[test]
    fn what_reassembly_costs_before_and_now() {
        for (what, bytes) in [("385 ch × 30 samples int16", 385 * 30 * 2), ("1 MB video frame", 1 << 20)] {
            let frames: Vec<Frame> = (0..200).map(|n| frame(1, n, bytes)).collect();
            let sent: Vec<Vec<Vec<u8>>> = frames.iter().map(|f| parts(f, 1200)).collect();
            let rounds = if bytes > 100_000 { 5 } else { 50 };
            let t = Instant::now();
            for _ in 0..rounds {
                for (f, d) in frames.iter().zip(&sent) {
                    assert_eq!(reassembled_before(d).as_ref(), Some(f));
                }
            }
            let before = t.elapsed().as_secs_f64() / (rounds * frames.len()) as f64;
            let mut r = Reassembler::new(1000, usize::MAX);
            let t = Instant::now();
            for _ in 0..rounds {
                for (f, d) in frames.iter().zip(&sent) {
                    let got = d.iter().filter_map(|x| r.push(x)).next();
                    assert_eq!(got.as_ref(), Some(f));
                }
            }
            let now = t.elapsed().as_secs_f64() / (rounds * frames.len()) as f64;
            println!(
                "reassembly, {what} ({} datagrams): before {:.1} µs, now {:.1} µs a frame ({:.1}× faster)",
                sent[0].len(),
                before * 1e6,
                now * 1e6,
                before / now
            );
        }
    }

    #[test]
    fn a_slice_is_not_a_whole_frame() {
        assert_eq!(decode(&parts(&frame(3, 9, 3000), 1000)[0]), None);
        assert_eq!(Header::decode(&[0; HEADER_BYTES - 1]), None, "short");
    }
}
