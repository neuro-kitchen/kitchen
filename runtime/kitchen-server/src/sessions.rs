//! What each session has open, so that its documents are closed when its client is gone
//! ([standard §6.5](../../../standard/spec/06-runtime-api.md)). A client that left (it closed its
//! session) is done with them at once. One whose connection was lost may come back: they stay open
//! for a grace time.
//!
//! The runtime counts opens per caller, so a session closes as many as it opened, and a second
//! session of the same person keeps its own. A client that comes back says the key it had before
//! (`Request.session`): each document it opens again is closed for its earlier session, whether the
//! server has noticed that one's end or not.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use kitchen_client::{Answer, Caller, Cancel, Reply, Request, Runtime, RuntimeError};

/// The sessions of a server.
pub(crate) struct Sessions {
    runtime: Arc<dyn Runtime>,
    grace: Duration,
    held: Mutex<Held>,
}

#[derive(Default)]
struct Held {
    /// Sessions begun so far: the last one's number.
    last: u64,
    sessions: BTreeMap<u64, Holding>,
}

struct Holding {
    /// Who the server let in.
    peer: String,
    /// The client's own key; empty until it says one.
    key: String,
    /// The documents it has open, once per open.
    open: Vec<(Caller, String)>,
}

impl Holding {
    fn take(&mut self, caller: &Caller, doc: &str) -> bool {
        let at = self.open.iter().position(|(c, d)| c == caller && d == doc);
        at.map(|at| self.open.swap_remove(at)).is_some()
    }
}

impl Held {
    /// The sessions the client of `number` had before, under the same key.
    fn earlier(&mut self, number: u64) -> impl Iterator<Item = (u64, &mut Holding)> {
        let (peer, key) = self.sessions.get(&number).map(|h| (h.peer.clone(), h.key.clone())).unwrap_or_default();
        let same = move |h: &Holding| !key.is_empty() && h.key == key && h.peer == peer;
        self.sessions.range_mut(..number).filter(move |(_, h)| same(h)).map(|(n, h)| (*n, h))
    }
}

/// One session, from its welcome to its end.
pub(crate) struct Session {
    number: u64,
    sessions: Arc<Sessions>,
}

impl Sessions {
    /// None yet; what a lost session has open is closed after `grace`.
    pub(crate) fn new(runtime: Arc<dyn Runtime>, grace: Duration) -> Arc<Self> {
        Arc::new(Self { runtime, grace, held: Mutex::default() })
    }

    /// A session of `peer` begins.
    pub(crate) fn begin(self: &Arc<Self>, peer: &str) -> Arc<Session> {
        let mut held = self.held();
        held.last += 1;
        let number = held.last;
        held.sessions.insert(number, Holding { peer: peer.into(), key: String::new(), open: Vec::new() });
        drop(held);
        Arc::new(Session { number, sessions: self.clone() })
    }

    fn held(&self) -> MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Closes `open`; the runtime keeps those with unsaved edits. Call it with no lock held.
    fn close(&self, open: Vec<(Caller, String)>) {
        for (caller, doc) in open {
            if let Err(e) = self.runtime.call_from_client(&caller, Request::DocClose { doc }) {
                tracing::debug!("runtime server: closing a document for a client that is gone: {e}");
            }
        }
    }
}

impl Session {
    /// Answers `request`, noting the documents it opens and closes; `key`: the client's own, when
    /// the call says it.
    pub(crate) fn call(&self, key: &str, caller: &Caller, request: Request, cancel: &Cancel) -> Reply<Answer> {
        if let Request::DocClose { doc } = &request
            && !self.closes(key, caller, doc)
        {
            return self.not_its_own(caller, doc);
        }
        let opens = matches!(request, Request::DocOpen { .. });
        let answer = self.sessions.runtime.call_from_client_cancellable(caller, request, cancel);
        if opens && let Ok(Answer::Doc { state }) = &answer {
            self.opened(key, caller, &state.info.doc);
        }
        answer
    }

    /// `caller` has `doc` open once more. Taken over from the client's earlier session when that
    /// one had it; closed again when this session ended meanwhile.
    fn opened(&self, key: &str, caller: &Caller, doc: &str) {
        let one = (caller.clone(), doc.to_string());
        let twice = {
            let mut held = self.sessions.held();
            match held.sessions.get_mut(&self.number) {
                Some(mine) => {
                    mine.open.push(one.clone());
                    if !key.is_empty() {
                        mine.key = key.into();
                    }
                    held.earlier(self.number).any(|(_, h)| h.take(caller, doc))
                }
                None => true,
            }
        };
        if twice {
            self.sessions.close(vec![one]);
        }
    }

    /// Whether `caller` has `doc` open, in this session or the client's earlier one; not any more.
    fn closes(&self, key: &str, caller: &Caller, doc: &str) -> bool {
        let mut held = self.sessions.held();
        let Some(mine) = held.sessions.get_mut(&self.number) else { return false };
        if !key.is_empty() {
            mine.key = key.into();
        }
        mine.take(caller, doc) || held.earlier(self.number).any(|(_, h)| h.take(caller, doc))
    }

    /// Closing what this client did not open changes nothing, also for the same person's other
    /// sessions.
    fn not_its_own(&self, caller: &Caller, doc: &str) -> Reply<Answer> {
        match self.sessions.runtime.call_from_client(caller, Request::Docs)? {
            Answer::Docs { docs } if docs.iter().all(|d| d.doc != doc) => {
                Err(RuntimeError::NotFound(format!("no open document {doc}: open it first (doc.open)")))
            }
            _ => Ok(Answer::Done),
        }
    }

    /// The client left: what it still had open is closed now, also what an earlier session of it
    /// that was lost had. Blocking.
    pub(crate) fn left(&self) {
        let open = {
            let mut held = self.sessions.held();
            let mut gone: Vec<u64> = held.earlier(self.number).map(|(n, _)| n).collect();
            gone.push(self.number);
            gone.iter().filter_map(|n| held.sessions.remove(n)).flat_map(|h| h.open).collect()
        };
        self.sessions.close(open);
    }

    /// The connection was lost: what the client had open stays open for the grace time, and is then
    /// closed, except what it came back for.
    pub(crate) async fn lost(self: Arc<Self>) {
        let nothing = {
            let mut held = self.sessions.held();
            let nothing = held.sessions.get(&self.number).is_none_or(|h| h.open.is_empty());
            if nothing {
                held.sessions.remove(&self.number);
            }
            nothing
        };
        if nothing {
            return;
        }
        tokio::time::sleep(self.sessions.grace).await;
        let _ = tokio::task::spawn_blocking(move || {
            let gone = self.sessions.held().sessions.remove(&self.number);
            self.sessions.close(gone.map(|h| h.open).unwrap_or_default());
        })
        .await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Opens the document a call names, and counts what is closed.
    #[derive(Default)]
    struct Counts {
        closed: Mutex<Vec<String>>,
    }

    impl Runtime for Counts {
        fn call(&self, _: &Caller, request: Request) -> Reply<Answer> {
            Ok(match request {
                Request::DocOpen { path, .. } => {
                    let info = kitchen_client::DocInfo { doc: path, ..Default::default() };
                    Answer::Doc { state: kitchen_client::DocState { info, body: Default::default() } }
                }
                Request::DocClose { doc } => {
                    self.closed.lock().unwrap().push(doc);
                    Answer::Done
                }
                _ => Answer::Docs { docs: Vec::new() },
            })
        }
    }

    fn open(session: &Session, key: &str, doc: &str) {
        let request = Request::DocOpen { kind: "list".into(), path: doc.into() };
        session.call(key, &Caller::new("ana", "app"), request, &Cancel::default()).unwrap();
    }

    #[test]
    fn a_client_that_comes_back_takes_its_own_documents_over() {
        let runtime = Arc::new(Counts::default());
        let sessions = Sessions::new(runtime.clone(), Duration::from_secs(600));
        let closed = || std::mem::take(&mut *runtime.closed.lock().unwrap());
        let (first, other) = (sessions.begin("ana"), sessions.begin("ana"));
        open(&first, "k", "a");
        open(&first, "k", "b");
        open(&other, "z", "a");
        assert!(closed().is_empty());

        // Back under the same key, before the server hears that the first is lost
        let second = sessions.begin("ana");
        open(&second, "k", "a");
        assert_eq!(closed(), ["a"], "the first session's");
        open(&second, "k", "a");
        assert!(closed().is_empty(), "opened twice by the client itself");
        second.left();
        let mut all = closed();
        all.sort();
        assert_eq!(all, ["a", "a", "b"], "with what was left of the first");

        // Somebody else saying the same key takes nothing; closing what one did not open neither
        let eve = sessions.begin("eve");
        open(&eve, "z", "c");
        let close = Request::DocClose { doc: "a".into() };
        assert!(eve.call("z", &Caller::new("eve", "app"), close, &Cancel::default()).is_err());
        assert!(closed().is_empty());
        other.left();
        assert_eq!(closed(), ["a"]);

        // An open answered after its session ended is closed again
        open(&other, "z", "d");
        assert_eq!(closed(), ["d"]);
    }
}
