//! The changes a runtime has to tell, in the order they were made, and who watches them.
//!
//! A change is put in line ([`Feed::change`]) under the lock of what changed, so the line has the
//! order of the revisions; it is told ([`Feed::tell`]) once that lock is let go. One thread tells
//! at a time, holding no lock while it does; a thread that finds another one telling leaves its
//! change to it.

use std::collections::{HashSet, VecDeque};
use std::sync::{Arc, Mutex};

use crate::calls::Watched;
use crate::documents::Change;
use crate::events::EventSender;
use crate::lock;

/// What a caller may see of the open documents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// All of them: the runtime's own process.
    Everything,
    /// Those a paired client may name: inside the served folder, not hidden.
    Clients,
}

impl Reach {
    /// Whether a document is seen, `for_clients` saying whether a paired client may name it.
    pub(crate) fn sees(self, for_clients: bool) -> bool {
        for_clients || self == Self::Everything
    }
}

/// One subscription.
pub(crate) struct Watcher {
    watch: Watched,
    reach: Reach,
    /// Documents and runs it was not told the first event of yet: that event says where they are,
    /// so changes in line before it are not told.
    awaited: Mutex<HashSet<String>>,
    /// Every run, and what each says: the program the runtime is in.
    all_runs: bool,
    sender: EventSender,
}

impl Watcher {
    /// A subscription to `watch`, told through `sender`; `awaited`: what gets a [`Feed::first`].
    pub(crate) fn new(watch: Watched, reach: Reach, awaited: HashSet<String>, sender: EventSender) -> Arc<Self> {
        Arc::new(Self { watch, reach, awaited: Mutex::new(awaited), all_runs: false, sender })
    }

    /// A subscription of the program itself to every run, told through `sender`.
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    pub(crate) fn of_runs(sender: EventSender) -> Arc<Self> {
        let (watch, awaited) = (Watched::default(), Mutex::default());
        Arc::new(Self { watch, reach: Reach::Everything, awaited, all_runs: true, sender })
    }

    fn wants(&self, change: &Change, for_clients: bool) -> bool {
        let (id, watched) = match change {
            Change::Doc { info, .. } => {
                let named = self.watch.all_docs || self.watch.docs.contains(&info.doc);
                (&info.doc, named && self.reach.sees(for_clients))
            }
            // One not for clients only says that the run told something ([`crate::Told`])
            Change::Run { run, .. } => (run, self.all_runs || (for_clients && self.watch.runs.contains(run))),
            // Told by the app itself, to those that watch it alone
            Change::Overview { .. } | Change::Missed { .. } => return false,
        };
        watched && !lock(&self.awaited).contains(id)
    }

    fn first(&self, change: Change) {
        match &change {
            Change::Doc { info, .. } => lock(&self.awaited).remove(&info.doc),
            Change::Run { run, .. } => lock(&self.awaited).remove(run),
            Change::Overview { .. } | Change::Missed { .. } => false,
        };
        self.sender.send(change);
    }

    /// Tells this subscription alone; false once nobody listens.
    #[cfg_attr(target_family = "wasm", allow(dead_code))]
    pub(crate) fn tell(&self, change: Change) -> bool {
        self.sender.send(change)
    }
}

enum Line {
    Join(Arc<Watcher>),
    First(Arc<Watcher>, Change),
    Change { change: Change, for_clients: bool },
}

#[derive(Default)]
pub(crate) struct Feed {
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    line: VecDeque<Line>,
    watchers: Vec<Arc<Watcher>>,
    telling: bool,
}

impl Feed {
    /// Puts `change` in line; `for_clients`: whether paired clients may see what changed.
    pub(crate) fn change(&self, change: Change, for_clients: bool) {
        let mut state = lock(&self.state);
        // Nobody watches, and nobody is about to
        if state.watchers.is_empty() && state.line.is_empty() {
            return;
        }
        state.line.push_back(Line::Change { change, for_clients });
    }

    /// `watcher` is told of the changes put in line from now on.
    pub(crate) fn join(&self, watcher: Arc<Watcher>) {
        lock(&self.state).line.push_back(Line::Join(watcher));
    }

    /// Where something `watcher` watches is now: its first event of it.
    pub(crate) fn first(&self, watcher: &Arc<Watcher>, change: Change) {
        lock(&self.state).line.push_back(Line::First(watcher.clone(), change));
    }

    /// Tells what is in line. Call it with no lock held.
    pub(crate) fn tell(&self) {
        let mut state = lock(&self.state);
        if state.telling {
            return;
        }
        state.telling = true;
        while let Some(next) = state.line.pop_front() {
            match next {
                Line::Join(watcher) => {
                    state.watchers.retain(|w| !w.sender.is_unwatched());
                    state.watchers.push(watcher);
                }
                Line::First(watcher, change) => {
                    drop(state);
                    watcher.first(change);
                    state = lock(&self.state);
                }
                Line::Change { change, for_clients } => {
                    state.watchers.retain(|w| !w.sender.is_unwatched());
                    let told: Vec<_> =
                        state.watchers.iter().filter(|w| w.wants(&change, for_clients)).cloned().collect();
                    drop(state);
                    for watcher in told {
                        watcher.sender.send(change.clone());
                    }
                    state = lock(&self.state);
                }
            }
        }
        state.telling = false;
    }
}
