//! A 2D Zarr v3 array of samples: the standard's other fast path for dense signals, read by
//! chunk (after dsp-kitchen's `zarr_traces`, 2026-12-07).
//!
//! The array is `[channels, samples]`, or `[samples, channels]` when its first dimension is named
//! `samples`, `time` or `frames`. The rate is the array's (or the root group's)
//! `sample_rate_hz` / `sampling_frequency` attribute; `gain`, `offset` and `unit` attributes scale
//! the values (a legacy `gain_uv` means µV).

use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use serde_json::Value;
use zarrs::array::Array;
use zarrs::group::Group;
use zarrs::storage::ReadableStorageTraits;

use super::raw::Dtype;
use super::{DenseShape, DenseSource, MemoryOrder, check_read};
use crate::error::{StoreError, StoreResult};

type Store = Arc<dyn ReadableStorageTraits + Send + Sync>;

fn err(what: &str, e: impl std::fmt::Display) -> StoreError {
    StoreError::Io(format!("zarr {what}: {e}"))
}

/// A 2D Zarr array of samples.
pub struct ZarrSignal {
    shape: DenseShape,
    array: Array<dyn ReadableStorageTraits + Send + Sync>,
    order: MemoryOrder,
    dtype: Dtype,
    gain: f32,
    offset: f32,
}

impl ZarrSignal {
    /// The array `array` (`/traces` when `None`) of the Zarr folder `dir`.
    pub fn open(dir: &Path, array: Option<&str>) -> StoreResult<Self> {
        let store: Store = Arc::new(zarrs::filesystem::FilesystemStore::new(dir).map_err(|e| err("open store", e))?);
        Self::from_store(store, array.unwrap_or("/traces"))
    }

    /// The array at `path` of `store` (a folder, memory, a page's files).
    pub fn from_store(store: Store, path: &str) -> StoreResult<Self> {
        let array = Array::open(store.clone(), path).map_err(|e| err(&format!("open {path}"), e))?;
        let key = format!("{}/zarr.json", path.trim_matches('/'));
        let meta: Value = zarrs::storage::StoreKey::new(key.trim_start_matches('/'))
            .ok()
            .and_then(|k| store.get(&k).ok().flatten())
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .unwrap_or(Value::Null);
        let name = meta["data_type"].as_str().unwrap_or("float32");
        let dtype =
            Dtype::parse(name).ok_or_else(|| StoreError::UnsupportedFormat(format!("zarr data type {name}")))?;
        if dtype == Dtype::I24 {
            return Err(StoreError::UnsupportedFormat("24-bit samples in a Zarr array".into()));
        }
        let first = meta["dimension_names"][0].as_str().unwrap_or("channels");
        let order = if matches!(first, "samples" | "time" | "frames") {
            MemoryOrder::TimeMajor
        } else {
            MemoryOrder::ChannelMajor
        };
        let dims = array.shape();
        if dims.len() != 2 {
            return Err(StoreError::UnsupportedFormat(format!("expected a 2D array of samples, got {}D", dims.len())));
        }
        let (channels, samples) = match order {
            MemoryOrder::ChannelMajor => (dims[0] as usize, dims[1]),
            MemoryOrder::TimeMajor => (dims[1] as usize, dims[0]),
        };
        let attrs = array.attributes().clone();
        let root = Group::open(store, "/").ok().map(|g| g.attributes().clone()).unwrap_or_default();
        let get = |k: &str| attrs.get(k).or_else(|| root.get(k)).and_then(Value::as_f64);
        let rate = get("sample_rate_hz")
            .or_else(|| get("sampling_frequency"))
            .filter(|r| r.is_finite() && *r > 0.0)
            .ok_or_else(|| StoreError::InvalidConfig(format!("{path} has no sample_rate_hz attribute")))?;
        let unit = attrs.get("unit").and_then(Value::as_str).map(String::from);
        let (gain, offset, unit) = match (get("gain"), get("gain_uv")) {
            (Some(g), _) => (g, get("offset").unwrap_or(0.0), unit),
            (None, Some(g)) => (g, get("offset_uv").unwrap_or(0.0), Some("µV".into())),
            (None, None) => (1.0, 0.0, unit),
        };
        let shape = DenseShape { channels, samples, rate, dtype: dtype.name().into(), unit };
        Ok(Self { shape, array, order, dtype, gain: gain as f32, offset: offset as f32 })
    }

    /// Values of channels `ch` × `samples` in the array's order, scaled.
    fn retrieve(&self, ch: Range<u64>, samples: Range<u64>) -> StoreResult<Vec<f32>> {
        let subset = match self.order {
            MemoryOrder::ChannelMajor => [ch, samples],
            MemoryOrder::TimeMajor => [samples, ch],
        };
        let read = |e: zarrs::array::ArrayError| err("read", e);
        macro_rules! get {
            ($t:ty) => {
                self.array
                    .retrieve_array_subset::<Vec<$t>>(&subset)
                    .map_err(read)?
                    .into_iter()
                    .map(|v| v as f32)
                    .collect()
            };
        }
        let mut values: Vec<f32> = match self.dtype {
            Dtype::F32 => self.array.retrieve_array_subset::<Vec<f32>>(&subset).map_err(read)?,
            Dtype::I8 => get!(i8),
            Dtype::U8 => get!(u8),
            Dtype::I16 => get!(i16),
            Dtype::U16 => get!(u16),
            Dtype::I32 => get!(i32),
            Dtype::F64 => get!(f64),
            Dtype::F16 => self
                .array
                .retrieve_array_subset::<Vec<half::f16>>(&subset)
                .map_err(read)?
                .into_iter()
                .map(f32::from)
                .collect(),
            Dtype::I24 => unreachable!("refused at open"),
        };
        if (self.gain, self.offset) != (1.0, 0.0) {
            values.iter_mut().for_each(|v| *v = *v * self.gain + self.offset);
        }
        Ok(values)
    }
}

impl DenseSource for ZarrSignal {
    fn shape(&self) -> &DenseShape {
        &self.shape
    }

    fn read(&self, channels: &[usize], samples: Range<u64>, out: &mut [f32]) -> StoreResult<()> {
        let n = check_read(&self.shape, channels, &samples, out.len())?;
        if n == 0 || channels.is_empty() {
            return Ok(());
        }
        // One read of the channels' span, then the rows picked out of it
        let lo = *channels.iter().min().expect("not empty") as u64;
        let hi = *channels.iter().max().expect("not empty") as u64 + 1;
        let block = self.retrieve(lo..hi, samples)?;
        let width = (hi - lo) as usize;
        for (row, &c) in out.chunks_exact_mut(n).zip(channels) {
            let k = c - lo as usize;
            match self.order {
                MemoryOrder::ChannelMajor => row.copy_from_slice(&block[k * n..(k + 1) * n]),
                MemoryOrder::TimeMajor => row.iter_mut().enumerate().for_each(|(s, v)| *v = block[s * width + k]),
            }
        }
        Ok(())
    }

    fn read_native(&self, samples: Range<u64>, out: &mut [f32]) -> StoreResult<MemoryOrder> {
        let all: Vec<usize> = (0..self.shape.channels).collect();
        check_read(&self.shape, &all, &samples, out.len())?;
        if !out.is_empty() {
            out.copy_from_slice(&self.retrieve(0..self.shape.channels as u64, samples)?);
        }
        Ok(self.order)
    }
}
