//! Video and image-stack entities: which frames the time asked for holds. Decoding stays with
//! the views (kitchen-views' video readers), which draw the frame numbers answered here.

use kitchen_scene::{EntityEntry, SceneQuery, TimeSource};
use kitchen_time::{AlignedIndex, Alignment, FrameTimes, TimeIndex, TimeQuery};

use super::answer::{Answer, Frames};
use super::Store;
use crate::error::{StoreError, StoreResult};

pub(super) fn answer(store: &Store, entity: &EntityEntry, q: &SceneQuery) -> StoreResult<Answer> {
    let index = frame_index(store, entity)?;
    let n = index.index.len();
    let frames = match q.time {
        TimeQuery::All => 0..n,
        TimeQuery::Range { range } => index.range(range),
        TimeQuery::LatestAt { t } => match index.index_at(t) {
            Some(i) => i..i + 1,
            None => return Ok(Answer::Nothing),
        },
    };
    if frames.is_empty() {
        return Ok(Answer::Nothing);
    }
    let times = frames.clone().map(|i| index.time_of(i).unwrap_or(f64::NAN)).collect();
    Ok(Answer::Frames(Frames { frames, times }))
}

/// The frames' times in reference time: stated in the scene, or a frame-time table (Parquet, a
/// `time` column) beside the video.
fn frame_index(store: &Store, entity: &EntityEntry) -> StoreResult<AlignedIndex> {
    let align = entity.alignment.unwrap_or_else(Alignment::identity);
    match &entity.time {
        TimeSource::Index { index } => Ok(AlignedIndex::new(index.clone(), align)),
        TimeSource::FrameTable { path } => {
            let table = super::table::read(&store.path_of(path), "parquet")?;
            let times = table
                .values("time")
                .map_err(|e| StoreError::InvalidConfig(format!("{}: frame table: {e}", entity.path)))?;
            let frames = FrameTimes::from_times(times.into_iter().flatten().collect());
            Ok(AlignedIndex::new(TimeIndex::from(frames), align))
        }
        TimeSource::None | TimeSource::Column { .. } => Err(StoreError::InvalidConfig(format!(
            "{}: a video needs its frame times (an index or a frame table)",
            entity.path
        ))),
    }
}
