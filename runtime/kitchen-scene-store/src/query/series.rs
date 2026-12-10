//! A series entity: its dense source, its time, its pyramid. Envelopes come from the pyramid
//! where it is built, else straight from the samples when the window is small enough to read
//! now (never blank), else from what is built while the builder fills the rest (marked
//! incomplete: the view asks again on progress).

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use kitchen_scene::{EntityEntry, Resolution, SceneQuery};
use kitchen_time::{AlignedIndex, Alignment, TimeIndex, TimeQuery, TimeRange};

use super::Store;
use super::answer::{Answer, Envelope, Samples};
use crate::error::{StoreError, StoreResult};
use crate::lod::envelope::fold::{Columns, EMPTY, finish, fold_row};
use crate::lod::pyramid::{Pyramid, PyramidBuilder};
use crate::source::DenseSource;
use crate::source::raw::RawSignal;

/// Values (channels × samples) a window may hold to be folded straight from the samples while
/// its pyramid pages are not built.
pub const DIRECT_VALUES: usize = 1 << 24;

pub(super) struct Series {
    source: Arc<dyn DenseSource>,
    index: AlignedIndex,
    pyramid: Arc<Pyramid>,
    builder: PyramidBuilder,
    cancel: Arc<AtomicBool>,
}

impl Series {
    /// Its shape and the reference time it covers.
    pub(super) fn shape(&self) -> (crate::source::DenseShape, Option<TimeRange>) {
        (self.source.shape().clone(), self.index.span())
    }
}

impl Series {
    pub(super) fn open(store: &Store, entity: &EntityEntry, given: Option<Arc<dyn DenseSource>>) -> StoreResult<Self> {
        let path = store.path_of(&entity.storage.path);
        // An app's own source gets its pyramid in memory: a file beside the storage path may
        // have been built from other data
        let (source, file): (Arc<dyn DenseSource>, bool) = match given {
            Some(s) => (s, false),
            None => (open_source(&path, &entity.storage.format.0, entity.storage.array.as_deref())?, true),
        };
        let shape = source.shape().clone();
        let index = match entity.aligned_index() {
            Some(i) => i,
            None => AlignedIndex::new(
                TimeIndex::rate(shape.rate, 0.0, shape.samples as usize)
                    .ok_or_else(|| StoreError::InvalidConfig(format!("{}: rate {}", entity.path, shape.rate)))?,
                entity.alignment.unwrap_or_else(Alignment::identity),
            ),
        };
        if index.index.len() as u64 != shape.samples {
            return Err(StoreError::InvalidConfig(format!(
                "{}: the scene says {} samples, the data has {}",
                entity.path,
                index.index.len(),
                shape.samples
            )));
        }
        let id = entity.path.as_str().trim_start_matches('/').to_string();
        let (pyramid, _) = Pyramid::open_or_create(source.as_ref(), file.then_some((path.as_path(), id.as_str())))?;
        Ok(Self {
            source,
            index,
            pyramid: Arc::new(pyramid),
            builder: PyramidBuilder::default(),
            cancel: store.cancel.clone(),
        })
    }

    pub(super) fn answer(&self, q: &SceneQuery) -> StoreResult<Answer> {
        let shape = self.source.shape();
        let channels: Vec<usize> =
            if q.channels.is_empty() { (0..shape.channels).collect() } else { q.channels.clone() };
        let samples = match q.time {
            TimeQuery::All => 0..shape.samples,
            TimeQuery::Range { range } => to_u64(self.index.range(range)),
            TimeQuery::LatestAt { t } => match self.index.index_at(t) {
                Some(i) => i as u64..i as u64 + 1,
                None => return Ok(Answer::Nothing),
            },
        };
        if samples.is_empty() || channels.is_empty() {
            return Ok(Answer::Nothing);
        }
        let time = self.time_of(&samples);
        match q.resolution {
            Resolution::Columns { columns } if (columns as u64) < samples.end - samples.start => {
                self.envelope(channels, samples, time, columns as usize)
            }
            _ => {
                let mut values = vec![0.0f32; channels.len() * (samples.end - samples.start) as usize];
                self.source.read(&channels, samples.clone(), &mut values)?;
                Ok(Answer::Samples(Samples { channels, samples, time, values }))
            }
        }
    }

    fn envelope(
        &self,
        channels: Vec<usize>,
        samples: Range<u64>,
        time: TimeRange,
        width: usize,
    ) -> StoreResult<Answer> {
        let mut values = vec![[0.0f32; 2]; channels.len() * width];
        let (start, end) = (samples.start, samples.end);
        let built = self.pyramid.covers(start, end);
        // `false`: columns finer than the pyramid's base, read from the samples
        let levelled = self.pyramid.envelope(&channels, start, end, width, &mut values)?;
        let done = |values, complete| {
            Answer::Envelope(Envelope {
                channels: channels.clone(),
                columns: width,
                samples: samples.clone(),
                time,
                values,
                complete,
            })
        };
        if built && levelled {
            return Ok(done(values, true));
        }
        if !built {
            self.builder.run(self.source.clone(), self.pyramid.clone(), start, self.cancel.clone(), Arc::new(|_| {}));
        }
        if !levelled || channels.len() * (end - start) as usize <= DIRECT_VALUES {
            // Folded straight from the samples: exact, and never blank
            let n = (end - start) as usize;
            let mut block = vec![0.0f32; channels.len() * n];
            self.source.read(&channels, samples.clone(), &mut block)?;
            values.fill(EMPTY);
            let columns = Columns::Even { start, len: end - start, width };
            for (row, acc) in block.chunks_exact(n).zip(values.chunks_exact_mut(width)) {
                fold_row(row, start, columns, acc);
            }
            finish(&mut values);
            return Ok(done(values, true));
        }
        // What is built so far (NaN elsewhere); the builder fills the rest, nearest here first
        Ok(done(values, false))
    }

    fn time_of(&self, samples: &Range<u64>) -> TimeRange {
        let t = |i: u64| self.index.time_of(i as usize).unwrap_or(0.0);
        TimeRange::new(t(samples.start), t(samples.end.saturating_sub(1)))
    }
}

/// A dense source of the standard's fast paths.
pub fn open_source(path: &std::path::Path, format: &str, array: Option<&str>) -> StoreResult<Arc<dyn DenseSource>> {
    match format {
        "raw" => Ok(Arc::new(RawSignal::open(path)?)),
        #[cfg(not(target_family = "wasm"))]
        "zarr" | "nwb-zarr" => Ok(Arc::new(crate::source::zarr::ZarrSignal::open(path, array)?)),
        other => {
            let _ = array;
            Err(StoreError::UnsupportedFormat(format!(
                "{other} signals: open it with the app's reader and give the store the source"
            )))
        }
    }
}

fn to_u64(r: Range<usize>) -> Range<u64> {
    r.start as u64..r.end as u64
}
