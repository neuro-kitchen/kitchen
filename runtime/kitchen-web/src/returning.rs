//! [`ReturningLink`]: a page's link to its server that connects again by itself. The rules are
//! `reconnect`'s; here is what they need of a browser: its timers, its fetch, and the new
//! certificate of a server that was started again (read from its `serve.json` at every attempt).

use std::sync::Arc;
use std::time::Duration;

use kitchen_client::{Answer, Caller, Cancel, Events, Reply, Request, Watched};
use kitchen_network::pair::{ServeInfo, WebWelcome};

use crate::page::{Hello, PageLink, Transport, connect_as, lets_in, new_key, serve_info, sleep};
use crate::reconnect::{Dial, Failed, Outcome, Returning, Session};
pub use crate::reconnect::{Link, ReconnectOptions};

impl Session for PageLink {
    async fn attempt(&self, caller: &Caller, request: Request, cancel: &Cancel) -> Outcome {
        PageLink::attempt(self, caller, request, cancel).await
    }

    async fn subscribe(&self, caller: &Caller, watch: Watched) -> Reply<Events> {
        self.subscribe_async(caller, watch).await
    }

    async fn ended(&self) -> String {
        PageLink::ended(self).await
    }

    fn is_gone(&self) -> bool {
        self.is_over()
    }

    fn close(&self) {
        PageLink::close(self);
    }

    fn keeps_open(&self) -> bool {
        self.transport() == Transport::Connect
    }
}

/// How the page connects again.
struct Page {
    token: String,
    key: String,
    path: String,
    webtransport: bool,
}

impl Dial for Page {
    type Session = PageLink;

    async fn dial(&self) -> Result<Arc<PageLink>, Failed> {
        // Its answer tells a token that is no longer let in from a server that is not there
        match lets_in(&self.token).await {
            Ok(Ok(())) => {}
            Ok(Err(why)) => return Err(Failed::Refused(why)),
            Err(why) => return Err(Failed::Again(why)),
        }
        let info = match serve_info().await {
            Ok(Some(info)) => info,
            Ok(None) => return Err(Failed::Again("the server does not say how to connect".into())),
            Err(why) => return Err(Failed::Again(why)),
        };
        let hello = Hello::Token(self.token.clone());
        connect_as(&info, hello, self.webtransport, &self.path, self.key.clone()).await.map_err(Failed::Again)
    }

    async fn sleep(&self, time: Duration) {
        sleep(time).await;
    }

    fn spawn(&self, task: impl Future<Output = ()> + 'static) {
        wasm_bindgen_futures::spawn_local(task);
    }
}

/// A page's link to the runtime that served it, coming back when the connection is lost: what it
/// has open is opened again, its subscriptions go on ([`kitchen_client::Change::Missed`] in
/// between), a change is never sent twice, and a call that only reads waits for the connection.
/// Made and used on the page's main thread; it never waits there.
pub struct ReturningLink {
    returning: Returning<Page>,
    new_token: Option<String>,
}

impl ReturningLink {
    /// Connects as [`crate::page::connect`] does, with the WebTransport session at `path`
    /// ([`kitchen_network::Service::webtransport_path`], or
    /// [`kitchen_network::Service::runtime_path`] on a server that has a protocol of its own at
    /// the first).
    pub async fn connect(
        info: &ServeInfo,
        hello: Hello,
        webtransport: bool,
        path: &str,
        options: ReconnectOptions,
    ) -> Result<Arc<Self>, String> {
        let key = new_key();
        let known = match &hello {
            Hello::Token(token) => Some(token.clone()),
            Hello::Code { .. } => None,
        };
        let session = connect_as(info, hello, webtransport, path, key.clone()).await?;
        let new_token = session.new_token().map(String::from);
        let token = new_token.clone().or(known).ok_or("paired without a token")?;
        let page = Page { token, key, path: path.into(), webtransport };
        Ok(Arc::new(Self { returning: Returning::begin(page, session, options), new_token }))
    }

    /// Who the runtime takes the page for, and what it may do, as it last said.
    pub fn welcome(&self) -> WebWelcome {
        self.returning.last().welcome().clone()
    }

    /// What carries the calls, or last did.
    pub fn transport(&self) -> Transport {
        self.returning.last().transport()
    }

    /// The token the page got by pairing, to keep.
    pub fn new_token(&self) -> Option<&str> {
        self.new_token.as_deref()
    }

    /// Whether it is connected.
    pub fn link(&self) -> Link {
        self.returning.link()
    }

    /// Waits until [`Self::link`] is another than `seen`; what it is then.
    pub async fn link_after(&self, seen: &Link) -> Link {
        self.returning.link_after(seen).await
    }

    /// Makes a call.
    pub async fn call_async(&self, caller: &Caller, request: Request) -> Reply<Answer> {
        self.returning.call(caller, request, &Cancel::default()).await
    }

    /// [`Self::call_async`], taken back when `cancel` says so.
    pub async fn call_cancellable_async(&self, caller: &Caller, request: Request, cancel: &Cancel) -> Reply<Answer> {
        self.returning.call(caller, request, cancel).await
    }

    /// Hears of changes to what `watch` names: read them with [`Events::next`].
    pub async fn subscribe_async(&self, caller: &Caller, watch: Watched) -> Reply<Events> {
        self.returning.subscribe(caller, watch).await
    }
}
