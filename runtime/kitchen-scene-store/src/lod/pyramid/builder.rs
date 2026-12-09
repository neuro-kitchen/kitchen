//! Fills a [`Pyramid`] in the background, once, for every reader of it.
//!
//! One thread per pyramid reads the recording a chunk at a time, nearest the window being looked
//! at first and then outward (a new focus re-orders what is left), and reports each chunk done.
//! Views only draw from the pyramid, so two views of one recording never read the same samples
//! twice, and a zoomed-out view fills in as the reading advances. With the focus at sample 0 it
//! is a plain front-to-back build (as for a file pyramid).

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use crate::source::DenseSource;

use super::Pyramid;

/// Most values (channels × samples) one read holds.
const BLOCK_VALUES: usize = 1 << 22;
/// Seconds of recording per chunk (between progress reports and focus checks).
const CHUNK_SEC: f64 = 2.0;
/// No focus requested.
const NONE: u64 = u64::MAX;

/// Progress of a pyramid: the samples just built, and how many are built of all.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub filled: Range<u64>,
    pub done: u64,
    pub total: u64,
}

pub type OnProgress = Arc<dyn Fn(Progress) + Send + Sync>;

/// The background filler of one pyramid.
pub struct PyramidBuilder {
    focus: Arc<AtomicU64>,
    started: AtomicBool,
}

impl Default for PyramidBuilder {
    fn default() -> Self {
        Self { focus: Arc::new(AtomicU64::new(NONE)), started: AtomicBool::new(false) }
    }
}

impl PyramidBuilder {
    /// Starts filling (once), nearest sample `focus` first; later calls only move the focus.
    pub fn run(
        &self,
        source: Arc<dyn DenseSource>,
        pyramid: Arc<Pyramid>,
        focus: u64,
        cancel: Arc<AtomicBool>,
        on_progress: OnProgress,
    ) {
        self.focus.store(focus, Ordering::Relaxed);
        if self.started.swap(true, Ordering::Relaxed) {
            return;
        }
        let focus = self.focus.clone();
        // In a browser built with threads the builder is a web worker (`wasm_thread`); without
        // them the standard library reports it cannot start one, and the warning below says so
        #[cfg(not(all(target_family = "wasm", target_feature = "atomics")))]
        use std::thread;
        #[cfg(all(target_family = "wasm", target_feature = "atomics"))]
        use wasm_thread as thread;
        let spawned = thread::Builder::new()
            .name("minmax-pyramid".into())
            .spawn(move || fill(source.as_ref(), &pyramid, &focus, &cancel, &*on_progress));
        if let Err(e) = spawned {
            tracing::warn!("could not start building the min/max pyramid: {e}");
        }
    }
}

/// Chunks of `total` samples, nearest `focus` first, alternating after / before it.
pub fn order(total: u64, chunk: u64, focus: u64) -> Vec<Range<u64>> {
    let n = total.div_ceil(chunk);
    if n == 0 {
        return Vec::new();
    }
    let at = (focus / chunk).min(n - 1);
    let mut index = vec![at];
    for d in 1..n {
        index.extend([at + d].into_iter().filter(|&i| i < n));
        index.extend(at.checked_sub(d));
    }
    index.into_iter().map(|i| i * chunk..((i + 1) * chunk).min(total)).collect()
}

fn fill(
    source: &dyn DenseSource,
    pyramid: &Pyramid,
    focus: &AtomicU64,
    cancel: &AtomicBool,
    on_progress: &dyn Fn(Progress),
) {
    let info = source.shape();
    let total = info.samples;
    let chunk = ((info.rate * CHUNK_SEC) as u64).max(1);
    let done_of = |plan: &[Range<u64>]| {
        plan.iter().filter(|r| pyramid.covers(r.start, r.end)).map(|r| r.end - r.start).sum::<u64>()
    };
    let mut current = focus.load(Ordering::Relaxed);
    let mut plan = order(total, chunk, if current == NONE { 0 } else { current });
    loop {
        if cancel.load(Ordering::Relaxed) {
            return;
        }
        // A new focus: what is left, nearest it first
        let f = focus.load(Ordering::Relaxed);
        if f != current && f != NONE {
            current = f;
            plan = order(total, chunk, f);
        }
        let Some(next) = plan.iter().find(|r| !pyramid.covers(r.start, r.end)).cloned() else { return };
        let moved = || cancel.load(Ordering::Relaxed);
        match pyramid.fill(source, next.start, next.end, BLOCK_VALUES, moved) {
            Ok(true) => on_progress(Progress { filled: next, done: done_of(&plan), total }),
            Ok(false) => return,
            Err(e) => {
                tracing::warn!("building the min/max pyramid stopped: {e}");
                return;
            }
        }
    }
}
