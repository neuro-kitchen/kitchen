//! The shared-memory ring between threads (as between programs): every frame and byte as
//! written, several readers each at its own pace, a reader that falls behind told what it lost
//! and never handed a torn frame; and what a frame costs, printed.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Barrier};
use std::time::{Duration, Instant};

use kitchen_stream::Frame;
use kitchen_stream::shm::{Reader, ShmError, Writer, path_for};

fn ring(name: &str) -> std::path::PathBuf {
    path_for(&format!("kitchen-stream-test-{name}-{}", std::process::id()))
}

/// A frame whose data says which frame it is, in every byte pattern a careless copy changes.
fn frame(n: u64, bytes: usize) -> Frame {
    let mut data = Vec::with_capacity(bytes);
    let mut x = n.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    while data.len() < bytes {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        data.extend_from_slice(&x.to_le_bytes());
    }
    data.truncate(bytes);
    Frame {
        stream: 3,
        sequence: n,
        first_sample: n * 30,
        count: 30,
        source_time_ns: 1_000_000 * n + 7,
        sent_unix_ns: u64::MAX - n,
        lost_before: n % 5,
        keyframe: n.is_multiple_of(2),
        data,
    }
}

#[test]
fn every_frame_and_byte_arrives_as_written() {
    let path = ring("exact");
    let mut w = Writer::create(&path, 64, 23_200).expect("a ring");
    let mut r = Reader::open(&path).expect("opened").from_oldest();
    for n in 0..40 {
        w.write(&frame(n, 385 * 30 * 2)).expect("written");
    }
    for n in 0..40 {
        let got = r.try_next().expect("a frame");
        assert_eq!(got.lost, 0);
        assert_eq!(got.frame, frame(n, 385 * 30 * 2), "frame {n}");
    }
    assert!(r.try_next().is_none());
}

#[test]
fn a_frame_too_large_is_refused_and_a_reader_starts_at_the_next() {
    let path = ring("large");
    let mut w = Writer::create(&path, 4, 256).expect("a ring");
    assert!(matches!(w.write(&frame(0, 1_000)), Err(ShmError::TooLarge { .. })));
    w.write(&frame(1, 100)).expect("written");
    let mut r = Reader::open(&path).expect("opened");
    assert!(r.try_next().is_none(), "what was there before is skipped");
    w.write(&frame(2, 100)).expect("written");
    assert_eq!(r.try_next().expect("a frame").frame.sequence, 2);
    assert!(Reader::open(path_for("kitchen-stream-test-none")).is_err());
}

#[test]
fn a_reader_that_falls_behind_is_told_what_it_lost() {
    let path = ring("behind");
    let mut w = Writer::create(&path, 8, 512).expect("a ring");
    let mut r = Reader::open(&path).expect("opened");
    for n in 0..20 {
        w.write(&frame(n, 200)).expect("written");
    }
    // 20 written into 8 slots: the oldest that can still be read is 13 (one slot is the next write)
    let first = r.try_next().expect("a frame");
    assert_eq!((first.frame.sequence, first.lost), (13, 13));
    let mut n = 14;
    while let Some(got) = r.try_next() {
        assert_eq!((got.frame.sequence, got.lost), (n, 0));
        n += 1;
    }
    assert_eq!((n, r.lost()), (20, 13));
}

#[test]
fn readers_on_threads_get_every_frame_whole_or_count_it_lost() {
    let path = ring("threads");
    let mut w = Writer::create(&path, 256, 23_200).expect("a ring");
    let total = 20_000u64;
    let done = Arc::new(AtomicBool::new(false));
    let start = Arc::new(Barrier::new(4));
    let readers: Vec<_> = (0..3)
        .map(|i| {
            let (path, done, start) = (path.clone(), done.clone(), start.clone());
            std::thread::spawn(move || {
                let mut r = Reader::open(&path).expect("opened");
                start.wait();
                let (mut got, mut lost, mut last) = (0u64, 0u64, None::<u64>);
                loop {
                    match r.try_next() {
                        Some(x) => {
                            // Whole: every byte is the frame its sequence says
                            assert_eq!(x.frame, frame(x.frame.sequence, x.frame.data.len()));
                            if let Some(l) = last {
                                assert_eq!(x.frame.sequence, l + 1 + x.lost, "in order, gaps counted");
                            }
                            last = Some(x.frame.sequence);
                            got += 1;
                            lost += x.lost;
                            // The third reader is slow
                            if i == 2 {
                                std::thread::sleep(Duration::from_micros(50));
                            }
                        }
                        None if done.load(Ordering::Acquire) => break,
                        None => std::hint::spin_loop(),
                    }
                }
                (got, lost, last)
            })
        })
        .collect();
    start.wait();
    // Only the writes are timed (making each test frame is not)
    let mut writing = Duration::ZERO;
    for n in 0..total {
        let f = frame(n, 385 * 30 * 2);
        let t = Instant::now();
        w.write(&f).expect("written");
        writing += t.elapsed();
    }
    std::thread::sleep(Duration::from_millis(100));
    done.store(true, Ordering::Release);
    for (i, h) in readers.into_iter().enumerate() {
        let (got, lost, last) = h.join().expect("reader");
        println!("reader {i}: {got} frames, {lost} lost");
        assert_eq!(last, Some(total - 1), "reader {i} reached the end");
        assert_eq!(got + lost, total, "reader {i}: every frame read or counted lost");
    }
    println!(
        "shm: {total} frames of 23 100 B written in {writing:?}: {:.2} µs a frame, {:.1} GB/s",
        writing.as_secs_f64() * 1e6 / total as f64,
        total as f64 * 23_100.0 / writing.as_secs_f64() / 1e9
    );
}
