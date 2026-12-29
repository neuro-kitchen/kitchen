//! A folder that is not shared whole with paired clients ([`Limit`],
//! [`crate::Local::limit_clients`]): which of its files they may name, and by it which documents,
//! runs and results.

use std::collections::HashSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::lock;

/// Whether paired clients may name a file or folder of the runtime's folder: asked at every call,
/// with its whole path, links followed. What a client may name without a limit, [`crate::for_clients`]
/// says.
pub type Limit = Arc<dyn Fn(&Path) -> bool + Send + Sync>;

/// A runtime's limit, and the runs its clients started: the only ones they may name, since a run
/// does not say which files it read.
pub(crate) struct Limited {
    files: Limit,
    runs: Mutex<HashSet<String>>,
}

impl Limited {
    pub(crate) fn new(files: Limit) -> Self {
        Self { files, runs: Mutex::default() }
    }

    pub(crate) fn lets(&self, path: &Path) -> bool {
        (self.files)(path)
    }

    /// A client started run `run`.
    pub(crate) fn started(&self, run: &str) {
        lock(&self.runs).insert(run.into());
    }

    /// Whether a client started run `run`.
    pub(crate) fn has(&self, run: &str) -> bool {
        lock(&self.runs).contains(run)
    }

    /// The runs clients started.
    pub(crate) fn runs(&self) -> Vec<String> {
        lock(&self.runs).iter().cloned().collect()
    }
}
