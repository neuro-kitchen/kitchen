//! Why the store could not answer.

/// An error of the store, its sources or its pyramids.
#[derive(Debug, Clone, PartialEq)]
pub enum StoreError {
    /// A file could not be read or written.
    Io(String),
    /// A setting or a document is wrong.
    InvalidConfig(String),
    /// A channel past the source's last.
    InvalidChannel { channel: usize, total: usize },
    /// Samples outside the source.
    SampleRange { start: u64, end: u64, total: u64 },
    /// A buffer of the wrong size.
    ShapeMismatch { expected: Vec<usize>, actual: Vec<usize> },
    /// A format or dtype the store does not read.
    UnsupportedFormat(String),
    /// No entity at that path, or not one the query fits.
    NoEntity(String),
}

pub type StoreResult<T> = Result<T, StoreError>;

impl std::fmt::Display for StoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            StoreError::Io(e) => write!(f, "{e}"),
            StoreError::InvalidConfig(e) => write!(f, "{e}"),
            StoreError::InvalidChannel { channel, total } => write!(f, "channel {channel} of {total}"),
            StoreError::SampleRange { start, end, total } => write!(f, "samples {start}..{end} of {total}"),
            StoreError::ShapeMismatch { expected, actual } => write!(f, "shape {actual:?}, expected {expected:?}"),
            StoreError::UnsupportedFormat(e) => write!(f, "not read here: {e}"),
            StoreError::NoEntity(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<std::io::Error> for StoreError {
    fn from(e: std::io::Error) -> Self {
        StoreError::Io(e.to_string())
    }
}
