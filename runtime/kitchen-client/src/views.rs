//! What a view of a signal may ask for, and how far its overview is ([standard
//! §6.7](../../../standard/spec/06-runtime-api.md)).

use serde::{Deserialize, Serialize};

use crate::calls::{RuntimeError, SourceView, Viewed};
use crate::runtime::Reply;

/// The most blocks one view asks for.
const MAX_BLOCKS: usize = 1024;

/// The most bytes a view's values take: one answer is one frame on every transport.
const MAX_BYTES: u64 = 48 << 20;

/// How far the overview of a signal is.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct OverviewState {
    /// The samples it covers.
    pub done: u64,
    /// The signal's samples; 0: it has no overview.
    pub total: u64,
    /// The signal in equal parts, in order: whether each is covered.
    #[serde(default)]
    pub built: Vec<bool>,
}

impl OverviewState {
    /// Whether there is nothing more to wait for.
    pub fn is_whole(&self) -> bool {
        self.done >= self.total
    }
}

/// Tells one subscriber how far an overview is; false once nobody listens. It never waits.
pub type TellOverview = Box<dyn Fn(OverviewState) -> bool + Send + Sync>;

/// Refuses a compression the wire has not.
#[cfg_attr(target_family = "wasm", allow(dead_code))]
pub(crate) fn check_compression(name: &str) -> Reply<()> {
    if ["", "none", "lz4", "zstd"].contains(&name) {
        return Ok(());
    }
    Err(RuntimeError::Invalid(format!("compression {name:?}: none, lz4 or zstd")))
}

/// Refuses a view that names nothing, or more than a screen shows.
#[cfg_attr(target_family = "wasm", allow(dead_code))]
pub(crate) fn check_view(view: &SourceView) -> Reply<()> {
    if view.blocks.len() > MAX_BLOCKS {
        return Err(RuntimeError::Invalid(format!("a view of {} blocks: at most {MAX_BLOCKS}", view.blocks.len())));
    }
    if !view.speed.is_finite() {
        return Err(RuntimeError::Invalid("a view's speed is a number".into()));
    }
    let first = (view.rows.len(), view.start, view.end, view.width);
    let others = view.blocks.iter().map(|b| (b.rows.len(), b.start, b.end, b.width));
    let mut bytes = 0u64;
    for (rows, start, end, width) in std::iter::once(first).chain(others) {
        if rows == 0 || start >= end || width == 0 {
            return Err(RuntimeError::Invalid("a view has rows, a range of samples and a width".into()));
        }
        // At most two values per column, or the samples when they are fewer
        let columns = (end - start).min(2 * u64::from(width));
        bytes = bytes.saturating_add(columns.saturating_mul(4 * rows as u64));
        if bytes > MAX_BYTES {
            return Err(RuntimeError::Invalid(format!(
                "a view of {rows} rows, {width} columns wide: ask for a screen's"
            )));
        }
    }
    Ok(())
}

/// Refuses an app's answer whose values are not what their shapes say, or not what was asked.
#[cfg_attr(target_family = "wasm", allow(dead_code))]
pub(crate) fn check_shape(view: &SourceView, viewed: &Viewed) -> Reply<()> {
    if viewed.blocks.len() != view.blocks.len() {
        let (asked, got) = (view.blocks.len(), viewed.blocks.len());
        return Err(RuntimeError::Invalid(format!("the app's view: {got} more blocks, asked for {asked}")));
    }
    let others = viewed.blocks.iter().map(|b| (&b.shape, b.values.len()));
    let mut bytes = 0;
    for (shape, values) in std::iter::once((&viewed.shape, viewed.values.len())).chain(others) {
        bytes += 4 * values as u64;
        if shape.iter().product::<u64>() != values as u64 || bytes > MAX_BYTES {
            return Err(RuntimeError::Invalid(format!("the app's view: {values} values as {shape:?}")));
        }
    }
    Ok(())
}
