//! Dense sources: samples on channels over time, read by range. Every view of a series reads
//! through [`DenseSource`]; an app with its own readers (dsp-kitchen's recordings, neuro-io's)
//! implements it, and the store ships the two fast paths of the standard: [`raw`] (a `.bin`
//! with a JSON sidecar) and [`zarr`] (a 2D Zarr array).
//!
//! Reads give `f32` in the source's unit (each channel's gain and offset applied), which is what a
//! view draws; [`DenseShape::dtype`] says what is stored, so a step that wants the stored values
//! reads them from the format itself.

use std::ops::Range;

use crate::error::{StoreError, StoreResult};

pub mod memory;
pub mod raw;
#[cfg(not(target_family = "wasm"))]
pub mod zarr;

pub use memory::MemorySignal;
pub use raw::RawSignal;

/// How a block of samples is laid out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemoryOrder {
    /// `data[c * samples + t]`.
    ChannelMajor,
    /// `data[t * channels + c]` (how acquisition systems write).
    TimeMajor,
}

/// What a dense source holds.
#[derive(Clone, Debug, PartialEq)]
pub struct DenseShape {
    pub channels: usize,
    /// Samples per channel.
    pub samples: u64,
    /// Samples per second.
    pub rate: f64,
    /// The stored dtype (`int16`, `float32`, …).
    pub dtype: String,
    /// The unit reads are in (`µV`), when the source says.
    pub unit: Option<String>,
}

/// Samples on channels over time, read by range. `Send + Sync`: one source serves every view
/// and the pyramid builder at once.
pub trait DenseSource: Send + Sync {
    fn shape(&self) -> &DenseShape;

    /// Samples `samples` of every channel in `channels` into `out`, channel-major:
    /// `out[i * n..(i + 1) * n]` holds `channels[i]`, `n = samples.end - samples.start`.
    fn read(&self, channels: &[usize], samples: Range<u64>, out: &mut [f32]) -> StoreResult<()>;

    /// Samples `samples` of every channel into `out` in the order the source keeps them (no
    /// transpose); returns that order. The default reads channel-major.
    fn read_native(&self, samples: Range<u64>, out: &mut [f32]) -> StoreResult<MemoryOrder> {
        let all: Vec<usize> = (0..self.shape().channels).collect();
        self.read(&all, samples, out)?;
        Ok(MemoryOrder::ChannelMajor)
    }
}

/// Checks a read of `channels` × `samples` into a buffer of `len` values; returns `n`.
pub fn check_read(shape: &DenseShape, channels: &[usize], samples: &Range<u64>, len: usize) -> StoreResult<usize> {
    if let Some(&channel) = channels.iter().find(|&&c| c >= shape.channels) {
        return Err(StoreError::InvalidChannel { channel, total: shape.channels });
    }
    if samples.start > samples.end || samples.end > shape.samples {
        return Err(StoreError::SampleRange { start: samples.start, end: samples.end, total: shape.samples });
    }
    let n = (samples.end - samples.start) as usize;
    if len != channels.len() * n {
        return Err(StoreError::ShapeMismatch { expected: vec![channels.len(), n], actual: vec![len] });
    }
    Ok(n)
}
