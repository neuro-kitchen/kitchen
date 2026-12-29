//! A page's link to a runtime: the server that served it (WebTransport, else Connect over
//! `fetch`), or its own engine worker. Every call is the runtime API's protobuf, as on any other
//! transport; the link is a [`Runtime`].
//!
//! - **WebTransport** goes through `web/kitchen-transport.js` (`globalThis.kitchenTransport`):
//!   `open(url, hash)` gives a session with a control stream (who the page is, JSON) and
//!   `ask(bytes)`, a stream per call. That keeps this crate off web-sys's unstable
//!   WebTransport bindings, as lucem does.
//! - **Connect** is the fallback where UDP does not get through: each call a `fetch` to
//!   `POST /kitchen.runtime.v1.Runtime/Call` with the page's token; pairing is two requests.
//! - **Threads.** The link belongs to the page's main thread, which never waits: calls made there
//!   are awaited ([`PageLink::call_async`]). A worker of a build with threads (a tile being read
//!   for the canvas) waits for its answer through [`Runtime::call`].
//! - **Events** ([`PageLink::subscribe_async`]) come over WebTransport on the subscription's
//!   stream, over Connect as a streamed answer. A call is taken back with a [`Cancel`].
//! - **The end.** A page that closes says so when the browser lets it, and [`PageLink::close`] says
//!   it for a page that stays: the documents it opened are closed. This link does not connect again
//!   by itself: [`crate::returning::ReturningLink`] does.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex, OnceLock};

use std::time::Duration;

use futures_util::StreamExt as _;
use futures_util::future::{Either, select};
use kitchen_client::{
    Answer, Caller, Cancel, EVENTS_WAITING, EventSender, Events, Reply, Request, Runtime, RuntimeError, Watched,
};
use kitchen_contract::CONTRACT_VERSION;
use kitchen_network::pair::{ClientPairing, PairReply, Permission, ServeInfo, WebHello, WebWelcome};
use prost::Message as _;
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast as _, JsValue};

use crate::lock;
use crate::reconnect::Outcome;

const CLOSED: &str = "the connection to the runtime closed";
const CANCELLED: &str = "the call was cancelled";

/// How the page says who it is.
#[derive(Clone, Debug)]
pub enum Hello {
    /// A token from an earlier pairing.
    Token(String),
    /// A pairing code, and the name the server will know this page by.
    Code {
        /// The code the server shows (`42-8317-2956`).
        code: String,
        /// This page's name.
        name: String,
    },
}

/// What carries the page's calls.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transport {
    /// WebTransport over HTTP/3: a stream per call.
    WebTransport,
    /// Connect over `fetch` (HTTP/1.1 or HTTP/2): a request per call.
    Connect,
    /// The page's own engine worker (no server).
    Worker,
}

/// An encoded answer, or why there is none.
type Raw = Result<Vec<u8>, String>;

#[derive(Default)]
struct Slot {
    answer: Mutex<Option<Raw>>,
    arrived: Condvar,
}

impl Slot {
    /// Waits for the answer; `None` once `cancel` says so. The answer is decoded by the asking
    /// worker, with the slot's lock let go (it can be tens of MB; as dsp-kitchen's web client,
    /// f801c20f).
    fn wait(&self, cancel: &Cancel) -> Option<Raw> {
        let mut answer = self.answer.lock().unwrap_or_else(|e| e.into_inner());
        loop {
            if let Some(arrived) = answer.take() {
                return Some(arrived);
            }
            if cancel.is_cancelled() {
                return None;
            }
            // In turns, to see `cancel`
            let turn = Duration::from_millis(50);
            answer = self.arrived.wait_timeout(answer, turn).unwrap_or_else(|e| e.into_inner()).0;
        }
    }
}

enum Waiter {
    Task(futures_channel::oneshot::Sender<Raw>),
    Thread(Arc<Slot>),
}

impl Waiter {
    fn deliver(self, answer: Raw) {
        match self {
            Waiter::Task(tx) => {
                let _ = tx.send(answer);
            }
            Waiter::Thread(slot) => {
                *lock(&slot.answer) = Some(answer);
                slot.arrived.notify_all();
            }
        }
    }
}

/// What the page hands its engine worker: browser objects, posted from the main thread only.
enum ToWorker {
    Files(JsValue),
    Canvas(JsValue),
}

/// Browser objects carried to the main thread through a channel.
struct OnMain<T>(T);

// SAFETY: made on the page's main thread and consumed there; the channel only carries them.
unsafe impl<T> Send for OnMain<T> {}

/// A call for the main thread to send.
struct Ask {
    id: u32,
    /// The encoded request.
    bytes: Vec<u8>,
    /// Takes the call back.
    cancel: Cancel,
    /// A subscription: who its events go to.
    events: Option<EventSender>,
}

/// The page's link, once it is let in.
pub struct PageLink {
    out: futures_channel::mpsc::UnboundedSender<Ask>,
    pending: Mutex<HashMap<u32, Waiter>>,
    next: AtomicU32,
    /// Ends the subscriptions: the page is done with the runtime.
    left: Cancel,
    /// Says that the session is over, and why.
    over: Cancel,
    why: OnceLock<String>,
    /// This page's own key: a server knows by it what this page opened in an earlier session.
    key: String,
    welcome: WebWelcome,
    transport: Transport,
    /// The token the page got by pairing now, to keep for next time.
    new_token: Option<String>,
    worker: Option<futures_channel::mpsc::UnboundedSender<OnMain<ToWorker>>>,
}

impl PageLink {
    fn new(
        welcome: WebWelcome,
        transport: Transport,
        new_token: Option<String>,
        key: String,
    ) -> (Arc<Self>, futures_channel::mpsc::UnboundedReceiver<Ask>) {
        let (out, requests) = futures_channel::mpsc::unbounded();
        (
            Arc::new(Self {
                out,
                pending: Mutex::default(),
                next: AtomicU32::new(1),
                left: Cancel::default(),
                over: Cancel::default(),
                why: OnceLock::new(),
                key,
                welcome,
                transport,
                new_token,
                worker: None,
            }),
            requests,
        )
    }

    /// Who the runtime takes the page for, and what it may do.
    pub fn welcome(&self) -> &WebWelcome {
        &self.welcome
    }

    /// What carries the calls.
    pub fn transport(&self) -> Transport {
        self.transport
    }

    /// The token the page got by pairing, to keep (where is the page's business).
    pub fn new_token(&self) -> Option<&str> {
        self.new_token.as_deref()
    }

    /// Hands a call to the main thread; its number. `waiter`: who its (first) answer goes to.
    fn send(
        &self,
        caller: &Caller,
        request: &Request,
        waiter: Option<Waiter>,
        cancel: &Cancel,
        events: Option<EventSender>,
    ) -> Reply<u32> {
        if matches!(request, Request::Subscribe { .. }) && events.is_none() {
            // Its stream stays open: waiting for its one answer would never end
            return Err(RuntimeError::Unsupported("a subscription has many answers: subscribe_async".into()));
        }
        let mut message = kitchen_wire::encode_request(caller, request);
        if matches!(request, Request::DocOpen { .. } | Request::DocClose { .. }) {
            message.session.clone_from(&self.key);
        }
        let bytes = message.encode_to_vec();
        let id = self.next.fetch_add(1, Ordering::Relaxed);
        if let Some(waiter) = waiter {
            lock(&self.pending).insert(id, waiter);
        }
        let ask = Ask { id, bytes, cancel: cancel.clone(), events };
        if self.out.unbounded_send(ask).is_err() {
            lock(&self.pending).remove(&id);
            return Err(RuntimeError::Io(CLOSED.into()));
        }
        Ok(id)
    }

    fn deliver(&self, id: u32, answer: Raw) {
        let waiting = lock(&self.pending).remove(&id);
        if let Some(w) = waiting {
            w.deliver(answer);
        }
    }

    fn closed(&self) {
        let waiting: Vec<Waiter> = lock(&self.pending).drain().map(|(_, w)| w).collect();
        for w in waiting {
            w.deliver(Err(CLOSED.into()));
        }
        self.out.close_channel();
        self.over.cancel();
    }

    /// The session is over: nothing more comes from the runtime.
    fn end(&self, why: String) {
        let _ = self.why.set(why);
        self.closed();
    }

    /// Whether the session is over.
    pub(crate) fn is_over(&self) -> bool {
        self.over.is_cancelled()
    }

    /// Waits until the session is over; why.
    pub(crate) async fn ended(&self) -> String {
        self.over.cancelled().await;
        self.why.get().cloned().unwrap_or_else(|| CLOSED.into())
    }

    /// One call, and whether an answer came.
    pub(crate) async fn attempt(&self, caller: &Caller, request: Request, cancel: &Cancel) -> Outcome {
        let (tx, rx) = futures_channel::oneshot::channel();
        let id = match self.send(caller, &request, Some(Waiter::Task(tx)), cancel, None) {
            Ok(id) => id,
            Err(RuntimeError::Io(why)) => return Outcome::Unanswered { sent: false, why },
            Err(e) => return Outcome::Answered(Err(e)),
        };
        let unanswered = |why: String| Outcome::Unanswered { sent: true, why };
        match select(rx, cancel.cancelled()).await {
            Either::Left((Ok(Ok(bytes)), _)) => match kitchen_wire::parse_answer(&bytes) {
                Ok(answer) => Outcome::Answered(answer),
                Err(e) => unanswered(format!("the answer could not be read: {e}")),
            },
            Either::Left((Ok(Err(why)), _)) => unanswered(why),
            Either::Left((Err(_), _)) => unanswered(CLOSED.into()),
            Either::Right(_) => {
                lock(&self.pending).remove(&id);
                Outcome::Cancelled
            }
        }
    }

    /// Makes a call without waiting (on the page's main thread, or any task).
    pub async fn call_async(&self, caller: &Caller, request: Request) -> Reply<Answer> {
        self.call_cancellable_async(caller, request, &Cancel::default()).await
    }

    /// [`Self::call_async`], taken back when `cancel` says so: a server stops working on it. The
    /// page's own engine worker does not, and its answer is then left unread.
    pub async fn call_cancellable_async(&self, caller: &Caller, request: Request, cancel: &Cancel) -> Reply<Answer> {
        let (tx, rx) = futures_channel::oneshot::channel();
        let id = self.send(caller, &request, Some(Waiter::Task(tx)), cancel, None)?;
        match select(rx, cancel.cancelled()).await {
            Either::Left((answer, _)) => decode(answer.map_err(|_| RuntimeError::Io(CLOSED.into()))?),
            Either::Right(_) => {
                lock(&self.pending).remove(&id);
                Err(RuntimeError::Io(CANCELLED.into()))
            }
        }
    }

    /// Hears of changes to what `watch` names, without waiting for them on the page's main thread:
    /// read them with [`Events::next`]. The page's own engine worker tells of none.
    pub async fn subscribe_async(&self, caller: &Caller, watch: Watched) -> Reply<Events> {
        if self.transport == Transport::Worker {
            return Err(no_events());
        }
        if only_all(&watch) {
            // The first event may be long in coming: whether any come is asked first
            let hello = Request::Hello { contract: CONTRACT_VERSION.into(), capabilities: Vec::new() };
            return match self.call_async(caller, hello).await? {
                Answer::Welcome { capabilities, .. } if tells(&capabilities) => self.begin(caller, watch, None),
                _ => Err(no_events()),
            };
        }
        let (tx, rx) = futures_channel::oneshot::channel();
        let events = self.begin(caller, watch, Some(Waiter::Task(tx)))?;
        decode(rx.await.map_err(|_| RuntimeError::Io(CLOSED.into()))?)?;
        Ok(events)
    }

    /// The page is done with the runtime: what it opened is closed, its subscriptions and the calls
    /// it still waits for end. A page that is closed itself needs no call: the browser says it.
    pub fn close(&self) {
        self.left.cancel();
        self.closed();
    }

    fn begin(&self, caller: &Caller, watch: Watched, waiter: Option<Waiter>) -> Reply<Events> {
        let (sender, events) = Events::channel(EVENTS_WAITING);
        self.send(caller, &Request::Subscribe { watch }, waiter, &Cancel::default(), Some(sender))?;
        Ok(events)
    }

    /// Hands the engine worker the files the user picked (`File`s, or `[{path, file}]`).
    pub fn set_files(&self, files: JsValue) -> Result<(), RuntimeError> {
        self.to_worker(ToWorker::Files(files))
    }

    /// Hands the engine worker an `OffscreenCanvas` (from `canvas.transferControlToOffscreen()`)
    /// to draw on with the GPU it owns.
    pub fn set_canvas(&self, canvas: JsValue) -> Result<(), RuntimeError> {
        self.to_worker(ToWorker::Canvas(canvas))
    }

    fn to_worker(&self, message: ToWorker) -> Result<(), RuntimeError> {
        let tx = self.worker.as_ref().ok_or_else(|| {
            RuntimeError::Unsupported("files and canvases go to the page's engine worker, not to a server".into())
        })?;
        tx.unbounded_send(OnMain(message)).map_err(|_| RuntimeError::Io("the engine worker stopped".into()))
    }
}

fn no_events() -> RuntimeError {
    RuntimeError::Unsupported("this runtime does not tell a page of changes: ask again instead".into())
}

/// Whether a runtime that can do `capabilities` tells of changes.
fn tells(capabilities: &[String]) -> bool {
    capabilities.iter().any(|c| c == "events")
}

/// Whether `watch` names nothing but every document: there may be none to begin with.
fn only_all(watch: &Watched) -> bool {
    watch.all_docs && watch.docs.is_empty() && watch.runs.is_empty() && watch.overviews.is_empty()
}

/// Whether this thread may wait for an answer.
fn may_wait() -> Reply<()> {
    if cfg!(target_feature = "atomics") {
        return Ok(());
    }
    Err(RuntimeError::Unsupported(
        "a page waits for answers only in a worker of a build with threads: await call_async".into(),
    ))
}

fn decode(raw: Raw) -> Reply<Answer> {
    let bytes = raw.map_err(RuntimeError::Io)?;
    kitchen_wire::parse_answer(&bytes).map_err(|e| RuntimeError::Io(format!("the answer could not be read: {e}")))?
}

impl Runtime for PageLink {
    /// Waits for the answer: from a worker of a build with threads only (the page's main thread
    /// may not wait, and a build without threads has no workers to wait in).
    fn call(&self, caller: &Caller, request: Request) -> Reply<Answer> {
        self.call_cancellable(caller, request, &Cancel::default())
    }

    fn call_cancellable(&self, caller: &Caller, request: Request, cancel: &Cancel) -> Reply<Answer> {
        may_wait()?;
        let slot = Arc::new(Slot::default());
        let id = self.send(caller, &request, Some(Waiter::Thread(slot.clone())), cancel, None)?;
        match slot.wait(cancel) {
            Some(arrived) => decode(arrived),
            None => {
                lock(&self.pending).remove(&id);
                Err(RuntimeError::Io(CANCELLED.into()))
            }
        }
    }

    /// As [`Self::call`], from a worker of a build with threads only: elsewhere
    /// [`PageLink::subscribe_async`].
    fn subscribe(&self, caller: &Caller, watch: Watched) -> Reply<Events> {
        may_wait()?;
        if self.transport == Transport::Worker || (only_all(&watch) && !tells(&self.capabilities(caller)?)) {
            return Err(no_events());
        }
        if only_all(&watch) {
            return self.begin(caller, watch, None);
        }
        let slot = Arc::new(Slot::default());
        let events = self.begin(caller, watch, Some(Waiter::Thread(slot.clone())))?;
        decode(slot.wait(&Cancel::default()).unwrap_or_else(|| Err(CANCELLED.into())))?;
        Ok(events)
    }
}

// ---- JavaScript ---------------------------------------------------------------------------------

fn js(e: JsValue) -> String {
    e.as_string()
        .or_else(|| js_sys::Reflect::get(&e, &"message".into()).ok().and_then(|m| m.as_string()))
        .unwrap_or_else(|| format!("{e:?}"))
}

fn get(object: &JsValue, key: &str) -> JsValue {
    js_sys::Reflect::get(object, &key.into()).unwrap_or(JsValue::UNDEFINED)
}

/// Calls `object.name(args…)` and awaits the promise it returns.
async fn call(object: &JsValue, name: &str, args: &[JsValue]) -> Result<JsValue, String> {
    let f: js_sys::Function = get(object, name).dyn_into().map_err(|_| format!("{name} is not a function"))?;
    let array: js_sys::Array = args.iter().collect();
    let value = f.apply(object, &array).map_err(js)?;
    match value.dyn_into::<js_sys::Promise>() {
        Ok(promise) => wasm_bindgen_futures::JsFuture::from(promise).await.map_err(js),
        Err(value) => Ok(value),
    }
}

/// A copy outside the module's memory (a stream or a transfer refuses shared bytes).
fn copy(bytes: &[u8]) -> js_sys::Uint8Array {
    let out = js_sys::Uint8Array::new_with_length(bytes.len() as u32);
    out.copy_from(bytes);
    out
}

/// `console.log`, for what a status line would cut.
pub fn log(text: &str) {
    let console = get(&js_sys::global(), "console");
    if let Ok(f) = get(&console, "log").dyn_into::<js_sys::Function>() {
        let _ = f.call1(&console, &text.into());
    }
}

fn header_object(headers: &[(&str, &str)]) -> js_sys::Object {
    let object = js_sys::Object::new();
    for (k, v) in headers {
        let _ = js_sys::Reflect::set(&object, &(*k).into(), &(*v).into());
    }
    object
}

/// `fetch(url, {method: "POST", headers, body})`: the status and the body's bytes.
async fn post(url: &str, headers: &[(&str, &str)], body: &[u8]) -> Result<(u16, Vec<u8>), String> {
    post_until(url, headers, body, &JsValue::UNDEFINED).await
}

/// [`post`], given up when `signal` (an `AbortSignal`) says so.
async fn post_until(
    url: &str,
    headers: &[(&str, &str)],
    body: &[u8],
    signal: &JsValue,
) -> Result<(u16, Vec<u8>), String> {
    let init = js_sys::Object::new();
    let h = header_object(headers);
    if !signal.is_undefined() {
        let _ = js_sys::Reflect::set(&init, &"signal".into(), signal);
    }
    let _ = js_sys::Reflect::set(&init, &"method".into(), &"POST".into());
    let _ = js_sys::Reflect::set(&init, &"headers".into(), &h);
    let _ = js_sys::Reflect::set(&init, &"body".into(), &copy(body));
    let response = call(&js_sys::global(), "fetch", &[url.into(), init.into()]).await?;
    let status = get(&response, "status").as_f64().unwrap_or(0.0) as u16;
    let buffer = call(&response, "arrayBuffer", &[]).await?;
    Ok((status, js_sys::Uint8Array::new(&buffer).to_vec()))
}

/// Calls `object.name()`, for its effect.
fn tell(object: &JsValue, name: &str) {
    if let Ok(f) = get(object, name).dyn_into::<js_sys::Function>() {
        let _ = f.call0(object);
    }
}

/// The next answer to an `ask` (or a `kitchenWatch`) of `kitchen-transport.js`.
async fn next_answer(asked: &JsValue) -> Result<Vec<u8>, Unread> {
    let unread = |e: JsValue| Unread { said: get(&e, "said").is_truthy(), why: js(e) };
    let next: js_sys::Function =
        get(asked, "next").dyn_into().map_err(|_| Unread { said: false, why: "next is not a function".into() })?;
    let promise: js_sys::Promise = next
        .call0(asked)
        .map_err(unread)?
        .dyn_into()
        .map_err(|_| Unread { said: false, why: "next gave no promise".into() })?;
    let answer = wasm_bindgen_futures::JsFuture::from(promise).await.map_err(unread)?;
    Ok(js_sys::Uint8Array::new(&answer).to_vec())
}

/// Why no answer was read. `said`: the server ended it, so the connection is not what broke.
struct Unread {
    said: bool,
    why: String,
}

/// The one answer to `asked`, or none once `cancel` says so: the server then stops working on it.
async fn one_answer(asked: Result<JsValue, String>, cancel: &Cancel) -> Raw {
    let asked = asked?;
    let answer = std::pin::pin!(next_answer(&asked));
    match select(answer, cancel.cancelled()).await {
        Either::Left((answer, _)) => answer.map_err(|e| e.why),
        Either::Right(_) => {
            tell(&asked, "stop");
            Err(CANCELLED.into())
        }
    }
}

/// Hands the events of `asked` to `events` until either side ends it, the first answer (an event,
/// or a refusal) also to whoever waits for call `id`. Returns why the connection broke, if it did.
async fn follow(asked: Result<JsValue, String>, link: Arc<PageLink>, id: u32, events: EventSender) -> Option<String> {
    let asked = match asked {
        Ok(asked) => asked,
        Err(e) => {
            link.deliver(id, Err(e));
            return None;
        }
    };
    let mut first = true;
    let mut broke = None;
    loop {
        let next = {
            let answer = std::pin::pin!(next_answer(&asked));
            let unwatched = std::pin::pin!(events.unwatched());
            let over = select(unwatched, link.left.cancelled());
            match select(answer, over).await {
                Either::Left((answer, _)) => Some(answer),
                Either::Right(_) => None,
            }
        };
        let Some(answer) = next else { break };
        if let Err(Unread { said: false, why }) = &answer {
            broke = Some(why.clone());
        }
        let answer = answer.map_err(|e| e.why);
        if std::mem::take(&mut first) {
            link.deliver(id, answer.clone());
        }
        let Ok(Answer::Event { event }) = decode(answer) else { break };
        if !events.send(event.change) {
            break;
        }
    }
    tell(&asked, "stop");
    broke
}

/// Whether the server lets `token` in, asked over HTTP: `Ok(Err(why))` when it does not, `Err` when
/// it did not answer.
pub(crate) async fn lets_in(token: &str) -> Result<Result<(), String>, String> {
    let (origin, _) = origin()?;
    let bearer = format!("Bearer {token}");
    let url = format!("{origin}/kitchen.runtime.v1.Session/Welcome");
    let (status, body) = post(&url, &[("authorization", bearer.as_str())], &[]).await?;
    let text = String::from_utf8_lossy(&body).into_owned();
    match status {
        200 => Ok(Ok(())),
        401 | 403 => Ok(Err(text)),
        _ => Err(format!("{status}: {text}")),
    }
}

/// Waits `time` on the page's clock.
pub(crate) async fn sleep(time: Duration) {
    let millis = time.as_millis() as f64;
    let promise = js_sys::Promise::new(&mut |done, _| {
        if let Ok(set) = get(&js_sys::global(), "setTimeout").dyn_into::<js_sys::Function>() {
            let _ = set.call2(&JsValue::UNDEFINED, &done, &millis.into());
        }
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

/// The page's origin (`https://host:port`) and host name.
fn origin() -> Result<(String, String), String> {
    let location = get(&js_sys::global(), "location");
    let origin = get(&location, "origin").as_string().ok_or("no location")?;
    let hostname = get(&location, "hostname").as_string().unwrap_or_default();
    Ok((origin, hostname))
}

/// What the page's server says before the page connects (`/kitchen-serve.json`), or `None` when
/// no runtime served the page (a plain file server, GitHub Pages: the page runs alone).
pub async fn serve_info() -> Result<Option<ServeInfo>, String> {
    let (origin, _) = origin()?;
    let url = format!("{origin}{}", kitchen_network::service().serve_info_path());
    let Ok(response) = call(&js_sys::global(), "fetch", &[url.into()]).await else { return Ok(None) };
    if !get(&response, "ok").as_bool().unwrap_or(false) {
        return Ok(None);
    }
    let text = call(&response, "text", &[]).await?.as_string().unwrap_or_default();
    let info: ServeInfo = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    Ok(info.server.is_some().then_some(info))
}

// ---- connecting ---------------------------------------------------------------------------------

/// Connects to the runtime that served the page (on its main thread): WebTransport when
/// `webtransport` is allowed and the browser and the network let it through, else Connect.
pub async fn connect(info: &ServeInfo, hello: Hello, webtransport: bool) -> Result<Arc<PageLink>, String> {
    connect_as(info, hello, webtransport, &kitchen_network::service().webtransport_path(), new_key()).await
}

/// This page's own key ([`PageLink`]'s): nobody else guesses it.
pub(crate) fn new_key() -> String {
    let bytes = js_sys::Uint8Array::new_with_length(16);
    let crypto = get(&js_sys::global(), "crypto");
    let filled =
        get(&crypto, "getRandomValues").dyn_into::<js_sys::Function>().and_then(|fill| fill.call1(&crypto, &bytes));
    if filled.is_err() {
        // Without one the server takes each session for another client
        return String::new();
    }
    bytes.to_vec().iter().map(|b| format!("{b:02x}")).collect()
}

/// [`connect`], to the WebTransport session at `path`, as the client `key` names.
pub(crate) async fn connect_as(
    info: &ServeInfo,
    hello: Hello,
    webtransport: bool,
    path: &str,
    key: String,
) -> Result<Arc<PageLink>, String> {
    let transport = get(&js_sys::global(), "kitchenTransport");
    if let (true, false, Some(port)) = (webtransport, transport.is_undefined(), info.webtransport_port) {
        let (_, hostname) = origin()?;
        // `localhost` resolves to ::1 first, and QUIC does not fall back to IPv4 as TCP does
        let hostname = if hostname.eq_ignore_ascii_case("localhost") { "127.0.0.1".to_string() } else { hostname };
        let url = format!("https://{hostname}:{port}{path}");
        match call(&transport, "open", &[url.into(), copy(&info.certificate_sha256).into()]).await {
            Ok(session) => return over_webtransport(session, hello, key).await,
            Err(e) => log(&format!("kitchen: WebTransport did not connect ({e}); Connect instead")),
        }
    }
    over_connect(info, hello, key).await
}

async fn over_webtransport(session: JsValue, hello: Hello, key: String) -> Result<Arc<PageLink>, String> {
    let control = get(&session, "control");
    let send = |text: String| {
        let control = control.clone();
        async move { call(&control, "send", &[text.into()]).await.map(|_| ()) }
    };
    let next = || {
        let control = control.clone();
        async move {
            call(&control, "next", &[]).await?.as_string().ok_or_else(|| "the server closed the connection".to_string())
        }
    };
    let json = |e: serde_json::Error| e.to_string();
    let mut new_token = None;
    match hello {
        Hello::Token(token) => send(serde_json::to_string(&WebHello::Token { token }).map_err(json)?).await?,
        Hello::Code { code, name } => {
            let (pairing, hello) = ClientPairing::start(&code, &name).map_err(|e| e.to_string())?;
            send(serde_json::to_string(&WebHello::Pair { pair: hello }).map_err(json)?).await?;
            let reply: PairReply = serde_json::from_str(&next().await?).map_err(json)?;
            let (waiting, proof) = pairing.token(reply).map_err(|e| e.to_string())?;
            send(serde_json::to_string(&proof).map_err(json)?).await?;
            let reply: PairReply = serde_json::from_str(&next().await?).map_err(json)?;
            new_token = Some(waiting.finish(reply).map_err(|e| e.to_string())?.token);
        }
    }
    let welcome: WebWelcome =
        serde_json::from_str(&next().await.map_err(|_| "the server did not let the page in".to_string())?)
            .map_err(json)?;
    let (link, mut requests) = PageLink::new(welcome, Transport::WebTransport, new_token, key);
    let (ending, watched) = (link.clone(), session.clone());
    wasm_bindgen_futures::spawn_local(async move {
        if let Ok(why) = call(&watched, "closed", &[]).await {
            ending.end(why.as_string().unwrap_or_else(|| CLOSED.into()));
        }
    });
    // Each call on a stream of its own, answered as soon as it is (any order)
    let sender = link.clone();
    wasm_bindgen_futures::spawn_local(async move {
        while let Some(Ask { id, bytes, cancel, events }) = requests.next().await {
            let (link, session) = (sender.clone(), session.clone());
            wasm_bindgen_futures::spawn_local(async move {
                let asked = call(&session, "ask", &[copy(&bytes).into()]).await;
                match events {
                    Some(events) => {
                        // A session that broke says so itself (`closed`)
                        let _ = follow(asked, link, id, events).await;
                    }
                    None => {
                        let answer = one_answer(asked, &cancel).await;
                        link.deliver(id, answer);
                    }
                }
            });
        }
        // The page closed the link: the server hears that it left
        tell(&session, "close");
        sender.closed();
    });
    Ok(link)
}

#[derive(serde::Deserialize)]
struct Started {
    pairing: String,
    reply: PairReply,
}

/// `new AbortController()`; undefined where there is none.
fn abort_controller() -> JsValue {
    let made = get(&js_sys::global(), "AbortController")
        .dyn_into::<js_sys::Function>()
        .and_then(|controller| js_sys::Reflect::construct(&controller, &js_sys::Array::new()));
    made.unwrap_or(JsValue::UNDEFINED)
}

async fn over_connect(info: &ServeInfo, hello: Hello, key: String) -> Result<Arc<PageLink>, String> {
    let (origin, _) = origin()?;
    let json = |e: serde_json::Error| e.to_string();
    let (token, new) = match hello {
        Hello::Token(token) => (token, false),
        Hello::Code { code, name } => {
            let (pairing, hello) = ClientPairing::start(&code, &name).map_err(|e| e.to_string())?;
            let (_, body) = post(
                &format!("{origin}/kitchen.runtime.v1.Pairing/Start"),
                &[("content-type", "application/json")],
                &serde_json::to_vec(&hello).map_err(json)?,
            )
            .await?;
            let started: Started =
                serde_json::from_slice(&body).map_err(|_| String::from_utf8_lossy(&body).into_owned())?;
            let (waiting, proof) = pairing.token(started.reply).map_err(|e| e.to_string())?;
            let finish = serde_json::json!({ "pairing": started.pairing, "proof": proof });
            let (_, body) = post(
                &format!("{origin}/kitchen.runtime.v1.Pairing/Finish"),
                &[("content-type", "application/json")],
                &serde_json::to_vec(&finish).map_err(json)?,
            )
            .await?;
            let reply: PairReply = serde_json::from_slice(&body).map_err(json)?;
            (waiting.finish(reply).map_err(|e| e.to_string())?.token, true)
        }
    };
    let bearer = format!("Bearer {token}");
    let (status, body) =
        post(&format!("{origin}/kitchen.runtime.v1.Session/Welcome"), &[("authorization", bearer.as_str())], &[])
            .await?;
    if status != 200 {
        return Err(format!("not let in: {}", String::from_utf8_lossy(&body)));
    }
    let mut welcome: WebWelcome = serde_json::from_slice(&body).map_err(json)?;
    if welcome.server_name.is_empty() {
        welcome.server_name = info.server.clone().unwrap_or_default();
    }
    let (link, mut requests) = PageLink::new(welcome, Transport::Connect, new.then(|| token.clone()), key);
    let sender = link.clone();
    let url = format!("{origin}/kitchen.runtime.v1.Runtime/Call");
    let watch_url = format!("{origin}/kitchen.runtime.v1.Runtime/Watch");
    wasm_bindgen_futures::spawn_local(async move {
        while let Some(Ask { id, bytes, cancel, events }) = requests.next().await {
            let (link, bearer) = (sender.clone(), bearer.clone());
            if let Some(events) = events {
                let headers = header_object(&[("authorization", bearer.as_str())]);
                let args: [JsValue; 3] = [watch_url.as_str().into(), headers.into(), copy(&bytes).into()];
                wasm_bindgen_futures::spawn_local(async move {
                    let asked = call(&js_sys::global(), "kitchenWatch", &args).await;
                    // No session here to say that it ended: a request that broke is the sign
                    if let Some(why) = follow(asked, link.clone(), id, events).await {
                        link.end(why);
                    }
                });
                continue;
            }
            let url = url.clone();
            wasm_bindgen_futures::spawn_local(async move {
                let abort = abort_controller();
                let headers = [("content-type", "application/proto"), ("authorization", bearer.as_str())];
                let signal = get(&abort, "signal");
                let answer = std::pin::pin!(post_until(&url, &headers, &bytes, &signal));
                let answered = match select(answer, cancel.cancelled()).await {
                    Either::Left((answer, _)) => answer,
                    Either::Right(_) => {
                        tell(&abort, "abort");
                        Err(CANCELLED.into())
                    }
                };
                let mut broke = None;
                let answer = match answered {
                    Ok((200, body)) => Ok(body),
                    Ok((status, body)) => {
                        let why = format!("{status}: {}", String::from_utf8_lossy(&body));
                        // The token is no longer known: connecting again says for certain
                        broke = (status == 401).then(|| why.clone());
                        Err(why)
                    }
                    Err(e) => {
                        broke = (!cancel.is_cancelled()).then(|| e.clone());
                        Err(e)
                    }
                };
                link.deliver(id, answer);
                if let Some(why) = broke {
                    link.end(why);
                }
            });
        }
        sender.closed();
    });
    Ok(link)
}

/// Starts the page's own engine worker (`script`: `engine-worker.js`, with `?module=` naming the
/// app's engine module) for a page no server served. Returns the link, and why the engine cannot
/// compute on the GPU ("" when it can).
pub async fn start_worker(script: &str) -> Result<(Arc<PageLink>, String), String> {
    let options = web_sys::WorkerOptions::new();
    options.set_type(web_sys::WorkerType::Module);
    let worker = web_sys::Worker::new_with_options(script, &options).map_err(js)?;
    let (ready_tx, mut ready) = futures_channel::mpsc::unbounded::<String>();
    let cell: Arc<OnceLock<Arc<PageLink>>> = Arc::default();
    let to = cell.clone();
    let on_message = Closure::<dyn FnMut(web_sys::MessageEvent)>::new(move |e: web_sys::MessageEvent| {
        let data = e.data();
        if let Some(why) = get(&data, "ready").as_string() {
            let _ = ready_tx.unbounded_send(why);
            return;
        }
        let (Some(id), Ok(buffer)) = (get(&data, "id").as_f64(), get(&data, "bytes").dyn_into::<js_sys::ArrayBuffer>())
        else {
            return;
        };
        if let Some(link) = to.get() {
            link.deliver(id as u32, Ok(js_sys::Uint8Array::new(&buffer).to_vec()));
        }
    });
    worker.set_onmessage(Some(on_message.as_ref().unchecked_ref()));
    on_message.forget();
    let why = ready.next().await.ok_or("the engine worker did not start")?;
    let welcome = WebWelcome {
        server_name: "this browser".into(),
        server_version: String::new(),
        peer_name: "you".into(),
        permission: Permission::Control,
        has_files: true,
        runtime: String::new(),
        plugins: Vec::new(),
    };
    let (out, mut requests) = futures_channel::mpsc::unbounded();
    let (files_tx, mut handed) = futures_channel::mpsc::unbounded::<OnMain<ToWorker>>();
    let link = Arc::new(PageLink {
        out,
        pending: Mutex::default(),
        next: AtomicU32::new(1),
        left: Cancel::default(),
        over: Cancel::default(),
        why: OnceLock::new(),
        key: String::new(),
        welcome,
        transport: Transport::Worker,
        new_token: None,
        worker: Some(files_tx),
    });
    let _ = cell.set(link.clone());
    // The one sender, on the main thread: calls copied out of the module's memory and transferred
    wasm_bindgen_futures::spawn_local(async move {
        loop {
            futures_util::select! {
                r = requests.next() => {
                    // None: the page closed the link, and its engine stops with it
                    let Some(Ask { id, bytes, .. }) = r else { break worker.terminate() };
                    let bytes = copy(&bytes);
                    let message = js_sys::Object::new();
                    let _ = js_sys::Reflect::set(&message, &"id".into(), &JsValue::from(id));
                    let _ = js_sys::Reflect::set(&message, &"bytes".into(), &bytes.buffer());
                    let _ = worker.post_message_with_transfer(&message, &js_sys::Array::of1(&bytes.buffer()));
                }
                h = handed.next() => {
                    let Some(OnMain(message)) = h else { break worker.terminate() };
                    let out = js_sys::Object::new();
                    match message {
                        ToWorker::Files(files) => {
                            let _ = js_sys::Reflect::set(&out, &"files".into(), &files);
                            let _ = worker.post_message(&out);
                        }
                        ToWorker::Canvas(canvas) => {
                            let _ = js_sys::Reflect::set(&out, &"canvas".into(), &canvas);
                            let _ = worker.post_message_with_transfer(&out, &js_sys::Array::of1(&canvas));
                        }
                    }
                }
            }
        }
    });
    Ok((link, why))
}
