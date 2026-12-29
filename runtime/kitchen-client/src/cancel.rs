//! [`Cancel`]: one flag shared by whoever waits for some work and whoever does it.

use std::collections::BTreeMap;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll, Waker};

use crate::lock;

/// Stops a run or a call from another thread, between pieces. Its clones are the same flag.
#[derive(Clone, Debug, Default)]
pub struct Cancel(Arc<Shared>);

#[derive(Debug, Default)]
struct Shared {
    asked: AtomicBool,
    waiting: Mutex<Waiting>,
}

/// The tasks waiting for the flag ([`Cancelled`]), each under a number of its own.
#[derive(Debug, Default)]
struct Waiting {
    next: u64,
    wakers: BTreeMap<u64, Waker>,
}

impl Cancel {
    /// Whether the work was asked to stop.
    pub fn is_cancelled(&self) -> bool {
        self.0.asked.load(Ordering::Relaxed)
    }

    /// The flag itself, for work that looks at an [`AtomicBool`]. Only [`Self::cancel`] sets it:
    /// who waits is told then.
    pub fn flag(&self) -> &AtomicBool {
        &self.0.asked
    }

    /// Asks the work to stop. Nothing takes it back.
    pub fn cancel(&self) {
        self.0.asked.store(true, Ordering::Relaxed);
        let wakers = std::mem::take(&mut lock(&self.0.waiting).wakers);
        for waker in wakers.into_values() {
            waker.wake();
        }
    }

    /// Waits, in async code, until the work is asked to stop.
    pub fn cancelled(&self) -> Cancelled {
        Cancelled { cancel: self.clone(), number: None }
    }
}

/// What [`Cancel::cancelled`] gives.
#[derive(Debug)]
pub struct Cancelled {
    cancel: Cancel,
    number: Option<u64>,
}

impl Future for Cancelled {
    type Output = ();

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
        let this = self.get_mut();
        // The flag is read with the lock held: a cancel after this finds the waker
        let mut waiting = lock(&this.cancel.0.waiting);
        if this.cancel.is_cancelled() {
            return Poll::Ready(());
        }
        let number = match this.number {
            Some(number) => number,
            None => {
                waiting.next += 1;
                waiting.next
            }
        };
        this.number = Some(number);
        waiting.wakers.insert(number, cx.waker().clone());
        Poll::Pending
    }
}

impl Drop for Cancelled {
    fn drop(&mut self) {
        if let Some(number) = self.number {
            lock(&self.cancel.0.waiting).wakers.remove(&number);
        }
    }
}
