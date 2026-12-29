//! [`Reconnecting`]: a [`Remote`] that comes back by itself when its connection is lost
//! ([standard §6.5, §6.6](../../../standard/spec/06-runtime-api.md)).
//!
//! One thread waits for the session to end, connects again, opens again what its callers had open,
//! takes their subscriptions up again, and only then lets calls through. Callers wait on a lock and
//! a condition, never on the network. A session is told from the one before by its number: what a
//! call learned on a session that is gone is not noted as true of the next.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use kitchen_client::{
    Answer, Caller, Cancel, Change, EVENTS_WAITING, EventSender, Events, Reply, Request, Runtime, RuntimeError, Watched,
};
use kitchen_network::auth::ClientIdentity;
use kitchen_network::pair::WebWelcome;

use crate::remote::{Outcome, cancelled, is_gone, new_key};
use crate::{Remote, RemoteOptions, ServerError, ServerResult};

/// How long one attempt waits for the server. QUIC alone waits half a minute, longer and longer
/// between two tries: a network that is back would not be noticed for as long.
const ANSWERS: Duration = Duration::from_secs(5);

/// How a [`Reconnecting`] tries.
#[derive(Clone, Debug)]
pub struct ReconnectOptions {
    /// The wait after the first attempt that failed; the first is made at once.
    pub first_wait: Duration,
    /// Each wait is twice the one before, up to this one.
    pub longest_wait: Duration,
    /// How long a call that only reads waits for the connection to come back.
    pub patience: Duration,
}

impl Default for ReconnectOptions {
    fn default() -> Self {
        Self {
            first_wait: Duration::from_millis(250),
            longest_wait: Duration::from_secs(10),
            patience: Duration::from_secs(10),
        }
    }
}

/// Where a [`Reconnecting`] is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    /// In a session. A connection that broke is noticed once it was silent for the idle timeout.
    Connected,
    /// The connection was lost; it is trying again.
    Trying {
        /// Since when.
        since: Instant,
        /// Why it was lost, or why the last attempt failed.
        why: String,
    },
    /// The server does not let this client in any more: it tries no longer.
    Refused {
        /// What the server said.
        why: String,
    },
}

/// A server's runtime that comes back when its connection is lost, until it is dropped: a
/// [`Remote`] again each time, with the same token or certificate.
///
/// - **Documents** its callers have open are opened again, with their unsaved edits and their undo
///   history: the server kept them ([`crate::ServerOptions::grace`]). One it did not keep has
///   another id when it is opened next: the old id is answered with `not_found`, never with
///   another document.
/// - **Subscriptions** go on: after a gap comes [`Change::Missed`], then where each thing watched is
///   now. One that names a document or a run that is gone ends after it.
/// - **Calls** that only read wait for the connection ([`ReconnectOptions::patience`]) and are made
///   again. One that changes something ([`Request::changes`]) is sent once at most: when no answer
///   came the error says that it may or may not have been made, and while there is no connection it
///   is refused at once.
pub struct Reconnecting {
    shared: Arc<Shared>,
}

/// Connects, as the client it is.
type Connect = Box<dyn Fn() -> ServerResult<Remote> + Send>;

struct Shared {
    options: ReconnectOptions,
    /// The same in every session: the server knows the client by it.
    key: String,
    state: Mutex<State>,
    changed: Condvar,
}

struct State {
    /// The session, while there is one.
    remote: Option<Arc<Remote>>,
    /// Which session it is, from 1.
    session: u64,
    link: Link,
    welcome: WebWelcome,
    /// The documents its callers have open, once per open.
    open: Vec<Open>,
    /// Documents closed while there was no session: the server is told first thing.
    closing: Vec<(Caller, String)>,
    subscriptions: Vec<Arc<Subscription>>,
    /// It was dropped.
    stopped: bool,
}

#[derive(Clone)]
struct Open {
    caller: Caller,
    kind: String,
    path: String,
    doc: String,
}

struct Subscription {
    caller: Caller,
    watch: Watched,
    sender: EventSender,
    /// How often it was taken up again: what an earlier session still had to tell is not told after
    /// what a later one did.
    turn: Mutex<u64>,
}

impl Subscription {
    fn turn(&self) -> MutexGuard<'_, u64> {
        self.turn.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Says that something was missed; the turn that begins.
    fn missed(&self) -> u64 {
        let mut turn = self.turn();
        *turn += 1;
        self.sender.send(Change::Missed { events: 0 });
        *turn
    }

    /// Tells `change`, unless another turn began; false when there is no more to tell.
    fn tell(&self, turn: u64, change: Change) -> bool {
        let now = self.turn();
        *now == turn && self.sender.send(change)
    }
}

/// Why an attempt did not give a session.
enum Failed {
    Refused(String),
    Again(String),
    Stopped,
}

impl Reconnecting {
    /// Connects with a token from an earlier pairing, now (an error when that fails) and again
    /// whenever the connection is lost.
    pub fn connect(remote: &RemoteOptions, token: &str, options: ReconnectOptions) -> ServerResult<Self> {
        let (remote, token) = (remote.clone(), token.to_string());
        Self::with(options, move || Remote::connect_within(&remote, &token, Some(ANSWERS)))
    }

    /// [`Self::connect`], as the computer `identity` names ([`Remote::connect_with_certificate`]).
    pub fn connect_with_certificate(
        remote: &RemoteOptions,
        identity: &ClientIdentity,
        options: ReconnectOptions,
    ) -> ServerResult<Self> {
        let (remote, identity) = (remote.clone(), identity.clone());
        Self::with(options, move || Remote::connect_with_certificate_within(&remote, &identity, Some(ANSWERS)))
    }

    /// Connects with `connect`, each time: for a client that has to look up where the server is, or
    /// its certificate's hash (a server that was started again has another certificate).
    pub fn with(
        options: ReconnectOptions,
        connect: impl Fn() -> ServerResult<Remote> + Send + 'static,
    ) -> ServerResult<Self> {
        let key = new_key()?;
        let remote = Arc::new(connect()?.with_key(&key));
        let state = State {
            remote: Some(remote.clone()),
            session: 1,
            link: Link::Connected,
            welcome: remote.welcome().clone(),
            open: Vec::new(),
            closing: Vec::new(),
            subscriptions: Vec::new(),
            stopped: false,
        };
        let shared = Arc::new(Shared { options, key, state: Mutex::new(state), changed: Condvar::new() });
        let kept = shared.clone();
        let connect: Connect = Box::new(connect);
        std::thread::Builder::new()
            .name("kitchen-reconnect".into())
            .spawn(move || kept.stay_connected(remote, connect))?;
        Ok(Self { shared })
    }

    /// Whether it is connected, trying, or refused. Asks nobody.
    pub fn link(&self) -> Link {
        self.shared.state().link.clone()
    }

    /// Waits until [`Self::link`] is another than `seen`, at most `timeout`; what it is then.
    pub fn link_after(&self, seen: &Link, timeout: Duration) -> Link {
        let state = self.shared.state();
        let same = |state: &mut State| state.link == *seen;
        let waited = self.shared.changed.wait_timeout_while(state, timeout, same);
        waited.unwrap_or_else(|e| e.into_inner()).0.link.clone()
    }

    /// What the server said when it let the last session in ([`Remote::welcome`]).
    pub fn welcome(&self) -> WebWelcome {
        self.shared.state().welcome.clone()
    }
}

impl Drop for Reconnecting {
    fn drop(&mut self) {
        let (remote, subscriptions) = {
            let mut state = self.shared.state();
            state.stopped = true;
            (state.remote.take(), std::mem::take(&mut state.subscriptions))
        };
        self.shared.changed.notify_all();
        drop(subscriptions);
        // The thread that waits for the session's end hears of it, and lets the session go
        if let Some(remote) = remote {
            remote.leave();
        }
    }
}

fn refused(why: &str) -> RuntimeError {
    RuntimeError::Forbidden(format!("the server does not let this client in any more: {why}"))
}

/// What a call that changes something gives when no answer came: `sent`, whether it went out.
fn unanswered(sent: bool, why: &str) -> RuntimeError {
    RuntimeError::Io(if sent {
        format!("no answer came ({why}): the change may or may not have been made; look before making it again")
    } else {
        format!("not connected to the server ({why}): nothing was changed")
    })
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The session and its number, waiting for one until `until` (a call that changes something
    /// does not wait: `None`).
    fn session(&self, until: Option<Instant>, cancel: &Cancel) -> Reply<(Arc<Remote>, u64)> {
        let mut state = self.state();
        loop {
            if let Some(remote) = &state.remote {
                return Ok((remote.clone(), state.session));
            }
            let why = match &state.link {
                Link::Refused { why } => return Err(refused(why)),
                Link::Trying { why, .. } => why.clone(),
                Link::Connected => String::new(),
            };
            let Some(until) = until else { return Err(unanswered(false, &why)) };
            if cancel.is_cancelled() {
                return Err(cancelled());
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return Err(RuntimeError::Io(format!("not connected to the server: {why}")));
            }
            // In short turns, to see `cancel`
            let turn = left.min(Duration::from_millis(50));
            state = self.changed.wait_timeout(state, turn).unwrap_or_else(|e| e.into_inner()).0;
        }
    }

    /// Notes something `session` answered, unless another came after it: false then, and what was
    /// answered is asked again.
    fn note(&self, session: u64, note: impl FnOnce(&mut State)) -> bool {
        let mut state = self.state();
        let same = state.session == session && state.remote.is_some();
        if same {
            note(&mut state);
        }
        same
    }

    /// `session` is gone: calls wait from now on.
    fn lost(&self, session: u64, why: &str) {
        let gone = {
            let mut state = self.state();
            if state.session != session || state.stopped {
                return;
            }
            let gone = state.remote.take();
            if gone.is_some() {
                state.link = Link::Trying { since: Instant::now(), why: why.into() };
            }
            gone
        };
        drop(gone);
        self.changed.notify_all();
    }

    /// The thread: from the first session to the last. It holds the session it waits for, so a
    /// session is let go here and not on a caller's thread.
    fn stay_connected(self: Arc<Self>, mut remote: Arc<Remote>, connect: Connect) {
        let mut session = 1;
        loop {
            let why = remote.ended();
            self.lost(session, &why);
            let mut wait = self.options.first_wait;
            (remote, session) = loop {
                match self.attempt(&connect) {
                    Ok(next) => break next,
                    Err(Failed::Stopped) => return,
                    Err(Failed::Refused(why)) => return self.refuse(why),
                    Err(Failed::Again(why)) => {
                        if !self.pause(wait, why) {
                            return;
                        }
                        wait = (wait * 2).min(self.options.longest_wait);
                    }
                }
            };
        }
    }

    /// Waits before the next attempt; false when there is none, for nobody holds this any more.
    fn pause(&self, wait: Duration, failed: String) -> bool {
        let mut state = self.state();
        if let Link::Trying { why, .. } = &mut state.link {
            *why = failed;
        }
        self.changed.notify_all();
        let going = |state: &mut State| !state.stopped;
        let waited = self.changed.wait_timeout_while(state, wait, going);
        !waited.unwrap_or_else(|e| e.into_inner()).0.stopped
    }

    fn refuse(&self, why: String) {
        let subscriptions = {
            let mut state = self.state();
            state.link = Link::Refused { why };
            state.open.clear();
            state.closing.clear();
            std::mem::take(&mut state.subscriptions)
        };
        drop(subscriptions);
        self.changed.notify_all();
    }

    /// A new session, with everything as its callers had it.
    fn attempt(self: &Arc<Self>, connect: &Connect) -> Result<(Arc<Remote>, u64), Failed> {
        if self.state().stopped {
            return Err(Failed::Stopped);
        }
        let remote = match connect() {
            Ok(remote) => Arc::new(remote.with_key(&self.key)),
            Err(ServerError::Refused(why)) => return Err(Failed::Refused(why)),
            Err(e) => return Err(Failed::Again(e.to_string())),
        };
        self.close_closed(&remote)?;
        self.open_again(&remote)?;
        self.subscribe_again(&remote)?;
        loop {
            // Documents closed while the others were opened again
            self.close_closed(&remote)?;
            let mut state = self.state();
            if state.stopped {
                return Err(Failed::Stopped);
            }
            if !state.closing.is_empty() {
                continue;
            }
            state.session += 1;
            state.remote = Some(remote.clone());
            state.link = Link::Connected;
            state.welcome = remote.welcome().clone();
            let session = state.session;
            drop(state);
            self.changed.notify_all();
            return Ok((remote, session));
        }
    }

    /// Closes on the server what was closed without it.
    fn close_closed(&self, remote: &Remote) -> Result<(), Failed> {
        let closing = std::mem::take(&mut self.state().closing);
        for (at, (caller, doc)) in closing.iter().enumerate() {
            let closed = remote.close_doc(caller, doc);
            if let Err(RuntimeError::Io(why)) = closed
                && remote.is_gone()
            {
                self.state().closing.extend_from_slice(&closing[at..]);
                return Err(Failed::Again(why));
            }
        }
        Ok(())
    }

    /// Opens again what its callers have open. What the server did not keep is forgotten here: its
    /// callers learn it from the server (`not_found`) and open it again.
    fn open_again(&self, remote: &Remote) -> Result<(), Failed> {
        let open = self.state().open.clone();
        let mut gone: Vec<&str> = Vec::new();
        for Open { caller, kind, path, doc } in &open {
            match remote.open_doc(caller, kind, path) {
                Ok(now) if now.info.doc == *doc => {}
                Ok(another) => {
                    let _ = remote.close_doc(caller, &another.info.doc);
                    gone.push(doc);
                }
                Err(RuntimeError::Io(why)) if remote.is_gone() => return Err(Failed::Again(why)),
                Err(_) => gone.push(doc),
            }
        }
        self.state().open.retain(|o| !gone.contains(&o.doc.as_str()));
        Ok(())
    }

    /// Takes its subscriptions up again: a word that something was missed, then the first events.
    fn subscribe_again(self: &Arc<Self>, remote: &Remote) -> Result<(), Failed> {
        let subscriptions = self.state().subscriptions.clone();
        for subscription in subscriptions {
            if subscription.sender.is_unwatched() {
                self.forget(&subscription);
                continue;
            }
            match remote.subscribe(&subscription.caller, subscription.watch.clone()) {
                Ok(events) => {
                    let turn = subscription.missed();
                    self.follow(remote, subscription, turn, events);
                }
                Err(RuntimeError::Io(why)) if remote.is_gone() => return Err(Failed::Again(why)),
                Err(_) => {
                    subscription.missed();
                    self.forget(&subscription);
                }
            }
        }
        Ok(())
    }

    /// Hands a session's events on to the subscriber, on the session's threads.
    fn follow(self: &Arc<Self>, remote: &Remote, subscription: Arc<Subscription>, turn: u64, mut events: Events) {
        let (shared, connection) = (self.clone(), remote.connection().clone());
        remote.spawn(async move {
            loop {
                let event = tokio::select! {
                    event = events.next() => event,
                    () = subscription.sender.unwatched() => break,
                };
                match event {
                    Some(event) => {
                        if !subscription.tell(turn, event.change) {
                            break;
                        }
                    }
                    None => {
                        // Lost with its session: taken up again in the next
                        if is_gone(&connection).await {
                            return;
                        }
                        break;
                    }
                }
            }
            if *subscription.turn() == turn {
                shared.forget(&subscription);
            }
        });
    }

    fn forget(&self, subscription: &Arc<Subscription>) {
        self.state().subscriptions.retain(|s| !Arc::ptr_eq(s, subscription));
    }

    /// Where to close `doc` for `caller`: a session, or none, and then the next one is told.
    fn session_to_close_in(&self, caller: &Caller, doc: &str) -> Reply<Option<(Arc<Remote>, u64)>> {
        let mut state = self.state();
        if let Link::Refused { why } = &state.link {
            return Err(refused(why));
        }
        match &state.remote {
            Some(remote) => Ok(Some((remote.clone(), state.session))),
            None => {
                state.closing.push((caller.clone(), doc.into()));
                Ok(None)
            }
        }
    }

    /// Closes `doc` for `caller`, once: a close that no answer came to is made again, since the
    /// server takes it for what this client has open and for nothing else.
    fn close(&self, caller: &Caller, doc: &str, cancel: &Cancel) -> Reply<Answer> {
        {
            let mut state = self.state();
            if let Some(at) = state.open.iter().position(|o| o.doc == doc && o.caller == *caller) {
                state.open.swap_remove(at);
            }
        }
        let mut again = false;
        loop {
            let Some((remote, session)) = self.session_to_close_in(caller, doc)? else { return Ok(Answer::Done) };
            match remote.attempt(caller, Request::DocClose { doc: doc.into() }, cancel) {
                Outcome::Answered(Err(RuntimeError::NotFound(_))) if again => return Ok(Answer::Done),
                Outcome::Answered(answer) => return answer,
                Outcome::Cancelled => return Err(cancelled()),
                Outcome::Unanswered { why, .. } => {
                    if !remote.is_gone() {
                        return Err(RuntimeError::Io(why));
                    }
                    self.lost(session, &why);
                    again = true;
                }
            }
        }
    }
}

impl Runtime for Reconnecting {
    fn call(&self, caller: &Caller, request: Request) -> Reply<Answer> {
        self.call_cancellable(caller, request, &Cancel::default())
    }

    fn call_cancellable(&self, caller: &Caller, request: Request, cancel: &Cancel) -> Reply<Answer> {
        match &request {
            Request::Subscribe { .. } => {
                return Err(RuntimeError::Unsupported("a subscription has many answers: Runtime::subscribe".into()));
            }
            Request::DocClose { doc } => return self.shared.close(caller, doc, cancel),
            _ => {}
        }
        let changes = request.changes();
        let until = (!changes).then(|| Instant::now() + self.shared.options.patience);
        loop {
            let (remote, session) = self.shared.session(until, cancel)?;
            let answer = match remote.attempt(caller, request.clone(), cancel) {
                Outcome::Answered(answer) => answer,
                Outcome::Cancelled => return Err(cancelled()),
                Outcome::Unanswered { sent, why } => {
                    let gone = remote.is_gone();
                    if gone {
                        self.shared.lost(session, &why);
                    }
                    match (changes, gone) {
                        (true, _) => return Err(unanswered(sent, &why)),
                        (false, false) => return Err(RuntimeError::Io(why)),
                        (false, true) => continue,
                    }
                }
            };
            if let (Request::DocOpen { kind, path }, Ok(Answer::Doc { state: opened })) = (&request, &answer) {
                let open = Open {
                    caller: caller.clone(),
                    kind: kind.clone(),
                    path: path.clone(),
                    doc: opened.info.doc.clone(),
                };
                if !self.shared.note(session, |state| state.open.push(open)) {
                    continue;
                }
            }
            return answer;
        }
    }

    /// The events go on over a lost connection, with a [`Change::Missed`] in between.
    fn subscribe(&self, caller: &Caller, watch: Watched) -> Reply<Events> {
        let until = Some(Instant::now() + self.shared.options.patience);
        loop {
            let (remote, session) = self.shared.session(until, &Cancel::default())?;
            let events = match remote.subscribe(caller, watch.clone()) {
                Ok(events) => events,
                Err(RuntimeError::Io(why)) if remote.is_gone() => {
                    self.shared.lost(session, &why);
                    continue;
                }
                Err(e) => return Err(e),
            };
            let (sender, told) = Events::channel(EVENTS_WAITING);
            let subscription =
                Arc::new(Subscription { caller: caller.clone(), watch: watch.clone(), sender, turn: Mutex::new(0) });
            if self.shared.note(session, |state| state.subscriptions.push(subscription.clone())) {
                self.shared.follow(&remote, subscription, 0, events);
                return Ok(told);
            }
        }
    }
}
