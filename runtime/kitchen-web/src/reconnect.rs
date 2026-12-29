//! The rules by which a page's connection comes back when it is lost: those of kitchen-server's
//! `Reconnecting` ([standard §6.5, §6.6](../../../standard/spec/06-runtime-api.md)), for a page,
//! whose main thread never waits. Plain Rust over what a session and a page can do ([`Session`],
//! [`Dial`]), so they are tested without a browser; `returning` gives them the page's.
//!
//! One task waits for the session to end, connects again, opens again what its callers had open,
//! takes their subscriptions up again, and only then lets calls through. A session is told from the
//! one before by its number: what a call learned on a session that is gone is not noted as true of
//! the next.

use std::future::Future;
use std::pin::pin;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use futures_util::future::{Either, select};
use kitchen_client::{
    Answer, Caller, Cancel, Change, EVENTS_WAITING, EventSender, Events, Reply, Request, RuntimeError, Watched,
};

use crate::lock;

/// How long after a call ended without its answer a session may still turn out to be gone.
const SETTLES: Duration = Duration::from_millis(500);

/// How a page tries to come back.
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

/// Where a page's connection is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Link {
    /// In a session.
    Connected,
    /// The connection was lost; it is trying again.
    Trying {
        /// Why it was lost, or why the last attempt failed.
        why: String,
    },
    /// The server does not let this page in any more: it tries no longer.
    Refused {
        /// What the server said.
        why: String,
    },
}

/// How a call ended.
pub(crate) enum Outcome {
    Answered(Reply<Answer>),
    /// Its caller took it back.
    Cancelled,
    /// No answer came. `sent`: the request went out, so what it asks for may have been done.
    Unanswered {
        sent: bool,
        why: String,
    },
}

/// One session with a server. It says this client's key with the calls the server reads it from.
pub(crate) trait Session: Send + Sync + 'static {
    fn attempt(&self, caller: &Caller, request: Request, cancel: &Cancel) -> impl Future<Output = Outcome>;
    fn subscribe(&self, caller: &Caller, watch: Watched) -> impl Future<Output = Reply<Events>>;
    /// Waits until the session is gone; why.
    fn ended(&self) -> impl Future<Output = String>;
    fn is_gone(&self) -> bool;
    /// Leaves it: the server closes what was opened in it.
    fn close(&self);
    /// Whether what is opened stays open on the server although the connection is lost (requests
    /// with no session to end): looked for again then, not opened a second time.
    fn keeps_open(&self) -> bool;
}

/// Why an attempt did not give a session.
pub(crate) enum Failed {
    Refused(String),
    Again(String),
    Stopped,
}

/// Where the client is: how it connects, waits and runs a task.
pub(crate) trait Dial: Send + Sync + 'static {
    type Session: Session;
    fn dial(&self) -> impl Future<Output = Result<Arc<Self::Session>, Failed>>;
    fn sleep(&self, time: Duration) -> impl Future<Output = ()>;
    fn spawn(&self, task: impl Future<Output = ()> + 'static);
}

/// A session that comes back, until it is dropped.
pub(crate) struct Returning<D: Dial> {
    shared: Arc<Shared<D>>,
}

struct Shared<D: Dial> {
    dial: D,
    options: ReconnectOptions,
    state: Mutex<State<D::Session>>,
    /// It was dropped.
    stopped: Cancel,
}

struct State<S> {
    /// The session, while there is one.
    session: Option<Arc<S>>,
    /// The last one there was.
    last: Arc<S>,
    /// Which session it is, from 1.
    number: u64,
    link: Link,
    /// The documents its callers have open, once per open.
    open: Vec<Open>,
    /// Documents closed while there was no session: the server is told first thing.
    closing: Vec<(Caller, String)>,
    subscriptions: Vec<Arc<Subscription>>,
    /// Cancelled, and replaced, at every change of `link`.
    changed: Cancel,
}

/// What [`Shared::there`] finds.
enum There<S> {
    /// The session and its number.
    Session(Arc<S>, u64),
    /// None now: why, and what is cancelled when that changes.
    NotNow(String, Cancel),
}

impl<S> State<S> {
    fn now(&mut self, link: Link) {
        self.link = link;
        std::mem::take(&mut self.changed).cancel();
    }
}

#[derive(Clone)]
struct Open {
    caller: Caller,
    kind: String,
    path: String,
    doc: String,
    /// Opened where the server keeps it open ([`Session::keeps_open`]).
    kept: bool,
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
    /// Says that something was missed; the turn that begins.
    fn missed(&self) -> u64 {
        let mut turn = lock(&self.turn);
        *turn += 1;
        self.sender.send(Change::Missed { events: 0 });
        *turn
    }

    /// Tells `change`, unless another turn began; false when there is no more to tell.
    fn tell(&self, turn: u64, change: Change) -> bool {
        let now = lock(&self.turn);
        *now == turn && self.sender.send(change)
    }
}

fn refused(why: &str) -> RuntimeError {
    RuntimeError::Forbidden(format!("the server does not let this client in any more: {why}"))
}

fn cancelled() -> RuntimeError {
    RuntimeError::Io("the call was cancelled".into())
}

/// What a call that changes something gives when no answer came: `sent`, whether it went out.
fn unanswered(sent: bool, why: &str) -> RuntimeError {
    RuntimeError::Io(if sent {
        format!("no answer came ({why}): the change may or may not have been made; look before making it again")
    } else {
        format!("not connected to the server ({why}): nothing was changed")
    })
}

impl<D: Dial> Returning<D> {
    /// Goes on from `session`: `dial` gives the next one whenever the connection is lost.
    pub(crate) fn begin(dial: D, session: Arc<D::Session>, options: ReconnectOptions) -> Self {
        let state = State {
            session: Some(session.clone()),
            last: session.clone(),
            number: 1,
            link: Link::Connected,
            open: Vec::new(),
            closing: Vec::new(),
            subscriptions: Vec::new(),
            changed: Cancel::default(),
        };
        let shared = Arc::new(Shared { dial, options, state: Mutex::new(state), stopped: Cancel::default() });
        shared.dial.spawn(shared.clone().stay_connected(session));
        Self { shared }
    }

    /// The session there is, or the last there was.
    pub(crate) fn last(&self) -> Arc<D::Session> {
        self.shared.state().last.clone()
    }

    pub(crate) fn link(&self) -> Link {
        self.shared.state().link.clone()
    }

    /// Waits until [`Self::link`] is another than `seen`; what it is then.
    pub(crate) async fn link_after(&self, seen: &Link) -> Link {
        loop {
            let changed = {
                let state = self.shared.state();
                if state.link != *seen {
                    return state.link.clone();
                }
                state.changed.clone()
            };
            changed.cancelled().await;
        }
    }

    pub(crate) async fn call(&self, caller: &Caller, request: Request, cancel: &Cancel) -> Reply<Answer> {
        match &request {
            Request::Subscribe { .. } => {
                return Err(RuntimeError::Unsupported("a subscription has many answers: subscribe_async".into()));
            }
            Request::DocClose { doc } => return self.shared.close(caller, doc, cancel).await,
            _ => {}
        }
        let changes = request.changes();
        loop {
            let (session, number) = self.shared.session(!changes, cancel).await?;
            let answer = match session.attempt(caller, request.clone(), cancel).await {
                Outcome::Answered(answer) => answer,
                Outcome::Cancelled => return Err(cancelled()),
                Outcome::Unanswered { sent, why } => {
                    let gone = self.shared.is_gone(&session).await;
                    if gone {
                        self.shared.lost(number, &why);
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
                    kept: session.keeps_open(),
                };
                if !self.shared.note(number, |state| state.open.push(open)) {
                    continue;
                }
            }
            return answer;
        }
    }

    /// The events go on over a lost connection, with a [`Change::Missed`] in between.
    pub(crate) async fn subscribe(&self, caller: &Caller, watch: Watched) -> Reply<Events> {
        loop {
            let (session, number) = self.shared.session(true, &Cancel::default()).await?;
            let events = match session.subscribe(caller, watch.clone()).await {
                Ok(events) => events,
                Err(RuntimeError::Io(why)) if self.shared.is_gone(&session).await => {
                    self.shared.lost(number, &why);
                    continue;
                }
                Err(e) => return Err(e),
            };
            let (sender, told) = Events::channel(EVENTS_WAITING);
            let subscription =
                Arc::new(Subscription { caller: caller.clone(), watch: watch.clone(), sender, turn: Mutex::new(0) });
            if self.shared.note(number, |state| state.subscriptions.push(subscription.clone())) {
                self.shared.dial.spawn(self.shared.clone().follow(session, subscription, 0, events));
                return Ok(told);
            }
        }
    }
}

impl<D: Dial> Drop for Returning<D> {
    fn drop(&mut self) {
        let session = {
            let mut state = self.shared.state();
            state.subscriptions.clear();
            state.session.take()
        };
        self.shared.stopped.cancel();
        if let Some(session) = session {
            session.close();
        }
    }
}

impl<D: Dial> Shared<D> {
    fn state(&self) -> MutexGuard<'_, State<D::Session>> {
        lock(&self.state)
    }

    /// The session and its number. `wait`: for one to come, for as long as calls are patient; a call
    /// that changes something does not wait.
    async fn session(&self, wait: bool, cancel: &Cancel) -> Reply<(Arc<D::Session>, u64)> {
        let (mut why, mut changed) = match self.there()? {
            There::Session(session, number) => return Ok((session, number)),
            There::NotNow(why, _) if !wait => return Err(unanswered(false, &why)),
            There::NotNow(why, changed) => (why, changed),
        };
        let mut patience = pin!(self.dial.sleep(self.options.patience));
        loop {
            let there = pin!(changed.cancelled());
            let taken_back = pin!(cancel.cancelled());
            match select(select(there, taken_back), patience.as_mut()).await {
                Either::Left((Either::Left(_), _)) => {}
                Either::Left((Either::Right(_), _)) => return Err(cancelled()),
                Either::Right(_) => return Err(RuntimeError::Io(format!("not connected to the server: {why}"))),
            }
            (why, changed) = match self.there()? {
                There::Session(session, number) => return Ok((session, number)),
                There::NotNow(why, changed) => (why, changed),
            };
        }
    }

    /// The session, if there is one now.
    fn there(&self) -> Reply<There<D::Session>> {
        let state = self.state();
        if let Some(session) = &state.session {
            return Ok(There::Session(session.clone(), state.number));
        }
        match &state.link {
            Link::Refused { why } => Err(refused(why)),
            Link::Trying { why } => Ok(There::NotNow(why.clone(), state.changed.clone())),
            Link::Connected => Ok(There::NotNow("it was closed".into(), state.changed.clone())),
        }
    }

    /// Whether `session` is gone, or turns out to be within a moment.
    async fn is_gone(&self, session: &D::Session) -> bool {
        if session.is_gone() {
            return true;
        }
        let ended = pin!(session.ended());
        let settles = pin!(self.dial.sleep(SETTLES));
        matches!(select(ended, settles).await, Either::Left(_))
    }

    /// Notes something session `number` answered, unless another came after it: false then, and what
    /// was answered is asked again.
    fn note(&self, number: u64, note: impl FnOnce(&mut State<D::Session>)) -> bool {
        let mut state = self.state();
        let same = state.number == number && state.session.is_some();
        if same {
            note(&mut state);
        }
        same
    }

    /// Session `number` is gone: calls wait from now on.
    fn lost(&self, number: u64, why: &str) {
        let mut state = self.state();
        if state.number == number && state.session.take().is_some() {
            state.now(Link::Trying { why: why.into() });
        }
    }

    /// The task: from the first session to the last.
    async fn stay_connected(self: Arc<Self>, mut session: Arc<D::Session>) {
        let mut number = 1;
        loop {
            let why = {
                let ended = pin!(session.ended());
                let stopped = pin!(self.stopped.cancelled());
                // Stopped is looked at first: leaving also ends the session, which is no loss
                match select(stopped, ended).await {
                    Either::Left(_) => return,
                    Either::Right((why, _)) => why,
                }
            };
            self.lost(number, &why);
            session.close();
            let mut wait = self.options.first_wait;
            (session, number) = loop {
                match self.attempt().await {
                    Ok(next) => break next,
                    Err(Failed::Stopped) => return,
                    Err(Failed::Refused(why)) => return self.refuse(why),
                    Err(Failed::Again(why)) => {
                        self.state().now(Link::Trying { why });
                        let (slept, stopped) = (pin!(self.dial.sleep(wait)), pin!(self.stopped.cancelled()));
                        if let Either::Right(_) = select(slept, stopped).await {
                            return;
                        }
                        wait = (wait * 2).min(self.options.longest_wait);
                    }
                }
            };
        }
    }

    fn refuse(&self, why: String) {
        let mut state = self.state();
        state.open.clear();
        state.closing.clear();
        state.subscriptions.clear();
        state.now(Link::Refused { why });
    }

    /// A new session, with everything as its callers had it.
    async fn attempt(self: &Arc<Self>) -> Result<(Arc<D::Session>, u64), Failed> {
        let session = self.dial.dial().await?;
        let ready = self.as_it_was(&session).await;
        if ready.is_err() {
            session.close();
        }
        ready.map(|number| (session, number))
    }

    async fn as_it_was(self: &Arc<Self>, session: &Arc<D::Session>) -> Result<u64, Failed> {
        self.close_closed(session).await?;
        self.open_again(session).await?;
        self.subscribe_again(session).await?;
        loop {
            // Documents closed while the others were opened again
            self.close_closed(session).await?;
            let mut state = self.state();
            if self.stopped.is_cancelled() {
                return Err(Failed::Stopped);
            }
            if !state.closing.is_empty() {
                continue;
            }
            state.number += 1;
            state.session = Some(session.clone());
            state.last = session.clone();
            state.now(Link::Connected);
            return Ok(state.number);
        }
    }

    async fn close_on(&self, session: &D::Session, caller: &Caller, doc: &str) -> Outcome {
        session.attempt(caller, Request::DocClose { doc: doc.into() }, &Cancel::default()).await
    }

    /// Closes on the server what was closed without it.
    async fn close_closed(&self, session: &D::Session) -> Result<(), Failed> {
        let closing = std::mem::take(&mut self.state().closing);
        for (at, (caller, doc)) in closing.iter().enumerate() {
            if let Outcome::Unanswered { why, .. } = self.close_on(session, caller, doc).await
                && self.is_gone(session).await
            {
                self.state().closing.extend_from_slice(&closing[at..]);
                return Err(Failed::Again(why));
            }
        }
        Ok(())
    }

    /// Opens again what its callers have open. What the server did not keep is forgotten here: its
    /// callers learn it from the server (`not_found`) and open it again.
    async fn open_again(&self, session: &D::Session) -> Result<(), Failed> {
        let open = self.state().open.clone();
        let mut gone: Vec<String> = Vec::new();
        for Open { caller, kind, path, doc, kept } in open {
            let there = kept && session.keeps_open();
            let request = if there { Request::DocGet { doc: doc.clone() } } else { Request::DocOpen { kind, path } };
            match session.attempt(&caller, request, &Cancel::default()).await {
                Outcome::Answered(Ok(Answer::Doc { state })) if state.info.doc == doc => {}
                Outcome::Answered(Ok(Answer::Doc { state })) => {
                    let _ = self.close_on(session, &caller, &state.info.doc).await;
                    gone.push(doc);
                }
                Outcome::Unanswered { why, .. } if self.is_gone(session).await => return Err(Failed::Again(why)),
                _ => gone.push(doc),
            }
        }
        self.state().open.retain(|o| !gone.contains(&o.doc));
        Ok(())
    }

    /// Takes its subscriptions up again: a word that something was missed, then the first events.
    async fn subscribe_again(self: &Arc<Self>, session: &Arc<D::Session>) -> Result<(), Failed> {
        let subscriptions = self.state().subscriptions.clone();
        for subscription in subscriptions {
            if subscription.sender.is_unwatched() {
                self.forget(&subscription);
                continue;
            }
            match session.subscribe(&subscription.caller, subscription.watch.clone()).await {
                Ok(events) => {
                    let turn = subscription.missed();
                    self.dial.spawn(self.clone().follow(session.clone(), subscription, turn, events));
                }
                Err(RuntimeError::Io(why)) if self.is_gone(session).await => return Err(Failed::Again(why)),
                Err(_) => {
                    subscription.missed();
                    self.forget(&subscription);
                }
            }
        }
        Ok(())
    }

    /// Hands a session's events on to the subscriber.
    async fn follow(
        self: Arc<Self>,
        session: Arc<D::Session>,
        subscription: Arc<Subscription>,
        turn: u64,
        mut events: Events,
    ) {
        loop {
            let event = {
                let next = pin!(events.next());
                let unwatched = pin!(subscription.sender.unwatched());
                let stopped = pin!(self.stopped.cancelled());
                match select(next, select(unwatched, stopped)).await {
                    Either::Left((event, _)) => event,
                    Either::Right(_) => break,
                }
            };
            match event {
                Some(event) => {
                    if !subscription.tell(turn, event.change) {
                        break;
                    }
                }
                // Lost with its session: taken up again in the next
                None if self.is_gone(&session).await => return,
                None => break,
            }
        }
        let mine = *lock(&subscription.turn) == turn;
        if mine {
            self.forget(&subscription);
        }
    }

    fn forget(&self, subscription: &Arc<Subscription>) {
        self.state().subscriptions.retain(|s| !Arc::ptr_eq(s, subscription));
    }

    /// Where to close `doc` for `caller`: a session, or none, and then the next one is told.
    fn session_to_close_in(&self, caller: &Caller, doc: &str) -> Reply<Option<(Arc<D::Session>, u64)>> {
        let mut state = self.state();
        if let Link::Refused { why } = &state.link {
            return Err(refused(why));
        }
        if let Some(session) = &state.session {
            return Ok(Some((session.clone(), state.number)));
        }
        state.closing.push((caller.clone(), doc.into()));
        Ok(None)
    }

    /// Closes `doc` for `caller`, once: a close that no answer came to is made again, since the
    /// server takes it for what this client has open and for nothing else.
    async fn close(&self, caller: &Caller, doc: &str, cancel: &Cancel) -> Reply<Answer> {
        {
            let mut state = self.state();
            if let Some(at) = state.open.iter().position(|o| o.doc == doc && o.caller == *caller) {
                state.open.swap_remove(at);
            }
        }
        let mut again = false;
        loop {
            let Some((session, number)) = self.session_to_close_in(caller, doc)? else { return Ok(Answer::Done) };
            match session.attempt(caller, Request::DocClose { doc: doc.into() }, cancel).await {
                Outcome::Answered(Err(RuntimeError::NotFound(_))) if again => return Ok(Answer::Done),
                Outcome::Answered(answer) => return answer,
                Outcome::Cancelled => return Err(cancelled()),
                Outcome::Unanswered { why, .. } => {
                    if !self.is_gone(&session).await {
                        return Err(RuntimeError::Io(why));
                    }
                    self.lost(number, &why);
                    again = true;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests;
