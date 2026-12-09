//! Level of detail: what a view of a dense source gets at a resolution. A zoomed-out series is a
//! min/max envelope (one `[min, max]` per pixel column keeps every spike visible), read from a
//! pyramid of the whole source when it is built, folded from samples when it is not.
//!
//! - [`envelope`]: the min/max folds.
//! - [`read`]: pipelined reading (the next block read while this one is folded).
//! - [`pyramid`]: the min/max pyramid of a whole source (in memory or in a file beside it) and
//!   its background builder.

pub mod envelope;
pub mod pyramid;
pub mod read;

pub use pyramid::{FILE_BASE, MEMORY_BASE, Pyramid, PyramidBuilder, PyramidIdentity};
