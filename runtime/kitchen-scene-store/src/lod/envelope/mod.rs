//! The min/max reduction every envelope goes through (moved from dsp-kitchen's
//! `dspk::view::envelope`, 2026-12-07; the device version stays there until kitchen-compute has
//! its pointwise helpers).
//!
//! - [`fold`](mod@fold): folds samples into `[min, max]` columns (vectorized, split across
//!   kitchen-threads, NaN skipped), for channel-major and time-major blocks.
//! - [`buckets`]: min/max of one slice into a fixed number of buckets.

pub mod buckets;
pub mod fold;

pub use buckets::{min_max_decimate, min_max_decimate_into};
pub use fold::{Block, Columns, EMPTY, finish, fold, fold_block, fold_row, mean_range, merge};
