//! The values the app's own screens and its panels share ([`Values`]): what is selected, which
//! file is open. The app names each once; whoever sets one tells everybody who watches it.
//!
//! ```
//! let values = kitchen_panels::Values::default();
//! values.define("units", "The units selected, by id", serde_json::json!([]));
//! values.set("units", serde_json::json!([3, 7]), "app").unwrap();
//! assert_eq!(values.get("units"), Some(serde_json::json!([3, 7])));
//! ```

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::task::{Context, Poll, Waker};

use serde_json::Value;

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// The shared values of an app; clones are the same ones.
#[derive(Clone, Default)]
pub struct Values(Arc<Mutex<Held>>);

#[derive(Default)]
struct Held {
    /// Shares whatever is asked for, as null (`check`, where there is no app).
    any: bool,
    named: BTreeMap<String, Named>,
    watchers: Vec<Weak<Queue>>,
}

struct Named {
    summary: String,
    value: Value,
}

/// A value that changed.
#[derive(Clone, Debug, PartialEq)]
pub struct Changed {
    /// Its name.
    pub name: String,
    /// What it is now.
    pub value: Value,
    /// Who set it: `app`, `panel:<id>`.
    pub by: String,
}

impl Values {
    /// Shares the value `name`, `value` at first; `summary` says what it is.
    pub fn define(&self, name: impl Into<String>, summary: impl Into<String>, value: Value) {
        lock(&self.0).named.insert(name.into(), Named { summary: summary.into(), value });
    }

    /// Values that share whatever name is asked for: a panel checked without its app.
    pub(crate) fn of_any_name() -> Self {
        let values = Self::default();
        lock(&values.0).any = true;
        values
    }

    /// The names, each with what it is.
    pub fn names(&self) -> Vec<(String, String)> {
        lock(&self.0).named.iter().map(|(name, n)| (name.clone(), n.summary.clone())).collect()
    }

    /// The value `name` now; `None`: the app shares none of that name.
    pub fn get(&self, name: &str) -> Option<Value> {
        let held = lock(&self.0);
        held.named.get(name).map(|n| n.value.clone()).or(held.any.then_some(Value::Null))
    }

    /// Sets the value `name` and tells those who watch it. The same value again tells nobody.
    ///
    /// # Errors
    ///
    /// The app shares no value of that name.
    pub fn set(&self, name: &str, value: Value, by: &str) -> Result<(), String> {
        let mut wakers = Vec::new();
        {
            let mut held = lock(&self.0);
            // Two borrows of one lock: what is shared, and who watches it
            let held = &mut *held;
            if !held.named.contains_key(name) {
                return if held.any { Ok(()) } else { Err(unknown(held, name)) };
            }
            let Some(named) = held.named.get_mut(name) else { return Ok(()) };
            if named.value == value {
                return Ok(());
            }
            named.value = value.clone();
            held.watchers.retain(|w| {
                let Some(queue) = w.upgrade() else { return false };
                if queue.names.contains(name) {
                    let mut waiting = lock(&queue.waiting);
                    // Only the newest of a value that changes faster than it is read
                    waiting.changes.retain(|c| c.name != name);
                    waiting.changes.push_back(Changed { name: name.into(), value: value.clone(), by: by.into() });
                    wakers.extend(waiting.reader.take());
                }
                true
            });
        }
        wakers.into_iter().for_each(Waker::wake);
        Ok(())
    }

    /// The changes of the values `names` from now on.
    ///
    /// # Errors
    ///
    /// The app shares no value of one of the names.
    pub fn watch<S: AsRef<str>>(&self, names: &[S]) -> Result<ValueEvents, String> {
        let mut held = lock(&self.0);
        if let Some(name) = names.iter().find(|n| !held.any && !held.named.contains_key(n.as_ref())) {
            return Err(unknown(&held, name.as_ref()));
        }
        let queue = Arc::new(Queue {
            names: names.iter().map(|n| n.as_ref().to_string()).collect(),
            waiting: Mutex::default(),
        });
        held.watchers.retain(|w| w.strong_count() > 0);
        held.watchers.push(Arc::downgrade(&queue));
        Ok(ValueEvents(queue))
    }
}

fn unknown(held: &Held, name: &str) -> String {
    let names: Vec<&str> = held.named.keys().map(String::as_str).collect();
    let names = if names.is_empty() { "none".to_string() } else { names.join(", ") };
    format!("the app shares no value {name:?} (it shares: {names})")
}

struct Queue {
    names: BTreeSet<String>,
    waiting: Mutex<Waiting>,
}

#[derive(Default)]
struct Waiting {
    changes: VecDeque<Changed>,
    ended: bool,
    reader: Option<Waker>,
}

/// The changes of some shared values, until it is dropped.
pub struct ValueEvents(Arc<Queue>);

impl ValueEvents {
    /// The next change, when it comes; `None` once it was ended.
    pub async fn next(&mut self) -> Option<Changed> {
        std::future::poll_fn(|cx| self.poll_next(cx)).await
    }

    pub(crate) fn poll_next(&mut self, cx: &mut Context<'_>) -> Poll<Option<Changed>> {
        let mut waiting = lock(&self.0.waiting);
        if waiting.ended {
            return Poll::Ready(None);
        }
        if let Some(change) = waiting.changes.pop_front() {
            return Poll::Ready(Some(change));
        }
        waiting.reader = Some(cx.waker().clone());
        Poll::Pending
    }

    /// What ends it from elsewhere.
    pub(crate) fn end(&self) -> End {
        End(self.0.clone())
    }
}

/// Ends a [`ValueEvents`]: its `next` answers `None`.
pub(crate) struct End(Arc<Queue>);

impl End {
    pub(crate) fn end(&self) {
        let reader = {
            let mut waiting = lock(&self.0.waiting);
            waiting.ended = true;
            waiting.reader.take()
        };
        if let Some(reader) = reader {
            reader.wake();
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn poll(events: &mut ValueEvents) -> Poll<Option<Changed>> {
        events.poll_next(&mut Context::from_waker(Waker::noop()))
    }

    #[test]
    fn a_change_is_told_once_and_only_the_newest() {
        let values = Values::default();
        values.define("units", "Selected", json!([]));
        values.define("file", "Open", Value::Null);
        let mut units = values.watch(&["units"]).unwrap();
        assert_eq!(poll(&mut units), Poll::Pending);
        values.set("units", json!([1]), "app").unwrap();
        values.set("units", json!([1, 2]), "panel:a").unwrap();
        values.set("units", json!([1, 2]), "app").unwrap();
        values.set("file", json!("x"), "app").unwrap();
        let change = Changed { name: "units".into(), value: json!([1, 2]), by: "panel:a".into() };
        assert_eq!(poll(&mut units), Poll::Ready(Some(change)));
        assert_eq!(poll(&mut units), Poll::Pending);
        units.end().end();
        assert_eq!(poll(&mut units), Poll::Ready(None));
    }

    #[test]
    fn a_name_the_app_does_not_share_is_refused_with_those_it_does() {
        let values = Values::default();
        values.define("units", "Selected", json!([]));
        assert!(values.set("unit", json!(1), "app").unwrap_err().contains("units"));
        assert!(values.watch(&["unit"]).is_err());
        assert_eq!(values.get("unit"), None);
    }
}
