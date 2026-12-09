//! A signal held in memory, channel-major: tests, a page's decoded blocks, a computed result.

use std::ops::Range;

use super::{DenseShape, DenseSource, check_read};
use crate::error::{StoreError, StoreResult};

/// Samples in memory, `data[c * samples + t]`.
pub struct MemorySignal {
    shape: DenseShape,
    data: Vec<f32>,
}

impl MemorySignal {
    /// `channels` channels of `data.len() / channels` samples at `rate`.
    pub fn new(data: Vec<f32>, channels: usize, rate: f64) -> StoreResult<Self> {
        if channels == 0 || data.len() % channels != 0 || !(rate.is_finite() && rate > 0.0) {
            return Err(StoreError::InvalidConfig(format!(
                "{} values do not make {channels} channels at {rate} Hz",
                data.len()
            )));
        }
        let samples = (data.len() / channels) as u64;
        Ok(Self { shape: DenseShape { channels, samples, rate, dtype: "float32".into(), unit: None }, data })
    }
}

impl DenseSource for MemorySignal {
    fn shape(&self) -> &DenseShape {
        &self.shape
    }

    fn read(&self, channels: &[usize], samples: Range<u64>, out: &mut [f32]) -> StoreResult<()> {
        let n = check_read(&self.shape, channels, &samples, out.len())?;
        let total = self.shape.samples as usize;
        for (row, &c) in out.chunks_exact_mut(n.max(1)).zip(channels) {
            let from = c * total + samples.start as usize;
            row[..n].copy_from_slice(&self.data[from..from + n]);
        }
        Ok(())
    }
}
