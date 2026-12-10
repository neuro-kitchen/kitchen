//! A 2D Zarr v3 array of samples: the standard's other fast path for dense signals, read by
//! chunk (after dsp-kitchen's `zarr_traces`, 2026-12-07).
//!
//! The array is `[channels, samples]`, or `[samples, channels]` when its first dimension is named
//! `samples`, `time` or `frames`. The rate is the array's (or the root group's)
//! `sample_rate_hz` / `sampling_frequency` attribute; `gain`, `offset` and `unit` attributes scale
//! the values (a legacy `gain_uv` means µV).
//!
//! An NWB series' `data` (hdmf-zarr: `/acquisition/<name>/data`) reads too: its axes are named in
//! `_ARRAY_DIMENSIONS` (`num_times` first), its rate is the sibling `starting_time`'s `rate`, and
//! `conversion` / `offset` scale it to `unit`; volts are shown in µV.
//!
//! Decoded chunks are kept ([`CHUNK_CACHE_BYTES`], least recently used out first): a view zoomed
//! in past the pyramid reads the same chunk on every redraw (each clock tick while playing), and
//! a compressed chunk (NWB's gzip, a second of 385 channels: 23 MB) is decoded once, not each time.

use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use serde_json::Value;
use zarrs::array::chunk_cache::{ChunkCache as _, ChunkCacheDecodedLruSizeLimit};
use zarrs::array::{Array, CodecOptions};
use zarrs::group::Group;
use zarrs::storage::ReadableStorageTraits;

use super::raw::Dtype;
use super::{DenseShape, DenseSource, MemoryOrder, check_read};
use crate::error::{StoreError, StoreResult};

type Store = Arc<dyn ReadableStorageTraits>;

/// Decoded chunks kept per array (bytes).
pub const CHUNK_CACHE_BYTES: u64 = 384 << 20;

/// The rate of the NWB series whose `data` is at `path`: its sibling `starting_time`'s `rate`.
fn nwb_series(store: &Store, path: &str) -> Option<f64> {
    let series =
        path.trim_matches('/').strip_suffix("/data").or_else(|| (path.trim_matches('/') == "data").then_some(""))?;
    let key = if series.is_empty() {
        "starting_time/zarr.json".to_string()
    } else {
        format!("{series}/starting_time/zarr.json")
    };
    let bytes = store.get(&zarrs::storage::StoreKey::new(&key).ok()?).ok().flatten()?;
    let meta: Value = serde_json::from_slice(&bytes).ok()?;
    meta["attributes"]["rate"].as_f64()
}

fn err(what: &str, e: impl std::fmt::Display) -> StoreError {
    StoreError::Io(format!("zarr {what}: {e}"))
}

/// A 2D Zarr array of samples.
pub struct ZarrSignal {
    shape: DenseShape,
    /// The array, read through its decoded chunks' cache.
    chunks: ChunkCacheDecodedLruSizeLimit,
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
        let attrs = array.attributes().clone();
        let first = meta["dimension_names"][0]
            .as_str()
            .or_else(|| attrs.get("_ARRAY_DIMENSIONS").and_then(|d| d[0].as_str()))
            .unwrap_or("channels");
        let order = if matches!(first, "samples" | "time" | "frames" | "num_times") {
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
        let root = Group::open(store.clone(), "/").ok().map(|g| g.attributes().clone()).unwrap_or_default();
        let get = |k: &str| attrs.get(k).or_else(|| root.get(k)).and_then(Value::as_f64);
        let nwb = nwb_series(&store, path);
        let rate = get("sample_rate_hz")
            .or_else(|| get("sampling_frequency"))
            .or(nwb)
            .filter(|r| r.is_finite() && *r > 0.0)
            .ok_or_else(|| {
                StoreError::InvalidConfig(format!(
                    "{path} has no sample_rate_hz attribute (nor an NWB starting_time rate)"
                ))
            })?;
        let unit = attrs.get("unit").and_then(Value::as_str).map(String::from);
        let (gain, offset, unit) = match (get("gain"), get("gain_uv"), nwb.and(get("conversion"))) {
            (Some(g), _, _) => (g, get("offset").unwrap_or(0.0), unit),
            (None, Some(g), _) => (g, get("offset_uv").unwrap_or(0.0), Some("µV".into())),
            // NWB: volts shown in µV
            (None, None, Some(c)) if matches!(unit.as_deref(), Some("volts" | "V")) => {
                (c * 1e6, get("offset").unwrap_or(0.0) * 1e6, Some("µV".into()))
            }
            (None, None, Some(c)) => (c, get("offset").unwrap_or(0.0), unit),
            (None, None, None) => (1.0, 0.0, unit),
        };
        let shape = DenseShape { channels, samples, rate, dtype: dtype.name().into(), unit };
        let chunks = ChunkCacheDecodedLruSizeLimit::new(Arc::new(array), CHUNK_CACHE_BYTES);
        Ok(Self { shape, chunks, order, dtype, gain: gain as f32, offset: offset as f32 })
    }

    /// Values of channels `ch` × `samples` in the array's order, scaled.
    fn retrieve(&self, ch: Range<u64>, samples: Range<u64>) -> StoreResult<Vec<f32>> {
        let subset = match self.order {
            MemoryOrder::ChannelMajor => [ch, samples],
            MemoryOrder::TimeMajor => [samples, ch],
        };
        let read = |e: zarrs::array::ArrayError| err("read", e);
        let options = CodecOptions::default();
        macro_rules! get {
            ($t:ty) => {
                self.chunks
                    .retrieve_array_subset::<Vec<$t>>(&subset, &options)
                    .map_err(read)?
                    .into_iter()
                    .map(|v| v as f32)
                    .collect()
            };
        }
        let mut values: Vec<f32> = match self.dtype {
            Dtype::F32 => self.chunks.retrieve_array_subset::<Vec<f32>>(&subset, &options).map_err(read)?,
            Dtype::I8 => get!(i8),
            Dtype::U8 => get!(u8),
            Dtype::I16 => get!(i16),
            Dtype::U16 => get!(u16),
            Dtype::I32 => get!(i32),
            Dtype::F64 => get!(f64),
            Dtype::F16 => self
                .chunks
                .retrieve_array_subset::<Vec<half::f16>>(&subset, &options)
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
