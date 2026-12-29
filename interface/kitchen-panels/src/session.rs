//! What one loaded panel does with the app ([`Session`]): its calls, the documents it opened, what
//! it watches. It is a client of the runtime like any other, by the name `panel:<id>`; when the
//! panel goes, its watches end and its documents are closed.

use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::Poll;
use std::time::Duration;

use kitchen_client::{Answer, Caller, Cancel, Events, Request, Runtime, Watched};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::calls;
use crate::values::{Changed, End, ValueEvents, Values};

/// How long a panel that is gone keeps its documents: one that is loaded again (a file saved)
/// finds them with their undo history.
const LINGER: Duration = Duration::from_secs(5);
/// The calls a panel may have under way.
const AT_ONCE: usize = 16;

/// Who works in the app now.
pub(crate) type Who = Arc<dyn Fn() -> String + Send + Sync>;

/// One loaded panel, as the app sees it.
pub(crate) struct Session {
    runtime: Arc<dyn Runtime>,
    values: Values,
    who: Who,
    via: String,
    calls: BTreeSet<String>,
    /// The documents opened and not closed, once per open, with who opened each.
    opened: Mutex<Vec<(Caller, String)>>,
    watches: Mutex<BTreeMap<u64, Arc<Watch>>>,
    last: AtomicU64,
    under_way: AtomicUsize,
}

/// Something watched. What it is told is taken out while a `next` waits for it.
struct Watch {
    told: Mutex<Option<Told>>,
    end: End,
}

struct Told {
    events: Option<Events>,
    values: ValueEvents,
}

/// What `watch` takes: the runtime's own, and shared values.
#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct WatchAsk {
    docs: Vec<String>,
    all_docs: bool,
    runs: Vec<String>,
    values: Vec<String>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Stops a call that only reads once nobody waits for its answer.
struct StopReading(Option<Cancel>);

impl Drop for StopReading {
    fn drop(&mut self) {
        if let Some(cancel) = &self.0 {
            cancel.cancel();
        }
    }
}

/// Counts a call under way.
struct UnderWay(Arc<Session>);

impl Drop for UnderWay {
    fn drop(&mut self) {
        self.0.under_way.fetch_sub(1, Ordering::AcqRel);
    }
}

impl Session {
    /// The session of panel `id`, which may make `calls`.
    pub(crate) fn new(runtime: Arc<dyn Runtime>, values: Values, who: Who, id: &str, calls: &[String]) -> Arc<Self> {
        Arc::new(Self {
            runtime,
            values,
            who,
            via: format!("panel:{id}"),
            calls: calls.iter().cloned().collect(),
            opened: Mutex::default(),
            watches: Mutex::default(),
            last: AtomicU64::new(0),
            under_way: AtomicUsize::new(0),
        })
    }

    /// The values the app shares.
    pub(crate) fn values(&self) -> &Values {
        &self.values
    }

    /// Whom its calls and changes are by.
    pub(crate) fn via(&self) -> &str {
        &self.via
    }

    fn listed(&self, name: &str) -> Result<(), String> {
        if self.calls.contains(name) {
            return Ok(());
        }
        Err(format!("this panel may not make the call {name:?}: add it to `calls` in its panel.json"))
    }

    /// Makes the call `name`; its answer is awaited off the UI thread.
    ///
    /// # Errors
    ///
    /// At once when the panel does not list it, or `body` is not what it takes.
    pub(crate) fn ask(
        self: &Arc<Self>,
        name: &str,
        body: Value,
    ) -> Result<impl Future<Output = Result<Value, String>> + Send + use<>, String> {
        self.listed(name)?;
        if name == "subscribe" {
            return Err("watch things with `watch`, which this call is".into());
        }
        let request = calls::request(name, body)?;
        // A change goes through also when the panel is gone meanwhile
        let cancel = (!request.changes()).then(Cancel::default);
        let work = {
            let cancel = cancel.clone().unwrap_or_default();
            self.away(move |session| session.answer(request, &cancel))?
        };
        Ok(async move {
            let _stop = StopReading(cancel);
            work.await?
        })
    }

    fn answer(&self, request: Request, cancel: &Cancel) -> Result<Value, String> {
        let caller = self.caller();
        let opening = matches!(request, Request::DocOpen { .. });
        let closing = if let Request::DocClose { doc } = &request { Some(doc.clone()) } else { None };
        if let Some(doc) = closing {
            return self.close(&doc);
        }
        let answer = self.runtime.call_from_client_cancellable(&caller, request, cancel).map_err(|e| e.to_string())?;
        if let (true, Answer::Doc { state }) = (opening, &answer) {
            lock(&self.opened).push((caller, state.info.doc.clone()));
        }
        calls::told(answer)
    }

    /// Closes `doc` as whoever opened it (someone else may work here now).
    fn close(&self, doc: &str) -> Result<Value, String> {
        let caller = {
            let mut opened = lock(&self.opened);
            opened.iter().position(|(_, d)| d == doc).map(|at| opened.swap_remove(at).0)
        };
        let caller = caller.unwrap_or_else(|| self.caller());
        let request = Request::DocClose { doc: doc.into() };
        self.runtime.call_from_client(&caller, request).map_err(|e| e.to_string()).and_then(calls::told)
    }

    fn caller(&self) -> Caller {
        Caller::new((self.who)(), &self.via)
    }

    /// Runs `work` on a thread of its own: a runtime answers on the thread that asks, and may take
    /// long.
    fn away<T, W>(
        self: &Arc<Self>,
        work: W,
    ) -> Result<impl Future<Output = Result<T, String>> + Send + use<T, W>, String>
    where
        T: Send + 'static,
        W: FnOnce(&Self) -> T + Send + 'static,
    {
        if self.under_way.fetch_add(1, Ordering::AcqRel) >= AT_ONCE {
            self.under_way.fetch_sub(1, Ordering::AcqRel);
            return Err(format!("{AT_ONCE} calls of this panel are under way: await some before asking more"));
        }
        let counted = UnderWay(self.clone());
        let (give, answer) = async_channel::bounded(1);
        std::thread::Builder::new()
            .name(self.via.clone())
            .spawn(move || {
                let done = work(&counted.0);
                drop(counted);
                let _ = give.send_blocking(done);
            })
            .map_err(|e| format!("no thread for the call: {e}"))?;
        Ok(async move { answer.recv().await.map_err(|_| "the call failed inside the app".to_string()) })
    }

    /// Starts watching what `ask` says; answers the watch's number.
    pub(crate) fn watch(
        self: &Arc<Self>,
        ask: Value,
    ) -> Result<impl Future<Output = Result<Value, String>> + Send + use<>, String> {
        let ask: WatchAsk =
            serde_json::from_value(ask).map_err(|e| format!("watch takes docs, all_docs, runs and values: {e}"))?;
        let values = self.values.watch(&ask.values)?;
        let watched = Watched { docs: ask.docs, all_docs: ask.all_docs, runs: ask.runs, ..Default::default() };
        let of_runtime = watched != Watched::default();
        if !of_runtime && ask.values.is_empty() {
            return Err("say what to watch: docs, all_docs, runs or values".into());
        }
        if of_runtime {
            self.listed("subscribe")?;
        }
        let work = self.away(move |session| {
            let events = match of_runtime {
                true => {
                    Some(session.runtime.subscribe_from_client(&session.caller(), watched).map_err(|e| e.to_string())?)
                }
                false => None,
            };
            let number = session.last.fetch_add(1, Ordering::Relaxed) + 1;
            let watch = Watch { end: values.end(), told: Mutex::new(Some(Told { events, values })) };
            lock(&session.watches).insert(number, Arc::new(watch));
            Ok(json!(number))
        })?;
        Ok(async move { work.await? })
    }

    /// The next event of watch `number`; null once it ended.
    pub(crate) fn next(
        &self,
        number: u64,
    ) -> Result<impl Future<Output = Result<Value, String>> + Send + use<>, String> {
        let watch = lock(&self.watches).get(&number).cloned();
        let told = match &watch {
            Some(watch) => {
                let told = lock(&watch.told).take();
                Some(told.ok_or("this watch is waited for already: one `next` at a time")?)
            }
            // Ended
            None => None,
        };
        Ok(async move {
            let (Some(watch), Some(mut told)) = (watch, told) else { return Ok(Value::Null) };
            let event = std::future::poll_fn(|cx| {
                match told.values.poll_next(cx) {
                    Poll::Ready(None) => return Poll::Ready(None),
                    Poll::Ready(Some(Changed { name, value, by })) => {
                        let event = json!({ "changed": "value", "name": name, "value": value, "by": by });
                        return Poll::Ready(Some(Ok(event)));
                    }
                    Poll::Pending => {}
                }
                match told.events.as_mut().map(|events| events.poll_next(cx)) {
                    Some(Poll::Ready(event)) => {
                        Poll::Ready(event.map(|e| serde_json::to_value(e).map_err(|e| e.to_string())))
                    }
                    _ => Poll::Pending,
                }
            })
            .await;
            *lock(&watch.told) = Some(told);
            event.unwrap_or(Ok(Value::Null))
        })
    }

    /// Ends watch `number`.
    pub(crate) fn unwatch(&self, number: u64) {
        if let Some(watch) = lock(&self.watches).remove(&number) {
            watch.end.end();
        }
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        for watch in std::mem::take(&mut *lock(&self.watches)).into_values() {
            watch.end.end();
        }
        let opened = std::mem::take(&mut *lock(&self.opened));
        if opened.is_empty() {
            return;
        }
        let runtime = self.runtime.clone();
        let closing = std::thread::Builder::new().name(self.via.clone()).spawn(move || {
            std::thread::sleep(LINGER);
            for (caller, doc) in opened {
                // Closed already, when its app let it go
                let _ = runtime.call_from_client(&caller, Request::DocClose { doc });
            }
        });
        if let Err(e) = closing {
            eprintln!("a panel's documents stay open: {e}");
        }
    }
}
