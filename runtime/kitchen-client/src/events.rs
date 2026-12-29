//! What a subscriber holds ([`Events`], from [`crate::Runtime::subscribe`]) and what tells it
//! ([`EventSender`]): a bounded queue between them. Telling never waits: a subscriber too slow for
//! the queue is told how many events were left out ([`Change::Missed`]), and reads again what it
//! watches ([standard §6.6](../../../standard/spec/06-runtime-api.md)).

use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::task::{Context, Poll, Waker};
use std::time::{Duration, Instant};

use crate::documents::{Change, Event};
use crate::lock;

/// The events a subscription keeps for a subscriber that is behind.
pub const EVENTS_WAITING: usize = 256;

/// A subscription: its events, in order, until it is dropped or the runtime ends it.
///
/// Plain code waits with [`Self::recv`] (never on a page's main thread); async code with
/// [`Self::next`], which needs no thread per subscriber.
pub struct Events {
    queue: Arc<Queue>,
}

/// The runtime's side of an [`Events`]. Dropping it ends the subscription.
pub struct EventSender {
    queue: Arc<Queue>,
}

struct Queue {
    waiting: Mutex<Waiting>,
    arrived: Condvar,
}

struct Waiting {
    changes: VecDeque<Change>,
    room: usize,
    /// Events left out since the last one kept.
    missed: u64,
    /// Events given so far.
    given: u64,
    /// The sender is gone.
    ended: bool,
    /// The subscriber is gone.
    left: bool,
    reader: Option<Waker>,
    writer: Option<Waker>,
}

impl Waiting {
    fn next(&mut self) -> Option<Event> {
        let change = match self.changes.pop_front() {
            Some(change) => change,
            None if self.missed > 0 => Change::Missed { events: std::mem::take(&mut self.missed) },
            None => return None,
        };
        self.given += 1;
        Some(Event { sequence: self.given, change })
    }
}

impl Events {
    /// A subscription that keeps up to `room` events for a subscriber that is behind.
    pub fn channel(room: usize) -> (EventSender, Events) {
        let waiting = Waiting {
            changes: VecDeque::new(),
            room: room.max(1),
            missed: 0,
            given: 0,
            ended: false,
            left: false,
            reader: None,
            writer: None,
        };
        let queue = Arc::new(Queue { waiting: Mutex::new(waiting), arrived: Condvar::new() });
        (EventSender { queue: queue.clone() }, Events { queue })
    }

    /// The next event, waiting for it; `None` once the subscription ended.
    pub fn recv(&self) -> Option<Event> {
        let mut waiting = lock(&self.queue.waiting);
        loop {
            if let Some(event) = waiting.next() {
                return Some(event);
            }
            if waiting.ended {
                return None;
            }
            waiting = self.queue.arrived.wait(waiting).unwrap_or_else(|e| e.into_inner());
        }
    }

    /// The next event, waiting at most `timeout` for it; `None` when none came or the subscription
    /// ended ([`Self::ended`] tells which).
    pub fn recv_timeout(&self, timeout: Duration) -> Option<Event> {
        let Some(until) = Instant::now().checked_add(timeout) else { return self.recv() };
        let mut waiting = lock(&self.queue.waiting);
        loop {
            if let Some(event) = waiting.next() {
                return Some(event);
            }
            if waiting.ended {
                return None;
            }
            let left = until.checked_duration_since(Instant::now()).filter(|left| !left.is_zero())?;
            waiting = self.queue.arrived.wait_timeout(waiting, left).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// The next event if one is there.
    pub fn try_recv(&self) -> Option<Event> {
        lock(&self.queue.waiting).next()
    }

    /// Whether the runtime ended the subscription and every event was read.
    pub fn ended(&self) -> bool {
        let waiting = lock(&self.queue.waiting);
        waiting.ended && waiting.changes.is_empty() && waiting.missed == 0
    }

    /// The next event, for async code; `None` once the subscription ended.
    pub async fn next(&mut self) -> Option<Event> {
        std::future::poll_fn(|cx| self.poll_next(cx)).await
    }

    /// [`Self::next`], as a stream is polled.
    pub fn poll_next(&mut self, cx: &mut Context<'_>) -> Poll<Option<Event>> {
        let mut waiting = lock(&self.queue.waiting);
        if let Some(event) = waiting.next() {
            return Poll::Ready(Some(event));
        }
        if waiting.ended {
            return Poll::Ready(None);
        }
        waiting.reader = Some(cx.waker().clone());
        Poll::Pending
    }
}

impl std::fmt::Debug for Events {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let waiting = lock(&self.queue.waiting);
        f.debug_struct("Events").field("waiting", &waiting.changes.len()).field("ended", &waiting.ended).finish()
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        let writer = {
            let mut waiting = lock(&self.queue.waiting);
            waiting.left = true;
            waiting.changes.clear();
            waiting.writer.take()
        };
        if let Some(writer) = writer {
            writer.wake();
        }
    }
}

impl EventSender {
    /// Tells the subscriber of `change`, without waiting: when the queue is full it is left out and
    /// counted. False once the subscriber is gone.
    pub fn send(&self, change: Change) -> bool {
        let reader = {
            let mut waiting = lock(&self.queue.waiting);
            if waiting.left {
                return false;
            }
            // What was left out is told before anything later
            let places = if waiting.missed > 0 { 2 } else { 1 };
            if waiting.changes.len() + places > waiting.room {
                // One of none is after a lost connection: that is not lost too
                waiting.missed += if let Change::Missed { events } = change { events.max(1) } else { 1 };
            } else {
                if waiting.missed > 0 {
                    let events = std::mem::take(&mut waiting.missed);
                    waiting.changes.push_back(Change::Missed { events });
                }
                waiting.changes.push_back(change);
            }
            waiting.reader.take()
        };
        self.queue.arrived.notify_one();
        if let Some(reader) = reader {
            reader.wake();
        }
        true
    }

    /// Whether the subscriber is gone.
    pub fn is_unwatched(&self) -> bool {
        lock(&self.queue.waiting).left
    }

    /// Waits, in async code, until the subscriber is gone.
    pub async fn unwatched(&self) {
        std::future::poll_fn(|cx| {
            let mut waiting = lock(&self.queue.waiting);
            if waiting.left {
                return Poll::Ready(());
            }
            waiting.writer = Some(cx.waker().clone());
            Poll::Pending
        })
        .await
    }
}

impl std::fmt::Debug for EventSender {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EventSender").field("unwatched", &self.is_unwatched()).finish()
    }
}

impl Drop for EventSender {
    fn drop(&mut self) {
        let reader = {
            let mut waiting = lock(&self.queue.waiting);
            waiting.ended = true;
            waiting.reader.take()
        };
        self.queue.arrived.notify_all();
        if let Some(reader) = reader {
            reader.wake();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(n: usize) -> Change {
        Change::Run { run: n.to_string(), state: crate::RunState::Queued }
    }

    #[test]
    fn a_full_queue_leaves_events_out_and_says_how_many() {
        let (sender, events) = Events::channel(3);
        for n in 0..5 {
            assert!(sender.send(run(n)));
        }
        let read: Vec<Event> = std::iter::from_fn(|| events.try_recv()).collect();
        let expected = [run(0), run(1), run(2), Change::Missed { events: 2 }];
        assert_eq!(read.iter().map(|e| e.change.clone()).collect::<Vec<_>>(), expected);
        assert_eq!(read.iter().map(|e| e.sequence).collect::<Vec<_>>(), [1, 2, 3, 4]);

        // What was left out is told before what comes after it
        for n in 0..4 {
            sender.send(run(n));
        }
        assert_eq!(events.try_recv().unwrap().change, run(0));
        assert_eq!(events.try_recv().unwrap().change, run(1));
        sender.send(run(4));
        assert_eq!(events.recv().unwrap().change, run(2));
        assert_eq!(events.recv().unwrap().change, Change::Missed { events: 1 });
        assert_eq!(events.recv().unwrap().change, run(4));
    }

    #[test]
    fn either_side_ends_it() {
        let (sender, events) = Events::channel(8);
        sender.send(run(0));
        drop(sender);
        assert!(!events.ended());
        assert!(events.recv().is_some());
        assert!(events.recv().is_none() && events.ended());

        let (sender, events) = Events::channel(8);
        assert!(events.recv_timeout(Duration::from_millis(1)).is_none() && !events.ended());
        drop(events);
        assert!(sender.is_unwatched() && !sender.send(run(0)));
    }
}
