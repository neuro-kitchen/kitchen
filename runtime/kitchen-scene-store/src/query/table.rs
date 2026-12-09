//! Table entities (events, intervals, points, keypoints): rows read whole on first use (Parquet
//! by column is kitchen-dataframe's), then the rows in the time asked for.

use std::path::Path;

use kitchen_dataframe::Table;
use kitchen_scene::{EntityEntry, SceneQuery, TimeSource};
use kitchen_time::{Alignment, TimeQuery};

use super::answer::{Answer, Rows};
use super::Store;
use crate::error::{StoreError, StoreResult};

/// The table in `path`, stored as `format`.
pub(super) fn read(path: &Path, format: &str) -> StoreResult<Table> {
    match format {
        // The bytes, then the table: the same on every target (the page's files arrive as bytes)
        "parquet" => std::fs::read(path)
            .map_err(|e| StoreError::Io(format!("{}: {e}", path.display())))
            .and_then(|bytes| {
                kitchen_dataframe::parquet::from_parquet(bytes)
                    .map_err(|e| StoreError::Io(format!("{}: {e}", path.display())))
            }),
        other => Err(StoreError::UnsupportedFormat(format!("{other} tables (Parquet is the standard's)"))),
    }
}

pub(super) fn answer(store: &Store, entity: &EntityEntry, q: &SceneQuery) -> StoreResult<Answer> {
    let table = store.table(entity)?;
    let align = entity.alignment.unwrap_or_else(Alignment::identity);
    // Each row's reference time, when the entity is in time
    let times: Vec<f64> = match &entity.time {
        TimeSource::None => Vec::new(),
        TimeSource::Column { column } => table
            .values(column)
            .map_err(|e| StoreError::InvalidConfig(format!("{}: time column {column:?}: {e}", entity.path)))?
            .into_iter()
            .map(|t| t.map_or(f64::NAN, |t| align.to_reference(t)))
            .collect(),
        TimeSource::Index { .. } => {
            let index = entity.aligned_index().expect("an index");
            (0..table.height()).map(|i| index.time_of(i).unwrap_or(f64::NAN)).collect()
        }
        TimeSource::FrameTable { .. } => {
            return Err(StoreError::InvalidConfig(format!("{}: frame tables are for videos", entity.path)));
        }
    };
    let rows: Vec<usize> = if times.is_empty() {
        (0..table.height()).collect()
    } else {
        match q.time {
            TimeQuery::All => (0..table.height()).collect(),
            TimeQuery::Range { range } => (0..times.len()).filter(|&i| range.contains(times[i])).collect(),
            // Every row of the latest time at or before t (all keypoints of that frame)
            TimeQuery::LatestAt { t } => {
                let latest = times.iter().copied().filter(|x| *x <= t).fold(f64::NEG_INFINITY, f64::max);
                (0..times.len()).filter(|&i| times[i] == latest).collect()
            }
        }
    };
    if rows.is_empty() {
        return Ok(Answer::Nothing);
    }
    let picked = if times.is_empty() { Vec::new() } else { rows.iter().map(|&i| times[i]).collect() };
    Ok(Answer::Rows(Rows { table, rows, times: picked }))
}
