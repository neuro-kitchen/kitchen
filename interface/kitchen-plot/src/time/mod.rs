//! Charts bound to time: which rows they show for the clock, and when to build them again.

pub mod filter;
pub mod update;

pub use filter::{range_of, rows_in, visible_rows};
pub use update::needs_rebuild;
