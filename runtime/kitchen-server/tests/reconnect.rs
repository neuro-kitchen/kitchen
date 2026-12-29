//! A connection that is cut in the middle of the work, and one that is closed. The cut is a relay
//! between the client and the server that stops passing packets on: neither side is told.

use std::collections::HashMap;
use std::net::{SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use kitchen_client::{
    Answer, Caller, Cancel, Change, DocInfo, DocKind, DocState, Document, Events, Job, Kind, Local, Produced, Reach,
    Reply, Request, Runner, Runtime, RuntimeError, Watched,
};
use kitchen_contract::Catalog;
use kitchen_network::auth::Authority;
use kitchen_network::pair::Permission;
use kitchen_server::{Http, Link, ReconnectOptions, Reconnecting, Remote, RemoteOptions, Server, ServerOptions};
use serde_json::{Value, json};

/// When a silent connection is lost here.
const IDLE: Duration = Duration::from_secs(1);
/// How long a test waits for what must happen.
const PATIENCE: Duration = Duration::from_secs(15);
/// Longer than any test.
const LONG: Duration = Duration::from_secs(600);

// ---- The app: notes, a line each ----

struct Notes;

struct Page {
    path: PathBuf,
    saved: Vec<String>,
    now: Vec<String>,
    done: Vec<Vec<String>>,
    undone: Vec<Vec<String>>,
}

impl Kind for Notes {
    fn describe(&self) -> DocKind {
        DocKind { kind: "notes".into(), summary: "Notes".into(), edit: json!({}), body: json!({}) }
    }

    fn open(&self, path: &Path) -> Reply<Box<dyn Document>> {
        let text = std::fs::read_to_string(path).map_err(|e| RuntimeError::NotFound(e.to_string()))?;
        let saved: Vec<String> = text.lines().map(String::from).collect();
        let now = saved.clone();
        Ok(Box::new(Page { path: path.into(), saved, now, done: Vec::new(), undone: Vec::new() }))
    }
}

impl Document for Page {
    fn body(&self) -> Reply<Value> {
        Ok(json!(self.now))
    }

    fn apply(&mut self, _: &Caller, edits: &[Value]) -> Reply<Vec<Value>> {
        self.done.push(self.now.clone());
        self.undone.clear();
        self.now.extend(edits.iter().map(|e| e.as_str().unwrap_or_default().to_string()));
        Ok(vec![Value::Null; edits.len()])
    }

    fn undo(&mut self) -> bool {
        let Some(before) = self.done.pop() else { return false };
        self.undone.push(std::mem::replace(&mut self.now, before));
        true
    }

    fn redo(&mut self) -> bool {
        let Some(after) = self.undone.pop() else { return false };
        self.done.push(std::mem::replace(&mut self.now, after));
        true
    }

    fn history(&self) -> (bool, bool) {
        (!self.done.is_empty(), !self.undone.is_empty())
    }

    fn unsaved(&self) -> bool {
        self.now != self.saved
    }

    fn save(&mut self) -> Reply<()> {
        std::fs::write(&self.path, self.now.join("\n")).map_err(|e| RuntimeError::Io(e.to_string()))?;
        self.saved = self.now.clone();
        Ok(())
    }
}

/// Counts what it is asked, and answers once `hold` is let go.
#[derive(Default)]
struct App {
    poked: AtomicUsize,
    described: AtomicUsize,
    hold: AtomicBool,
}

impl App {
    fn count(&self, asked: &AtomicUsize) -> Value {
        let count = asked.fetch_add(1, Ordering::SeqCst) + 1;
        let end = Instant::now() + PATIENCE;
        while self.hold.load(Ordering::SeqCst) && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(2));
        }
        json!(count)
    }
}

impl Runner for App {
    fn run(&self, _: &Job, _: &Cancel, _: &mut dyn FnMut(usize, usize)) -> Result<Vec<Produced>, String> {
        Err("nothing runs here".into())
    }

    fn describe(&self, _: &Path) -> Result<Value, RuntimeError> {
        Ok(self.count(&self.described))
    }

    fn app_call(&self, _: &Path, _: &str, _: Value) -> Result<Value, RuntimeError> {
        Ok(self.count(&self.poked))
    }
}

// ---- The server, and the way to it ----

struct Served {
    app: Arc<App>,
    local: Arc<Local>,
    options: RemoteOptions,
    /// Dropped, the server stops.
    _running: tokio::sync::oneshot::Sender<()>,
}

/// A folder with two pages of notes, and who may come in: Ana and Ben.
fn folder(name: &str) -> (PathBuf, Arc<Authority>, [String; 2]) {
    let dir = std::env::temp_dir().join(format!("kitchen-server-reconnect-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for page in ["day.notes", "night.notes"] {
        std::fs::write(dir.join(page), "").unwrap();
    }
    let authority = Arc::new(Authority::open_or_create(&dir.join("authority")).unwrap());
    let tokens = ["ana", "ben"].map(|name| authority.enroll_token(name, Permission::Control).unwrap().1);
    (dir, authority, tokens)
}

fn serve(dir: &Path, authority: &Arc<Authority>, grace: Duration) -> Served {
    let app = Arc::new(App::default());
    let local = Local::new("notes", Catalog::new([]), dir, app.clone(), 1).unwrap();
    let local = Arc::new(local.with_kind(Arc::new(Notes)));
    let (authority, runtime) = (authority.clone(), local.clone());
    let (running, stopped) = tokio::sync::oneshot::channel::<()>();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        rt.block_on(async move {
            let options =
                ServerOptions { http: Http::Off, grace, idle_timeout: Some(IDLE), ..ServerOptions::loopback("notes") };
            let server = Server::bind(options, authority, runtime).unwrap();
            let certificate_sha256 = server.serve_info().certificate_sha256.clone();
            tx.send(RemoteOptions { url: server.url("127.0.0.1").unwrap(), certificate_sha256 }).unwrap();
            tokio::select! {
                () = server.run() => {}
                _ = stopped => {}
            }
        });
        rt.shutdown_background();
    });
    Served { app, local, options: rx.recv().unwrap(), _running: running }
}

impl Served {
    fn docs(&self) -> Vec<DocInfo> {
        self.local.documents().docs(Reach::Everything)
    }
}

/// Passes packets on between clients and a server, until it is cut.
struct Relay {
    cut: Arc<AtomicBool>,
    /// The server's, by this way.
    options: RemoteOptions,
}

impl Relay {
    fn to(server: &RemoteOptions) -> Self {
        let there = kitchen_server::remotes::addr_of(&server.url).unwrap();
        let front = Arc::new(UdpSocket::bind("127.0.0.1:0").unwrap());
        let here = front.local_addr().unwrap().to_string();
        let options = RemoteOptions { url: server.url.replace(&there, &here), ..server.clone() };
        let cut = Arc::new(AtomicBool::new(false));
        let is_cut = cut.clone();
        std::thread::spawn(move || {
            let mut clients: HashMap<SocketAddr, Arc<UdpSocket>> = HashMap::new();
            let mut packet = vec![0u8; 1 << 16];
            while let Ok((len, client)) = front.recv_from(&mut packet) {
                let back = clients.entry(client).or_insert_with(|| {
                    let back = Arc::new(UdpSocket::bind("127.0.0.1:0").unwrap());
                    back.connect(&there).unwrap();
                    let (from, to, is_cut) = (back.clone(), front.clone(), is_cut.clone());
                    std::thread::spawn(move || {
                        let mut packet = vec![0u8; 1 << 16];
                        while let Ok(len) = from.recv(&mut packet) {
                            if !is_cut.load(Ordering::SeqCst) {
                                let _ = to.send_to(&packet[..len], client);
                            }
                        }
                    });
                    back
                });
                if !is_cut.load(Ordering::SeqCst) {
                    let _ = back.send(&packet[..len]);
                }
            }
        });
        Self { cut, options }
    }

    fn cut(&self) {
        self.cut.store(true, Ordering::SeqCst);
    }

    fn mend(&self) {
        self.cut.store(false, Ordering::SeqCst);
    }

    /// Cuts the connection, and waits until `client` knows.
    fn cut_until_lost(&self, client: &Reconnecting) {
        self.cut();
        let link = client.link_after(&Link::Connected, PATIENCE);
        assert!(matches!(link, Link::Trying { .. }), "{link:?}");
    }
}

fn quick() -> ReconnectOptions {
    ReconnectOptions {
        first_wait: Duration::from_millis(50),
        longest_wait: Duration::from_millis(200),
        patience: PATIENCE,
    }
}

fn ana() -> Caller {
    Caller::new("ana", "app")
}

fn ben() -> Caller {
    Caller::new("ben", "agent")
}

fn lines(state: &DocState) -> Vec<String> {
    state.body.as_array().unwrap().iter().map(|l| l.as_str().unwrap().to_string()).collect()
}

fn watch(doc: &str) -> Watched {
    Watched { docs: vec![doc.into()], ..Default::default() }
}

/// The next change: (revision, who made it).
fn told(events: &Events) -> (u64, String) {
    match events.recv_timeout(PATIENCE).expect("an event").change {
        Change::Doc { info, by, .. } => (info.revision, by.by),
        other => panic!("{other:?}"),
    }
}

fn until(what: &str, there: impl Fn() -> bool) {
    let end = Instant::now() + PATIENCE;
    while !there() {
        assert!(Instant::now() < end, "{what}: never");
        std::thread::sleep(Duration::from_millis(5));
    }
}

// ---- The rules ----

#[test]
fn a_cut_connection_comes_back_to_the_same_document() {
    let (dir, authority, [ana_in, ben_in]) = folder("back");
    let served = serve(&dir, &authority, LONG);
    let relay = Relay::to(&served.options);
    let ana_at = Reconnecting::connect(&relay.options, &ana_in, quick()).unwrap();
    let ben_at = Remote::connect(&served.options, &ben_in).unwrap();
    assert_eq!((ana_at.link(), ana_at.welcome().peer_name.as_str()), (Link::Connected, "ana"));

    let doc = ana_at.open_doc(&ana(), "notes", "day.notes").unwrap().info.doc;
    ana_at.apply_edits(&ana(), &doc, vec![json!("one")], None).unwrap();
    let events = ana_at.subscribe(&ana(), watch(&doc)).unwrap();
    assert_eq!(told(&events), (1, "ana".into()));

    relay.cut_until_lost(&ana_at);
    ben_at.apply_edits(&ben(), &doc, vec![json!("two")], None).unwrap();
    let refused = ana_at.apply_edits(&ana(), &doc, vec![json!("three")], None);
    assert!(matches!(&refused, Err(RuntimeError::Io(why)) if why.contains("nothing was changed")), "{refused:?}");
    relay.mend();

    // The same document, with its unsaved edits; a call that reads waits for it
    let now = ana_at.get_doc(&ana(), &doc).unwrap();
    assert_eq!(ana_at.link(), Link::Connected);
    assert_eq!((now.info.revision, now.info.unsaved), (2, true));
    assert_eq!(lines(&now), ["one", "two"]);
    assert_eq!(served.docs().len(), 1);

    // The same subscription: something was missed, where the document is, then what comes
    assert_eq!(events.recv_timeout(PATIENCE).unwrap().change, Change::Missed { events: 0 });
    assert_eq!(told(&events), (2, "ben".into()));
    assert_eq!(lines(&ana_at.undo_doc(&ana(), &doc).unwrap()), ["one"]);
    assert_eq!(told(&events), (3, "ana".into()));
    assert!(lines(&ana_at.undo_doc(&ana(), &doc).unwrap()).is_empty(), "from before the cut");

    // It has it open once, not twice: with nothing unsaved it goes when Ana does
    drop(ana_at);
    until("the document goes with the client that leaves", || served.docs().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_lost_clients_documents_stay_for_the_grace_time() {
    let (dir, authority, [ana_in, _]) = folder("grace");
    let grace = Duration::from_millis(700);
    let served = serve(&dir, &authority, grace);
    let relay = Relay::to(&served.options);
    let remote = Remote::connect(&relay.options, &ana_in).unwrap();
    remote.open_doc(&ana(), "notes", "day.notes").unwrap();
    let edited = remote.open_doc(&ana(), "notes", "night.notes").unwrap().info.doc;
    remote.apply_edits(&ana(), &edited, vec![json!("one")], None).unwrap();

    let cut = Instant::now();
    relay.cut();
    until("the grace time ends", || served.docs().len() == 1);
    assert!(cut.elapsed() >= grace, "after {:?}", cut.elapsed());
    let left = served.docs();
    assert_eq!((left[0].doc.as_str(), left[0].unsaved), (edited.as_str(), true), "unsaved edits are kept");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_goodbye_closes_at_once_and_only_its_own() {
    let (dir, authority, [ana_in, _]) = folder("goodbye");
    let served = serve(&dir, &authority, LONG);
    // The same person through the same app, three times
    let [first, second, third] = [(); 3].map(|()| Remote::connect(&served.options, &ana_in).unwrap());
    let doc = first.open_doc(&ana(), "notes", "day.notes").unwrap().info.doc;
    first.open_doc(&ana(), "notes", "night.notes").unwrap();
    assert_eq!(second.open_doc(&ana(), "notes", "day.notes").unwrap().info.doc, doc);

    drop(first);
    until("what only the first had open is closed", || served.docs().len() == 1);
    assert_eq!(served.docs()[0].doc, doc, "the second still has it");
    third.close_doc(&ana(), &doc).unwrap();
    assert_eq!(second.get_doc(&ana(), &doc).unwrap().info.doc, doc, "the third did not open it");
    drop(second);
    until("the last one is gone", || served.docs().is_empty());
    assert!(matches!(third.close_doc(&ana(), &doc), Err(RuntimeError::NotFound(_))));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_change_lost_midway_is_not_made_twice() {
    let (dir, authority, [ana_in, _]) = folder("once");
    let served = serve(&dir, &authority, LONG);
    let relay = Relay::to(&served.options);
    let ana_at = Reconnecting::connect(&relay.options, &ana_in, quick()).unwrap();
    let app = &served.app;
    let poke = || ana_at.call(&ana(), Request::AppCall { method: "poke".into(), body: Value::Null });
    let describe = || ana_at.call(&ana(), Request::SourceDescribe { path: "day.notes".into() });
    app.hold.store(true, Ordering::SeqCst);
    std::thread::scope(|s| {
        let (poked, described) = (s.spawn(poke), s.spawn(describe));
        until("both began", || app.poked.load(Ordering::SeqCst) == 1 && app.described.load(Ordering::SeqCst) == 1);
        relay.cut_until_lost(&ana_at);
        app.hold.store(false, Ordering::SeqCst);
        relay.mend();
        let poked = poked.join().unwrap();
        assert!(matches!(&poked, Err(RuntimeError::Io(why)) if why.contains("may or may not")), "{poked:?}");
        assert_eq!(described.join().unwrap().unwrap(), Answer::Described { description: json!(2) }, "asked again");
    });
    assert_eq!(app.poked.load(Ordering::SeqCst), 1);
    assert_eq!(poke().unwrap(), Answer::AppAnswer { body: json!(2) }, "made when it is asked for again");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_server_started_again_does_not_know_the_old_ids() {
    let (dir, authority, [ana_in, _]) = folder("again");
    let served = serve(&dir, &authority, LONG);
    // Another certificate: the client looks up where the server is
    let place = Arc::new(Mutex::new(served.options.clone()));
    let (kept, token) = (place.clone(), ana_in.clone());
    let connect = move || Remote::connect(&kept.lock().unwrap().clone(), &token);
    let ana_at = Reconnecting::with(quick(), connect).unwrap();
    let doc = ana_at.open_doc(&ana(), "notes", "day.notes").unwrap().info.doc;
    let events = ana_at.subscribe(&ana(), watch(&doc)).unwrap();
    told(&events);

    let next = serve(&dir, &authority, LONG);
    *place.lock().unwrap() = next.options.clone();
    drop(served);

    // Not another document, nor the same one under another name: opened again, by who wants it
    let old = ana_at.get_doc(&ana(), &doc);
    assert!(matches!(old, Err(RuntimeError::NotFound(_))), "{old:?}");
    assert_eq!(events.recv_timeout(PATIENCE).unwrap().change, Change::Missed { events: 0 });
    assert!(events.recv_timeout(PATIENCE).is_none() && events.ended(), "what it watched is gone");
    until("nothing is left open for nobody", || next.docs().is_empty());
    assert_ne!(ana_at.open_doc(&ana(), "notes", "day.notes").unwrap().info.doc, doc);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_client_that_is_let_in_no_more_stops_trying() {
    let (dir, authority, [ana_in, _]) = folder("refused");
    let served = serve(&dir, &authority, LONG);
    let relay = Relay::to(&served.options);
    let ana_at = Reconnecting::connect(&relay.options, &ana_in, quick()).unwrap();
    let doc = ana_at.open_doc(&ana(), "notes", "day.notes").unwrap().info.doc;
    let events = ana_at.subscribe(&ana(), watch(&doc)).unwrap();
    told(&events);
    authority.revoke("ana").unwrap();
    relay.cut_until_lost(&ana_at);
    relay.mend();
    until("the server refuses", || matches!(ana_at.link(), Link::Refused { .. }));
    assert!(matches!(ana_at.get_doc(&ana(), &doc), Err(RuntimeError::Forbidden(_))));
    assert!(events.recv_timeout(PATIENCE).is_none() && events.ended());
    let _ = std::fs::remove_dir_all(&dir);
}
