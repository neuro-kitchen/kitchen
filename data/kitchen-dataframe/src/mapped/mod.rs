//! Tables larger than memory, off wasm (feature `mapped`): each column an Arrow IPC file of its own,
//! memory-mapped. The system loads the parts that are read and drops them when memory is needed; the
//! files are read-only, and other programs (Python, Rust cells) map the same ones.
//!
//! | File | What |
//! |---|---|
//! | `column.rs` | one column's file: written, mapped, where its values are |
//! | `open.rs` | a CSV, TSV, Parquet or Arrow file opened through column files, the reading and the writing on threads of their own |
//! | `parquet.rs` | a Parquet file: a column's file is made when the column is first used |
//! | `spool.rs` | a column written as its values come; the disk space needed |
//! | `steps.rs` | steps on such a table, in batches, the outcome in column files too |
//! | `task.rs` | work on its own thread: progress, cancel, awaited or joined |
//! | `cache.rs` | the folder column files are kept in, and its size limit |
//!
//! Only column files are mapped, never the file opened: a mapped file that another program shortens
//! ends the process. A file is read batch by batch into column files. A column's Arrow file is
//! written from its mapped values; making a column hold a median or a sort key needs that column in
//! memory, so each column must fit; the table need not.

mod cache;
mod column;
mod open;
mod parquet;
mod spool;
mod steps;
mod task;

pub use cache::{Cache, SourceState};
pub use column::{ColumnFile, map_column, write_column};
pub use open::{open, open_now, open_with};
pub use spool::{ColumnWriter, Columns};
pub use steps::Store;
pub(crate) use steps::apply;
pub use task::{Progress, Task};
