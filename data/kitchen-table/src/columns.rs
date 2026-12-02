//! A table's columns: there already, or read from a source when first used.

use std::fmt::Debug;
use std::sync::{Arc, OnceLock};

use arrow::array::{Array as _, ArrayRef};

use crate::TableResult;

/// Where columns that are not read yet come from (a large Parquet file).
pub trait ColumnSource: Debug + Send + Sync {
    /// Column `index`, whole.
    fn column(&self, index: usize) -> TableResult<ArrayRef>;

    /// Only rows `offset..offset + len` of it (a preview).
    fn rows(&self, index: usize, offset: usize, len: usize) -> TableResult<ArrayRef>;
}

/// One column. Clones share what was read.
#[derive(Debug, Clone)]
pub(crate) struct Column {
    array: Arc<OnceLock<ArrayRef>>,
    later: Option<Later>,
}

#[derive(Debug, Clone)]
struct Later {
    source: Arc<dyn ColumnSource>,
    index: usize,
    /// The rows of it, when not all (offset, length).
    part: Option<(usize, usize)>,
    len: usize,
}

impl Column {
    pub(crate) fn of(array: ArrayRef) -> Self {
        Self { array: Arc::new(OnceLock::from(array)), later: None }
    }

    pub(crate) fn later(source: Arc<dyn ColumnSource>, index: usize, len: usize) -> Self {
        Self { array: Default::default(), later: Some(Later { source, index, part: None, len }) }
    }

    pub(crate) fn loaded(&self) -> bool {
        self.array.get().is_some()
    }

    /// Its array. One that could not be read is tried again when next used.
    pub(crate) fn get(&self) -> TableResult<&ArrayRef> {
        if let Some(a) = self.array.get() {
            return Ok(a);
        }
        let made = match &self.later {
            Some(Later { source, index, part: Some((offset, len)), .. }) => source.rows(*index, *offset, *len)?,
            Some(Later { source, index, .. }) => source.column(*index)?,
            None => unreachable!("a column is there or has a source"),
        };
        Ok(self.array.get_or_init(|| made))
    }

    pub(crate) fn slice(&self, offset: usize, len: usize) -> Self {
        match (&self.later, self.array.get()) {
            (_, Some(a)) if offset == 0 && len == a.len() => self.clone(),
            (_, Some(a)) => Self::of(a.slice(offset, len)),
            (Some(l), None) if offset == 0 && len == l.len => self.clone(),
            (Some(l), None) => {
                let from = l.part.map_or(0, |p| p.0);
                Self {
                    array: Default::default(),
                    later: Some(Later { part: Some((from + offset, len)), len, ..l.clone() }),
                }
            }
            (None, None) => unreachable!("a column is there or has a source"),
        }
    }
}
