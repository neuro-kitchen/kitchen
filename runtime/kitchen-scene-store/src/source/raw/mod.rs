//! A raw binary recording with a JSON sidecar: the standard's fast path for dense signals (with
//! Zarr). The file is memory-mapped and decoded on read; it is never written.
//!
//! The sidecar (`<stem>.meta`, or `<file>.json`), as dsp-kitchen writes it:
//!
//! ```json
//! { "channels": 385, "sample_rate_hz": 30000.0, "format": "int16", "order": "time_major",
//!   "gain_uv": 2.34375, "offset_uv": 0.0, "header_bytes": 0, "samples": 1350000 }
//! ```
//!
//! `gain` / `offset` with a `unit` may stand for `gain_uv` / `offset_uv`; `samples` may be left
//! out (then the file's size says). A SpikeGLX `.meta` (key=value text) is not this sidecar: an
//! app opens those with its own reader and hands the store a [`DenseSource`].

pub mod codec;
pub mod dtype;

use std::ops::Range;
use std::path::{Path, PathBuf};

use serde_json::Value;

use super::{DenseShape, DenseSource, MemoryOrder, check_read};
use crate::error::{StoreError, StoreResult};
pub use dtype::Dtype;

/// How a raw file is laid out.
#[derive(Clone, Debug, PartialEq)]
pub struct RawLayout {
    pub channels: usize,
    pub rate: f64,
    pub dtype: Dtype,
    pub order: MemoryOrder,
    /// Each stored value times `gain` plus `offset` is in `unit`.
    pub gain: f32,
    pub offset: f32,
    pub unit: Option<String>,
    pub header_bytes: u64,
    /// Samples per channel (`None`: from the file's size).
    pub samples: Option<u64>,
}

impl RawLayout {
    /// The layout a sidecar states.
    pub fn from_sidecar(text: &str) -> StoreResult<Self> {
        let v: Value = serde_json::from_str(text).map_err(|e| {
            StoreError::UnsupportedFormat(format!("sidecar is not JSON ({e}): open it with the app's reader"))
        })?;
        let need = |k: &str| v.get(k).ok_or_else(|| StoreError::InvalidConfig(format!("sidecar has no {k:?}")));
        let channels = need("channels")?
            .as_u64()
            .filter(|c| *c > 0)
            .ok_or_else(|| StoreError::InvalidConfig("channels".into()))?;
        let rate = need("sample_rate_hz")?.as_f64().filter(|r| r.is_finite() && *r > 0.0);
        let rate = rate.ok_or_else(|| StoreError::InvalidConfig("sample_rate_hz must be positive".into()))?;
        let name = v.get("format").or_else(|| v.get("dtype")).and_then(Value::as_str).unwrap_or("int16");
        let dtype = Dtype::parse(name).ok_or_else(|| StoreError::UnsupportedFormat(format!("sample type {name:?}")))?;
        let order = match v.get("order").and_then(Value::as_str).unwrap_or("time_major") {
            "channel_major" | "channels_first" => MemoryOrder::ChannelMajor,
            _ => MemoryOrder::TimeMajor,
        };
        let f = |k: &str| v.get(k).and_then(Value::as_f64);
        let (gain, offset, unit) = match (f("gain"), f("gain_uv")) {
            (Some(g), _) => (g, f("offset").unwrap_or(0.0), v.get("unit").and_then(Value::as_str).map(String::from)),
            (None, Some(g)) => (g, f("offset_uv").unwrap_or(0.0), Some("µV".to_string())),
            (None, None) => (1.0, 0.0, v.get("unit").and_then(Value::as_str).map(String::from)),
        };
        Ok(Self {
            channels: channels as usize,
            rate,
            dtype,
            order,
            gain: gain as f32,
            offset: offset as f32,
            unit,
            header_bytes: v.get("header_bytes").and_then(Value::as_u64).unwrap_or(0),
            samples: v.get("samples").and_then(Value::as_u64),
        })
    }
}

/// The sidecar of `path`: `<stem>.meta` or `<file>.json`, whichever exists.
pub fn sidecar_of(path: &Path) -> Option<PathBuf> {
    let meta = path.with_extension("meta");
    let json = PathBuf::from(format!("{}.json", path.display()));
    [meta, json].into_iter().find(|p| p.is_file())
}

/// A memory-mapped raw file.
pub struct RawSignal {
    shape: DenseShape,
    layout: RawLayout,
    #[cfg(not(target_family = "wasm"))]
    map: memmap2::Mmap,
    #[cfg(target_family = "wasm")]
    map: Vec<u8>,
}

impl RawSignal {
    /// The file at `path`, laid out as its sidecar says.
    pub fn open(path: &Path) -> StoreResult<Self> {
        let sidecar = sidecar_of(path).ok_or_else(|| {
            StoreError::InvalidConfig(format!("{}: no .meta or .json sidecar beside it", path.display()))
        })?;
        let text =
            std::fs::read_to_string(&sidecar).map_err(|e| StoreError::Io(format!("{}: {e}", sidecar.display())))?;
        Self::with_layout(path, RawLayout::from_sidecar(&text)?)
    }

    /// The file at `path` laid out as `layout`.
    #[cfg(not(target_family = "wasm"))]
    pub fn with_layout(path: &Path, layout: RawLayout) -> StoreResult<Self> {
        let file = std::fs::File::open(path).map_err(|e| StoreError::Io(format!("{}: {e}", path.display())))?;
        // SAFETY: the file is only read; another program truncating it while mapped is the one
        // risk every reader of a mapped file takes (the recording is never written here).
        let map = unsafe { memmap2::Mmap::map(&file) }?;
        Self::from_bytes(map, layout, path)
    }

    /// The file at `path` laid out as `layout` (read whole: a page has no mappings).
    #[cfg(target_family = "wasm")]
    pub fn with_layout(path: &Path, layout: RawLayout) -> StoreResult<Self> {
        let bytes = std::fs::read(path).map_err(|e| StoreError::Io(format!("{}: {e}", path.display())))?;
        Self::from_bytes(bytes, layout, path)
    }

    fn from_bytes(
        #[cfg(not(target_family = "wasm"))] map: memmap2::Mmap,
        #[cfg(target_family = "wasm")] map: Vec<u8>,
        layout: RawLayout,
        path: &Path,
    ) -> StoreResult<Self> {
        let frame = layout.channels as u64 * layout.dtype.bytes() as u64;
        let data = (map.len() as u64).saturating_sub(layout.header_bytes);
        let samples = layout.samples.unwrap_or(data / frame);
        if samples * frame > data {
            return Err(StoreError::InvalidConfig(format!(
                "{}: {samples} samples of {} channels do not fit in {data} bytes",
                path.display(),
                layout.channels
            )));
        }
        let shape = DenseShape {
            channels: layout.channels,
            samples,
            rate: layout.rate,
            dtype: layout.dtype.name().into(),
            unit: layout.unit.clone(),
        };
        Ok(Self { shape, layout, map })
    }

    pub fn layout(&self) -> &RawLayout {
        &self.layout
    }

    fn bytes(&self) -> &[u8] {
        &self.map[self.layout.header_bytes as usize..]
    }
}

impl DenseSource for RawSignal {
    fn shape(&self) -> &DenseShape {
        &self.shape
    }

    fn read(&self, channels: &[usize], samples: Range<u64>, out: &mut [f32]) -> StoreResult<()> {
        let n = check_read(&self.shape, channels, &samples, out.len())?;
        let (b, l) = (self.layout.dtype.bytes(), &self.layout);
        let scale = [(l.gain, l.offset)];
        match l.order {
            MemoryOrder::TimeMajor => {
                let frame = l.channels * b;
                let frames = &self.bytes()[samples.start as usize * frame..samples.end as usize * frame];
                let picked: Vec<(usize, f32, f32)> = channels.iter().map(|&c| (c, l.gain, l.offset)).collect();
                codec::decode_frames(l.dtype, frames, frame, &picked, n, out);
            }
            MemoryOrder::ChannelMajor => {
                let row = self.shape.samples as usize * b;
                for (dst, &c) in out.chunks_exact_mut(n.max(1)).zip(channels) {
                    let at = c * row + samples.start as usize * b;
                    codec::decode_scaled(l.dtype, &self.bytes()[at..at + n * b], &scale, &mut dst[..n]);
                }
            }
        }
        Ok(())
    }

    fn read_native(&self, samples: Range<u64>, out: &mut [f32]) -> StoreResult<MemoryOrder> {
        let all: Vec<usize> = (0..self.shape.channels).collect();
        check_read(&self.shape, &all, &samples, out.len())?;
        let l = &self.layout;
        match l.order {
            MemoryOrder::TimeMajor => {
                let frame = l.channels * l.dtype.bytes();
                let bytes = &self.bytes()[samples.start as usize * frame..samples.end as usize * frame];
                codec::decode_scaled(l.dtype, bytes, &[(l.gain, l.offset)], out);
                Ok(MemoryOrder::TimeMajor)
            }
            MemoryOrder::ChannelMajor => {
                self.read(&all, samples, out)?;
                Ok(MemoryOrder::ChannelMajor)
            }
        }
    }
}
