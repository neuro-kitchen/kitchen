use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use kitchen_client::{DocInfo, DocState};
use serde_json::Value;

use super::*;

/// A server the tests start, stop and ask what it was told.
#[derive(Default)]
struct Server {
    down: AtomicBool,
    refuses: AtomicBool,
    /// Calls get no answer: they are lost with the connection.
    mute: AtomicBool,
    /// Counts up at a start: documents of before are gone.
    started: AtomicU64,
    told: Mutex<Vec<String>>,
    watchers: Mutex<Vec<EventSender>>,
    sessions: Mutex<Vec<Arc<Fake>>>,
}

impl Server {
    fn told(&self) -> Vec<String> {
        lock(&self.told).clone()
    }

    fn cut(&self) {
        for session in lock(&self.sessions).drain(..) {
            session.over.cancel();
        }
        lock(&self.watchers).clear();
    }

    fn session(self: &Arc<Self>, keeps: bool) -> Arc<Fake> {
        let session = Arc::new(Fake { server: self.clone(), over: Cancel::default(), keeps });
        lock(&self.sessions).push(session.clone());
        session
    }

    fn doc(&self, path: &str) -> String {
        format!("{path}#{}", self.started.load(Ordering::SeqCst))
    }
}

struct Fake {
    server: Arc<Server>,
    over: Cancel,
    keeps: bool,
}

fn state(doc: &str) -> Reply<Answer> {
    Ok(Answer::Doc { state: DocState { info: info(doc), body: Value::Null } })
}

fn info(doc: &str) -> DocInfo {
    DocInfo {
        doc: doc.into(),
        kind: "notes".into(),
        path: doc.into(),
        revision: 0,
        unsaved: false,
        can_undo: false,
        can_redo: false,
    }
}

impl Session for Fake {
    async fn attempt(&self, _: &Caller, request: Request, _: &Cancel) -> Outcome {
        if self.is_gone() {
            return Outcome::Unanswered { sent: false, why: "cut".into() };
        }
        let (told, answer) = match &request {
            Request::DocOpen { path, .. } => (format!("open {path}"), state(&self.server.doc(path))),
            Request::DocGet { doc } => (format!("get {doc}"), state(doc)),
            Request::DocClose { doc } => (format!("close {doc}"), Ok(Answer::Done)),
            Request::DocSave { doc } => (format!("save {doc}"), state(doc)),
            _ => ("docs".into(), Ok(Answer::Docs { docs: Vec::new() })),
        };
        lock(&self.server.told).push(told);
        if self.server.mute.load(Ordering::SeqCst) {
            self.over.cancelled().await;
            return Outcome::Unanswered { sent: true, why: "cut".into() };
        }
        Outcome::Answered(answer)
    }

    async fn subscribe(&self, _: &Caller, watch: Watched) -> Reply<Events> {
        lock(&self.server.told).push(format!("subscribe {}", watch.docs.join(",")));
        let (sender, events) = Events::channel(EVENTS_WAITING);
        sender.send(changed("first"));
        lock(&self.server.watchers).push(sender);
        Ok(events)
    }

    async fn ended(&self) -> String {
        self.over.cancelled().await;
        "cut".into()
    }

    fn is_gone(&self) -> bool {
        self.over.is_cancelled()
    }

    fn close(&self) {
        self.over.cancel();
    }

    fn keeps_open(&self) -> bool {
        self.keeps
    }
}

fn changed(doc: &str) -> Change {
    Change::Doc { info: info(doc), by: me(), edits: Vec::new(), made: Vec::new(), closed: false }
}

struct Here {
    server: Arc<Server>,
    keeps: bool,
}

impl Dial for Here {
    type Session = Fake;

    async fn dial(&self) -> Result<Arc<Fake>, Failed> {
        if self.server.refuses.load(Ordering::SeqCst) {
            return Err(Failed::Refused("revoked".into()));
        }
        if self.server.down.load(Ordering::SeqCst) {
            return Err(Failed::Again("nobody answers".into()));
        }
        Ok(self.server.session(self.keeps))
    }

    async fn sleep(&self, time: Duration) {
        tokio::time::sleep(time).await;
    }

    fn spawn(&self, task: impl Future<Output = ()> + 'static) {
        tokio::task::spawn_local(task);
    }
}

fn me() -> Caller {
    Caller::new("ana", "page")
}

fn open(path: &str) -> Request {
    Request::DocOpen { kind: "notes".into(), path: path.into() }
}

fn link(server: &Arc<Server>, keeps: bool) -> Returning<Here> {
    let session = server.session(keeps);
    Returning::begin(Here { server: server.clone(), keeps }, session, ReconnectOptions::default())
}

/// Runs `test` on a clock that goes on by itself whenever every task waits.
fn run(test: impl Future<Output = ()>) {
    let rt = tokio::runtime::Builder::new_current_thread().enable_time().start_paused(true).build().unwrap();
    tokio::task::LocalSet::new().block_on(&rt, test);
}

/// Waits until a session after the one just cut is there (it can come at once).
async fn back(link: &Returning<Here>) {
    while link.last().is_gone() || link.link() != Link::Connected {
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
}

async fn until(link: &Returning<Here>, wanted: impl Fn(&Link) -> bool) {
    let mut now = link.link();
    while !wanted(&now) {
        now = link.link_after(&now).await;
    }
}

#[test]
fn a_lost_connection_opens_and_subscribes_again() {
    run(async {
        let server = Arc::new(Server::default());
        let link = link(&server, false);
        link.call(&me(), open("a"), &Cancel::default()).await.unwrap();
        let mut events =
            link.subscribe(&me(), Watched { docs: vec!["a#0".into()], ..Default::default() }).await.unwrap();
        assert_eq!(events.next().await.unwrap().change, changed("first"));
        server.cut();
        back(&link).await;
        assert_eq!(server.told(), ["open a", "subscribe a#0", "open a", "subscribe a#0"]);
        assert_eq!(events.next().await.unwrap().change, Change::Missed { events: 0 });
        assert_eq!(events.next().await.unwrap().change, changed("first"));
    });
}

#[test]
fn what_a_server_keeps_open_is_looked_for_not_opened_twice() {
    run(async {
        let server = Arc::new(Server::default());
        let link = link(&server, true);
        link.call(&me(), open("a"), &Cancel::default()).await.unwrap();
        server.cut();
        back(&link).await;
        assert_eq!(server.told(), ["open a", "get a#0"]);
    });
}

#[test]
fn a_document_a_new_server_does_not_have_is_let_go() {
    run(async {
        let server = Arc::new(Server::default());
        let link = link(&server, false);
        link.call(&me(), open("a"), &Cancel::default()).await.unwrap();
        server.started.store(1, Ordering::SeqCst);
        for _ in 0..2 {
            server.cut();
            back(&link).await;
        }
        // Another document under the same path: closed again, and not opened the next time
        assert_eq!(server.told(), ["open a", "open a", "close a#1"]);
    });
}

#[test]
fn a_change_is_never_sent_twice_and_a_read_waits() {
    run(async {
        let server = Arc::new(Server::default());
        let link = link(&server, false);
        server.mute.store(true, Ordering::SeqCst);
        server.down.store(true, Ordering::SeqCst);
        let cancel = Cancel::default();
        let caller = me();
        let save = link.call(&caller, Request::DocSave { doc: "a#0".into() }, &cancel);
        let read = link.call(&caller, Request::Docs, &cancel);
        let cut = async {
            tokio::time::sleep(Duration::from_millis(5)).await;
            server.cut();
            tokio::time::sleep(Duration::from_millis(5)).await;
            // Not connected: nothing goes out
            let undo = Request::DocUndo { doc: "a#0".into(), redo: false };
            let refused = link.call(&me(), undo, &cancel).await.unwrap_err().to_string();
            assert!(refused.contains("nothing was changed"), "{refused}");
            server.mute.store(false, Ordering::SeqCst);
            server.down.store(false, Ordering::SeqCst);
        };
        let (save, (read, ())) = futures_util::future::join(save, futures_util::future::join(read, cut)).await;
        let why = save.unwrap_err().to_string();
        assert!(why.contains("may or may not"), "{why}");
        assert_eq!(read.unwrap(), Answer::Docs { docs: Vec::new() });
        assert_eq!(server.told(), ["save a#0", "docs", "docs"]);
    });
}

#[test]
fn a_read_waits_only_so_long() {
    run(async {
        let server = Arc::new(Server::default());
        let link = link(&server, false);
        server.down.store(true, Ordering::SeqCst);
        server.cut();
        until(&link, |l| matches!(l, Link::Trying { .. })).await;
        let start = tokio::time::Instant::now();
        let why = link.call(&me(), Request::Docs, &Cancel::default()).await.unwrap_err().to_string();
        assert!(why.contains("not connected"), "{why}");
        assert_eq!(start.elapsed().as_secs(), 10);
    });
}

#[test]
fn a_document_closed_without_a_connection_is_closed_by_the_next() {
    run(async {
        let server = Arc::new(Server::default());
        let link = link(&server, false);
        link.call(&me(), open("a"), &Cancel::default()).await.unwrap();
        server.down.store(true, Ordering::SeqCst);
        server.cut();
        until(&link, |l| matches!(l, Link::Trying { .. })).await;
        link.call(&me(), Request::DocClose { doc: "a#0".into() }, &Cancel::default()).await.unwrap();
        server.down.store(false, Ordering::SeqCst);
        until(&link, |l| *l == Link::Connected).await;
        assert_eq!(server.told(), ["open a", "close a#0"]);
    });
}

#[test]
fn a_refused_client_stops_and_a_dropped_one_leaves() {
    run(async {
        let server = Arc::new(Server::default());
        let refused = link(&server, false);
        let mut events = refused.subscribe(&me(), Watched::default()).await.unwrap();
        events.next().await.unwrap();
        server.refuses.store(true, Ordering::SeqCst);
        server.cut();
        until(&refused, |l| matches!(l, Link::Refused { .. })).await;
        assert!(events.next().await.is_none());
        let why = refused.call(&me(), Request::Docs, &Cancel::default()).await.unwrap_err();
        assert!(matches!(why, RuntimeError::Forbidden(_)), "{why}");
        server.refuses.store(false, Ordering::SeqCst);
        let dropped = link(&server, false);
        let session = dropped.last();
        drop(dropped);
        tokio::time::sleep(Duration::from_secs(60)).await;
        assert!(session.is_gone());
        assert!(lock(&server.sessions).len() == 1, "nobody connected again");
    });
}
