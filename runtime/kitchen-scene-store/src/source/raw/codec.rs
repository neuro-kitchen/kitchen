//! Decoding little-endian samples to f32 in the source's unit. Moved from dsp-kitchen's
//! `io::container::binary::codec` (2026-12-07), measured there: grouped time-major decoding of
//! 385 int16 channels × 30 000 frames in 25 ms against 78 ms frame by frame.

use super::dtype::{Dtype, f16_to_f32};

/// Calls `$f::<B>(…, value)` for the stored type of `$dtype` (`B` bytes, little-endian).
macro_rules! with_dtype {
    ($dtype:expr, $f:ident($($arg:expr),*)) => {
        match $dtype {
            Dtype::I8 => $f::<1>($($arg,)* |b| i8::from_le_bytes(b) as f32),
            Dtype::U8 => $f::<1>($($arg,)* |b: [u8; 1]| b[0] as f32),
            Dtype::I16 => $f::<2>($($arg,)* |b| i16::from_le_bytes(b) as f32),
            Dtype::U16 => $f::<2>($($arg,)* |b| u16::from_le_bytes(b) as f32),
            Dtype::I24 => $f::<3>($($arg,)* |b: [u8; 3]| (i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8) as f32),
            Dtype::I32 => $f::<4>($($arg,)* |b| i32::from_le_bytes(b) as f32),
            Dtype::F16 => $f::<2>($($arg,)* |b| f16_to_f32(u16::from_le_bytes(b))),
            Dtype::F32 => $f::<4>($($arg,)* f32::from_le_bytes),
            Dtype::F64 => $f::<8>($($arg,)* |b| f64::from_le_bytes(b) as f32),
        }
    };
}

/// Channels a time-major decoder writes together: each frame gives one short read for the
/// group, written to `GROUP` sequential row streams (measured fastest of 8, 16, 32 and of
/// square tiles).
const GROUP: usize = 16;

/// Below this many values a split across threads costs more than it saves.
const SPLIT_VALUES: usize = 1 << 20;

/// Frames per block of the time-major decoders: about 256 KiB, so a block stays in L2 while each
/// channel group reads it (at least 16 frames).
fn block_frames(frame_bytes: usize) -> usize {
    ((256 << 10) / frame_bytes.max(1)).max(16)
}

/// Decodes `channels` (`(stored channel, gain, offset)`) of `n` interleaved frames of
/// `frame_bytes` each into channel-major rows of `out` (`out[i · n + s]`).
pub fn decode_frames(
    dtype: Dtype,
    frames: &[u8],
    frame_bytes: usize,
    channels: &[(usize, f32, f32)],
    n: usize,
    out: &mut [f32],
) {
    fn run<const B: usize>(
        frames: &[u8],
        frame_bytes: usize,
        channels: &[(usize, f32, f32)],
        n: usize,
        out: &mut [f32],
        value: impl Fn([u8; B]) -> f32 + Sync,
    ) {
        transpose(frames, frame_bytes, channels, n, out, |d, frame, (ch, gain, offset)| {
            let b: [u8; B] = frame[ch * B..ch * B + B].try_into().expect("sample inside frame");
            *d = value(b) * gain + offset;
        });
    }
    with_dtype!(dtype, run(frames, frame_bytes, channels, n, out))
}

/// Decodes consecutive values as they are stored into `out`, the value at `i` scaled by
/// `scale[i % scale.len()]` (`(gain, offset)`: one per channel for time-major frames, one for a
/// channel's row). Split across threads for large reads.
pub fn decode_scaled(dtype: Dtype, bytes: &[u8], scale: &[(f32, f32)], out: &mut [f32]) {
    fn run<const B: usize>(bytes: &[u8], scale: &[(f32, f32)], out: &mut [f32], value: impl Fn([u8; B]) -> f32 + Sync) {
        let width = scale.len().max(1);
        let part = |bytes: &[u8], out: &mut [f32]| {
            if let [(g, o)] = scale {
                // One gain for every value: a plain loop the compiler vectorizes
                for (d, b) in out.iter_mut().zip(bytes.chunks_exact(B)) {
                    *d = value(b.try_into().expect("B bytes")) * g + o;
                }
                return;
            }
            for (i, (d, b)) in out.iter_mut().zip(bytes.chunks_exact(B)).enumerate() {
                let (g, o) = scale[i % width];
                *d = value(b.try_into().expect("B bytes")) * g + o;
            }
        };
        let threads = kitchen_threads::threads();
        if out.len() < SPLIT_VALUES || threads < 2 {
            return part(bytes, out);
        }
        // Pieces of whole frames, so each piece starts at channel 0
        let step = (out.len().div_ceil(threads)).div_ceil(width) * width;
        kitchen_threads::run_on(
            out,
            |out| {
                use rayon::prelude::*;
                out.par_chunks_mut(step).zip(bytes.par_chunks(step * B)).for_each(|(o, b)| part(b, o));
            },
            |out| part(bytes, out),
        );
    }
    with_dtype!(dtype, run(bytes, scale, out))
}

/// Transposes `n` interleaved frames of `frame_bytes` into channel-major rows of `out`
/// (`out[i · n + s]`, `cols.len()` rows): `put(dst, frame, c)` writes column `c` of `frame` to
/// `dst`. Large reads are split by time across threads (each reads its own frames and writes its
/// own piece of every row).
#[inline(always)]
fn transpose<T: Send, C: Copy + Sync>(
    frames: &[u8],
    frame_bytes: usize,
    cols: &[C],
    n: usize,
    out: &mut [T],
    put: impl Fn(&mut T, &[u8], C) + Sync,
) {
    if n == 0 || cols.is_empty() {
        return;
    }
    let mut rows: Vec<&mut [T]> = out.chunks_mut(n).take(cols.len()).collect();
    let threads = kitchen_threads::threads();
    let parts = if n * cols.len() < SPLIT_VALUES { 1 } else { threads.min(n / 1024).max(1) };
    if parts > 1 {
        let step = n.div_ceil(parts);
        let mut pieces: Vec<Vec<&mut [T]>> = (0..n.div_ceil(step)).map(|_| Vec::with_capacity(cols.len())).collect();
        for row in rows {
            for (k, piece) in row.chunks_mut(step).enumerate() {
                pieces[k].push(piece);
            }
        }
        let work = |(k, mut rows): (usize, Vec<&mut [T]>)| {
            let t0 = k * step;
            let t1 = (t0 + step).min(n);
            transpose_rows(&frames[t0 * frame_bytes..t1 * frame_bytes], frame_bytes, cols, &mut rows, &put);
        };
        kitchen_threads::run_on(
            pieces,
            |pieces| {
                use rayon::prelude::*;
                pieces.into_par_iter().enumerate().for_each(&work);
            },
            |pieces| pieces.into_iter().enumerate().for_each(&work),
        );
        return;
    }
    transpose_rows(&frames[..n * frame_bytes], frame_bytes, cols, &mut rows, &put);
}

/// [`transpose`] on one thread: block by block (L2), [`GROUP`] channels at a time.
#[inline(always)]
fn transpose_rows<T, C: Copy>(
    frames: &[u8],
    frame_bytes: usize,
    cols: &[C],
    rows: &mut [&mut [T]],
    put: &impl Fn(&mut T, &[u8], C),
) {
    let mut t0 = 0;
    for block in frames.chunks(block_frames(frame_bytes) * frame_bytes) {
        let m = block.len() / frame_bytes;
        for (group, rows) in cols.chunks(GROUP).zip(rows.chunks_mut(GROUP)) {
            if let Ok(group) = <&[C; GROUP]>::try_from(group) {
                let mut each = rows.iter_mut();
                let dst: [&mut [T]; GROUP] = std::array::from_fn(|_| {
                    let row = each.next().expect("a row per column");
                    &mut row[t0..t0 + m]
                });
                for (s, frame) in block.chunks_exact(frame_bytes).enumerate() {
                    for j in 0..GROUP {
                        put(&mut dst[j][s], frame, group[j]);
                    }
                }
            } else {
                for (&c, row) in group.iter().zip(rows.iter_mut()) {
                    for (d, frame) in row[t0..t0 + m].iter_mut().zip(block.chunks_exact(frame_bytes)) {
                        put(d, frame, c);
                    }
                }
            }
        }
        t0 += m;
    }
}
