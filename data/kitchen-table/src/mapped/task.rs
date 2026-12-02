//! Work on its own thread. It needs no async runtime: the [`Task`] is a future any executor awaits,
//! or is joined.

use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll, Waker};

use crate::{TableError, TableResult};

/// How far work is, and whether to stop it. Clones are the same work's.
#[derive(Clone, Debug, Default)]
pub struct Progress(Arc<State>);

#[derive(Debug, Default)]
struct State {
    done: AtomicU64,
    total: AtomicU64,
    cancelled: AtomicBool,
}

impl Progress {
    /// Done and total, in bytes read (total 0: not known yet).
    pub fn get(&self) -> (u64, u64) {
        (self.0.done.load(Ordering::Relaxed), self.0.total.load(Ordering::Relaxed))
    }

    /// Whether it was asked to stop.
    pub fn cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Relaxed)
    }

    /// Whether `other` is the same work's.
    pub fn same(&self, other: &Progress) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }

    /// Asks the work to stop.
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Relaxed);
    }

    pub(crate) fn total(&self, total: u64) {
        self.0.total.store(total, Ordering::Relaxed);
    }

    pub(crate) fn done(&self, done: u64) {
        self.0.done.store(done, Ordering::Relaxed);
    }

    pub(crate) fn check(&self) -> TableResult<()> {
        match self.cancelled() {
            true => Err(TableError::Cancelled),
            false => Ok(()),
        }
    }
}

struct Slot<T> {
    value: Mutex<(Option<T>, Option<Waker>)>,
    ready: Condvar,
}

/// Work started on its own thread.
pub struct Task<T> {
    slot: Arc<Slot<TableResult<T>>>,
    /// How far it is; cancels it.
    pub progress: Progress,
}

impl<T: Send + 'static> Task<T> {
    /// Starts `work`.
    pub fn start(work: impl FnOnce(&Progress) -> TableResult<T> + Send + 'static) -> Self {
        let slot = Arc::new(Slot { value: Mutex::new((None, None)), ready: Condvar::new() });
        let progress = Progress::default();
        let (s, p) = (slot.clone(), progress.clone());
        std::thread::spawn(move || {
            // A panic is an error of the task: whoever waits still wakes
            let out = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&p)))
                .unwrap_or_else(|_| Err(TableError::Length("the work stopped unexpectedly".into())));
            let mut value = s.value.lock().unwrap_or_else(|e| e.into_inner());
            value.0 = Some(out);
            if let Some(w) = value.1.take() {
                w.wake();
            }
            s.ready.notify_all();
        });
        Self { slot, progress }
    }

    /// Waits for it (blocking).
    pub fn join(self) -> TableResult<T> {
        let mut value = self.slot.value.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(v) = value.0.take() {
                return v;
            }
            value = self.slot.ready.wait(value).unwrap_or_else(|e| e.into_inner());
        }
    }
}

impl<T> Future for Task<T> {
    type Output = TableResult<T>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        let mut value = self.slot.value.lock().unwrap_or_else(|e| e.into_inner());
        match value.0.take() {
            Some(v) => Poll::Ready(v),
            None => {
                value.1 = Some(cx.waker().clone());
                Poll::Pending
            }
        }
    }
}
