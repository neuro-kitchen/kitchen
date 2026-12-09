//! A source's index read in reference time: its [`TimeIndex`] on its own clock, and the
//! [`Alignment`] from that clock to the reference.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::ops::Range;

use crate::alignment::Alignment;
use crate::index::TimeIndex;
use crate::timeline::TimeRange;

/// A source's items on the reference timeline.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct AlignedIndex {
    pub index: TimeIndex,
    pub alignment: Alignment,
}

impl AlignedIndex {
    /// A source on the reference clock already.
    pub fn on_reference(index: TimeIndex) -> Self {
        Self { index, alignment: Alignment::identity() }
    }

    pub fn new(index: TimeIndex, alignment: Alignment) -> Self {
        Self { index, alignment }
    }

    /// Item `i`'s reference time.
    pub fn time_of(&self, i: usize) -> Option<f64> {
        self.index.time_of(i).map(|t| self.alignment.to_reference(t))
    }

    /// The item shown at reference time `t`.
    pub fn index_at(&self, t: f64) -> Option<usize> {
        self.index.index_at(self.alignment.to_source(t))
    }

    /// The items within a reference range.
    pub fn range(&self, range: TimeRange) -> Range<usize> {
        self.index.range(self.to_source(range))
    }

    /// The source's span in reference time.
    pub fn span(&self) -> Option<TimeRange> {
        self.index
            .span()
            .map(|r| TimeRange::new(self.alignment.to_reference(r.start), self.alignment.to_reference(r.end)))
    }

    /// A reference range on the source's clock (infinite ends stay infinite).
    pub fn to_source(&self, range: TimeRange) -> TimeRange {
        let map = |t: f64| if t.is_infinite() { t } else { self.alignment.to_source(t) };
        TimeRange::new(map(range.start), map(range.end))
    }
}
