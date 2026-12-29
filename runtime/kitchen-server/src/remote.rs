//! A server's runtime from a program: [`Runtime`] over a WebTransport session.

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use kitchen_client::{
    Answer, Caller, Cancel, EVENTS_WAITING, EventSender, Events, Reply, Request, Runtime, RuntimeError, Watched,
};
use kitchen_network::auth::ClientIdentity;
use kitchen_network::pair::{ClientPairing, PairReply, PairedToken, WebHello, WebWelcome};
use prost::Message;

use crate::calls::unwanted_code;
use crate::{ServerError, ServerResult, frames};

/// Where a server is.
#[derive(Clone, Debug)]
pub struct RemoteOptions {
    /// The session's URL (`https://host:port/kitchen`: [`crate::Server::url`]).
    pub url: String,
    /// The SHA-256 of the server's certificate ([`crate::ServeInfo::certificate_sha256`]).
    pub certificate_sha256: Vec<u8>,
}

/// A session with a server, as a [`Runtime`]: every call is a stream of its own, so calls made
/// from several threads go out together. It keeps two threads of its own for the session, so it
/// is called the same way from plain code and from async code (where it blocks the calling
/// thread until the answer comes).
pub struct Remote {
    rt: Option<tokio::runtime::Runtime>,
    connection: Arc<wtransport::Connection>,
    /// Kept to say goodbye with, when the session is dropped.
    endpoint: Option<ClientEndpoint>,
    welcome: WebWelcome,
    /// This client's own key ([`crate::sessions`]).
    key: String,
}

type ClientEndpoint = wtransport::Endpoint<wtransport::endpoint::endpoint_side::Client>;

/// How long a dropped session's threads stay to tell the server that it ended.
const GOODBYE: Duration = Duration::from_secs(2);

/// How long after a stream ended without its answer a session may still turn out to be gone.
const SETTLES: Duration = Duration::from_millis(500);

impl Remote {
    /// Connects with a token from an earlier pairing.
    pub fn connect(options: &RemoteOptions, token: &str) -> ServerResult<Self> {
        Self::connect_within(options, token, None)
    }

    /// [`Self::connect`], giving up when the server does not answer within `limit`.
    pub fn connect_within(options: &RemoteOptions, token: &str, limit: Option<Duration>) -> ServerResult<Self> {
        let hello = WebHello::Token { token: token.into() };
        Self::open(options, None, limit, move |send, recv| Box::pin(async move { say_hello(send, recv, hello).await }))
            .map(|(remote, ())| remote)
    }

    /// Pairs as `name` with a code the server showed (`42-8317-2956`), then connects: the
    /// session, and the token to connect with next time.
    pub fn pair(options: &RemoteOptions, code: &str, name: &str) -> ServerResult<(Self, PairedToken)> {
        let (pairing, hello) = ClientPairing::start(code, name).map_err(|e| ServerError::Refused(e.to_string()))?;
        let (remote, paired) = Self::open(options, None, None, move |send, recv| {
            Box::pin(async move {
                say_hello(send, recv, WebHello::Pair { pair: hello }).await?;
                let first: PairReply = frames::next_json(recv).await.map_err(refused)?;
                let (waiting, proof) = pairing.token(first).map_err(|e| ServerError::Refused(e.to_string()))?;
                frames::send_json(send, &proof).await?;
                let last: PairReply = frames::next_json(recv).await.map_err(refused)?;
                waiting.finish(last).map_err(|e| ServerError::Refused(e.to_string()))
            })
        })?;
        Ok((remote, paired))
    }

    /// Pairs this computer as `name` with a code the server showed (`42-8317-2956`), for a client
    /// certificate, on the session itself: SPAKE2 proves both know the code (it never crosses the
    /// network), this computer makes a key pair and sends only its public half, the server's
    /// authority signs it a certificate. Returns the session (already let in as the new client) and
    /// the identity to keep ([`kitchen_network::pairing::Paired::identity_pem`]: certificate,
    /// private key, the server's CA), with which [`Self::connect_with_certificate`] comes back.
    pub fn pair_certificate(
        options: &RemoteOptions,
        code: &str,
        name: &str,
    ) -> ServerResult<(Self, kitchen_network::pairing::Paired)> {
        let (pairing, hello) = ClientPairing::start(code, name).map_err(|e| ServerError::Refused(e.to_string()))?;
        Self::open(options, None, None, move |send, recv| {
            Box::pin(async move {
                say_hello(send, recv, WebHello::PairCertificate { pair: hello }).await?;
                let first: PairReply = frames::next_json(recv).await.map_err(refused)?;
                let (waiting, key) = pairing.key(first).map_err(|e| ServerError::Refused(e.to_string()))?;
                frames::send_json(send, &key).await?;
                let last: PairReply = frames::next_json(recv).await.map_err(refused)?;
                waiting.finish(last).map_err(|e| ServerError::Refused(e.to_string()))
            })
        })
    }

    /// Connects as the computer `identity` names: a client certificate the server's authority
    /// issued (enrolled, or paired over QUIC), checked in the handshake (mutual TLS).
    pub fn connect_with_certificate(options: &RemoteOptions, identity: &ClientIdentity) -> ServerResult<Self> {
        Self::connect_with_certificate_within(options, identity, None)
    }

    /// [`Self::connect_with_certificate`], giving up when the server does not answer within `limit`.
    pub(crate) fn connect_with_certificate_within(
        options: &RemoteOptions,
        identity: &ClientIdentity,
        limit: Option<Duration>,
    ) -> ServerResult<Self> {
        Self::open(options, Some(identity), limit, move |send, recv| {
            Box::pin(async move { say_hello(send, recv, WebHello::Certificate {}).await })
        })
        .map(|(remote, ())| remote)
    }

    /// What the server said when it let this session in: its name, who it took the caller for,
    /// and what they may do.
    pub fn welcome(&self) -> &WebWelcome {
        &self.welcome
    }

    fn open<H, T>(
        options: &RemoteOptions,
        identity: Option<&ClientIdentity>,
        limit: Option<Duration>,
        hello: H,
    ) -> ServerResult<(Self, T)>
    where
        T: Send + 'static,
        H: for<'a> FnOnce(
                &'a mut wtransport::SendStream,
                &'a mut wtransport::RecvStream,
            ) -> std::pin::Pin<Box<dyn Future<Output = ServerResult<T>> + Send + 'a>>
            + Send
            + 'static,
    {
        let rt = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("kitchen-remote")
            .enable_all()
            .build()?;
        let digest: [u8; 32] = options
            .certificate_sha256
            .as_slice()
            .try_into()
            .map_err(|_| ServerError::Tls("a certificate hash is 32 bytes".into()))?;
        let url = options.url.clone();
        let tls = identity.map(|i| client_tls(i, digest)).transpose()?;
        let opened = block(&rt, async move {
            // Bound in the server's address family: a computer (or a container) without IPv6 cannot
            // bind wtransport's default dual-stack socket
            let authority =
                url.strip_prefix("https://").unwrap_or(&url).split('/').next().unwrap_or_default().to_string();
            let ipv4 = tokio::net::lookup_host(authority).await?.next().is_some_and(|a| a.is_ipv4());
            let builder = wtransport::ClientConfig::builder();
            let builder = if ipv4 {
                builder.with_bind_address(std::net::SocketAddr::from(([0, 0, 0, 0], 0)))
            } else {
                builder.with_bind_default()
            };
            let keep_alive = Some(Duration::from_secs(5));
            let config = match tls {
                Some(tls) => builder.with_custom_tls(tls).keep_alive_interval(keep_alive).build(),
                None => builder
                    .with_server_certificate_hashes([wtransport::tls::Sha256Digest::new(digest)])
                    .keep_alive_interval(keep_alive)
                    .build(),
            };
            let endpoint = wtransport::Endpoint::client(config)?;
            let connecting = connected(&endpoint, &url);
            let (connection, mut send, mut recv) = match limit {
                Some(limit) => tokio::time::timeout(limit, connecting)
                    .await
                    .map_err(|_| ServerError::Protocol("the server does not answer".into()))?,
                None => connecting.await,
            }?;
            let let_in = async {
                let paired = hello(&mut send, &mut recv).await?;
                let welcome: WebWelcome = frames::next_json(&mut recv).await.map_err(refused)?;
                Ok::<_, ServerError>((paired, welcome))
            };
            let said = let_in.await;
            let refused = matches!(said, Err(ServerError::Refused(_)));
            if refused && lost(&connection).await {
                return Err(ServerError::Protocol("the connection was lost while saying hello".into()));
            }
            let (paired, welcome) = said?;
            Ok::<_, ServerError>((endpoint, connection, welcome, paired))
        })?;
        let (endpoint, connection, welcome, paired) = opened?;
        let connection = Arc::new(connection);
        let key = new_key()?;
        Ok((Self { rt: Some(rt), connection, endpoint: Some(endpoint), welcome, key }, paired))
    }
}

/// How many times a connection is tried when its handshake was garbled.
const TRIES: usize = 4;

/// How long a try may take while there is another: a handshake is a few round trips.
const TRY: Duration = Duration::from_secs(2);

/// A connection to `url` and the stream the hello goes on, nothing said yet.
///
/// Tried again when the handshake was garbled: wtransport 0.7.2 now and then loses the start of the
/// other side's settings, about once in 500 connections, and then closes with an HTTP/3 error or
/// waits for the rest for good (its issue 331, not in a release yet).
async fn connected(
    endpoint: &wtransport::Endpoint<wtransport::endpoint::endpoint_side::Client>,
    url: &str,
) -> ServerResult<(wtransport::Connection, wtransport::SendStream, wtransport::RecvStream)> {
    for _ in 1..TRIES {
        match tokio::time::timeout(TRY, connected_once(endpoint, url)).await {
            Ok(Ok(connected)) => return Ok(connected),
            Ok(Err((_, true))) | Err(_) => {}
            Ok(Err((e, false))) => return Err(e),
        }
    }
    connected_once(endpoint, url).await.map_err(|(e, _)| e)
}

/// One try of [`connected`]; why not, and whether the handshake was [`garbled`].
async fn connected_once(
    endpoint: &wtransport::Endpoint<wtransport::endpoint::endpoint_side::Client>,
    url: &str,
) -> Result<(wtransport::Connection, wtransport::SendStream, wtransport::RecvStream), (ServerError, bool)> {
    use wtransport::error::{ConnectingError, StreamOpeningError};
    let connection = endpoint.connect(url).await.map_err(|e| {
        let again = matches!(&e, ConnectingError::ConnectionError(e) if garbled(e));
        (ServerError::protocol(e), again)
    })?;
    let opening = connection.open_bi().await.map_err(|e| {
        let again = garbled(&e);
        (ServerError::protocol(e), again)
    })?;
    match opening.await {
        Ok((send, recv)) => Ok((connection, send, recv)),
        Err(e) => {
            let again = matches!(e, StreamOpeningError::NotConnected) && garbled(&connection.closed().await);
            Err((ServerError::protocol(e), again))
        }
    }
}

/// Whether a connection ended over HTTP/3's own rules (its error codes, RFC 9114 section 8.1), found
/// broken here or by the other side: not a refusal (code 1), a time out or a certificate.
fn garbled(e: &wtransport::error::ConnectionError) -> bool {
    use wtransport::error::ConnectionError;
    match e {
        ConnectionError::LocalH3Error(_) => true,
        ConnectionError::ApplicationClosed(close) => (0x101..=0x10a).contains(&close.code().into_inner()),
        _ => false,
    }
}

/// TLS presenting `identity`'s certificate, accepting the server's certificate by its hash.
fn client_tls(identity: &ClientIdentity, digest: [u8; 32]) -> ServerResult<rustls::ClientConfig> {
    let tls = |e: rustls::Error| ServerError::Tls(e.to_string());
    let chain = vec![rustls::pki_types::CertificateDer::from(identity.certificate.clone())];
    let key = rustls::pki_types::PrivateKeyDer::Pkcs8(identity.private_key.clone().into());
    let mut config =
        rustls::ClientConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .map_err(tls)?
            .with_root_certificates(rustls::RootCertStore::empty())
            .with_client_auth_cert(chain, key)
            .map_err(tls)?;
    let by_hash = wtransport::tls::client::ServerHashVerification::new([wtransport::tls::Sha256Digest::new(digest)]);
    config.dangerous().set_certificate_verifier(Arc::new(by_hash));
    config.alpn_protocols = vec![wtransport::tls::WEBTRANSPORT_ALPN.to_vec()];
    Ok(config)
}

/// The server closes a session it does not let in, so a hello's answer that never comes is a
/// refusal.
fn refused(e: ServerError) -> ServerError {
    match e {
        ServerError::Protocol(why) => ServerError::Refused(why),
        other => other,
    }
}

/// Whether a session that did not begin ended by itself: the server refuses with code 1.
async fn lost(connection: &wtransport::Connection) -> bool {
    use wtransport::error::ConnectionError;
    match tokio::time::timeout(SETTLES, connection.closed()).await {
        Ok(ConnectionError::ApplicationClosed(close)) => close.code() != wtransport::VarInt::from_u32(1),
        Ok(_) => true,
        // Still there: the server answered, and lets nobody in
        Err(_) => false,
    }
}

/// A client's own key: nobody else guesses it.
pub(crate) fn new_key() -> ServerResult<String> {
    let mut key = [0u8; 16];
    getrandom::fill(&mut key).map_err(|e| ServerError::Protocol(format!("no randomness: {e}")))?;
    Ok(key.iter().map(|b| format!("{b:02x}")).collect())
}

async fn say_hello(
    send: &mut wtransport::SendStream,
    _recv: &mut wtransport::RecvStream,
    hello: WebHello,
) -> ServerResult<()> {
    frames::send_json(send, &hello).await
}

/// Runs `future` on `rt` and waits for it from any thread, async or not.
fn block<F>(rt: &tokio::runtime::Runtime, future: F) -> ServerResult<F::Output>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    let (tx, rx) = std::sync::mpsc::channel();
    rt.spawn(async move {
        let _ = tx.send(future.await);
    });
    rx.recv().map_err(|_| ServerError::Protocol("the session's threads stopped".into()))
}

fn io(e: ServerError) -> RuntimeError {
    RuntimeError::Io(e.to_string())
}

/// How a call ended.
pub(crate) enum Outcome {
    /// The runtime answered.
    Answered(Reply<Answer>),
    /// Its caller took it back.
    Cancelled,
    /// No answer came: the connection was lost, or the server let the call go. `sent`: the request
    /// went out, so what it asks for may have been done.
    Unanswered {
        /// Whether the request went out, whole or in part.
        sent: bool,
        /// What went wrong.
        why: String,
    },
}

/// Why nothing was read: see [`Outcome::Unanswered`].
struct Unanswered {
    sent: bool,
    why: String,
}

/// What a call its caller took back gives.
pub(crate) fn cancelled() -> RuntimeError {
    RuntimeError::Io("the call was cancelled".into())
}

/// Sends `request` on a stream of its own; what it answers comes on the second. `key`: this
/// client's own, said with the calls the server reads it from.
async fn ask(
    connection: &wtransport::Connection,
    caller: &Caller,
    request: &Request,
    key: &str,
) -> Result<(wtransport::SendStream, wtransport::RecvStream), Unanswered> {
    let unsent = |why: String| Unanswered { sent: false, why };
    let opening = connection.open_bi().await.map_err(|e| unsent(e.to_string()))?;
    let (mut send, recv) = opening.await.map_err(|e| unsent(e.to_string()))?;
    let mut message = kitchen_wire::encode_request(caller, request);
    if matches!(request, Request::DocOpen { .. } | Request::DocClose { .. }) {
        message.session = key.into();
    }
    let sent = |e: ServerError| Unanswered { sent: true, why: e.to_string() };
    frames::write(&mut send, &message.encode_to_vec()).await.map_err(sent)?;
    let _ = send.finish().await;
    Ok((send, recv))
}

/// The next answer on a stream, or why there is none.
async fn read(recv: &mut wtransport::RecvStream) -> Result<Reply<Answer>, String> {
    let bytes = frames::read(recv, kitchen_wire::MAX_FRAME).await.map_err(|e| e.to_string())?;
    kitchen_wire::parse_answer(&bytes).map_err(|e| format!("not an answer: {e}"))
}

/// One call: its answer, or none once `cancel` says so, which stops the stream and so the server's
/// work.
async fn call(
    connection: Arc<wtransport::Connection>,
    caller: Caller,
    request: Request,
    cancel: Cancel,
    key: String,
) -> Outcome {
    if cancel.is_cancelled() {
        return Outcome::Cancelled;
    }
    let (_send, mut recv) = match ask(&connection, &caller, &request, &key).await {
        Ok(streams) => streams,
        Err(Unanswered { sent, why }) => return Outcome::Unanswered { sent, why },
    };
    let answer = tokio::select! {
        answer = read(&mut recv) => Some(answer),
        () = cancel.cancelled() => None,
    };
    match answer {
        Some(Ok(answer)) => Outcome::Answered(answer),
        Some(Err(why)) => Outcome::Unanswered { sent: true, why },
        None => {
            recv.stop(unwanted_code());
            Outcome::Cancelled
        }
    }
}

/// Hands a subscription's events on as they come, until either side ends it.
async fn follow(first: Option<Answer>, mut recv: wtransport::RecvStream, events: EventSender) {
    let mut answer = first;
    loop {
        if let Some(answer) = answer.take() {
            let Answer::Event { event } = answer else { break };
            if !events.send(event.change) {
                break;
            }
        }
        answer = tokio::select! {
            next = read(&mut recv) => match next {
                Ok(Ok(next)) => Some(next),
                _ => break,
            },
            () = events.unwatched() => break,
        };
    }
    recv.stop(unwanted_code());
}

/// Whether a session is gone, asked when a stream ended without its answer. A server that stops
/// ends its streams a moment before the session.
pub(crate) async fn is_gone(connection: &wtransport::Connection) -> bool {
    tokio::time::timeout(SETTLES, connection.closed()).await.is_ok()
}

impl Remote {
    /// Runs `future` on the session's threads and waits for it.
    fn finished<T, F>(&self, future: F) -> Reply<T>
    where
        T: Send + 'static,
        F: Future<Output = Reply<T>> + Send + 'static,
    {
        self.waited(future).map_err(io)?
    }

    fn waited<F>(&self, future: F) -> ServerResult<F::Output>
    where
        F: Future + Send + 'static,
        F::Output: Send + 'static,
    {
        block(self.rt.as_ref().expect("the session's threads live as long as the session"), future)
    }

    /// Runs `future` on the session's threads, waiting for nothing.
    pub(crate) fn spawn(&self, future: impl Future<Output = ()> + Send + 'static) {
        self.rt.as_ref().expect("the session's threads live as long as the session").spawn(future);
    }

    pub(crate) fn connection(&self) -> &Arc<wtransport::Connection> {
        &self.connection
    }

    /// With `key` as this client's own: the one it had in the session it lost.
    pub(crate) fn with_key(mut self, key: &str) -> Self {
        self.key = key.into();
        self
    }

    /// Makes one call, once.
    pub(crate) fn attempt(&self, caller: &Caller, request: Request, cancel: &Cancel) -> Outcome {
        let call = call(self.connection.clone(), caller.clone(), request, cancel.clone(), self.key.clone());
        self.waited(call).unwrap_or_else(|e| Outcome::Unanswered { sent: true, why: e.to_string() })
    }

    /// Whether the session is gone, asked after a call that got no answer.
    pub(crate) fn is_gone(&self) -> bool {
        let connection = self.connection.clone();
        self.waited(async move { is_gone(&connection).await }).unwrap_or(true)
    }

    /// Waits until the session is gone; why it is.
    pub(crate) fn ended(&self) -> String {
        let connection = self.connection.clone();
        self.waited(async move { connection.closed().await.to_string() }).unwrap_or_else(|e| e.to_string())
    }

    /// Ends the session: the server hears that this client left.
    pub(crate) fn leave(&self) {
        self.connection.close(wtransport::VarInt::from_u32(0), b"done");
    }
}

impl Runtime for Remote {
    fn call(&self, caller: &Caller, request: Request) -> Reply<Answer> {
        self.call_cancellable(caller, request, &Cancel::default())
    }

    fn call_cancellable(&self, caller: &Caller, request: Request, cancel: &Cancel) -> Reply<Answer> {
        if matches!(request, Request::Subscribe { .. }) {
            return Err(RuntimeError::Unsupported("a subscription has many answers: Runtime::subscribe".into()));
        }
        match self.attempt(caller, request, cancel) {
            Outcome::Answered(answer) => answer,
            Outcome::Cancelled => Err(cancelled()),
            Outcome::Unanswered { why, .. } => Err(RuntimeError::Io(why)),
        }
    }

    /// The events come on a stream of their own, read by the session's threads. A caller too slow
    /// for them is told what was left out, here as on the server.
    fn subscribe(&self, caller: &Caller, watch: Watched) -> Reply<Events> {
        // What is named is told at once, or refused; watching every document may begin with
        // silence, so whether the server tells of changes at all is asked first
        let named = !(watch.docs.is_empty() && watch.runs.is_empty());
        if !named && watch.all_docs && !self.capabilities(caller)?.iter().any(|c| c == "events") {
            return Err(RuntimeError::Unsupported("this server does not tell of changes".into()));
        }
        let (connection, caller) = (self.connection.clone(), caller.clone());
        let at_once = named || !watch.all_docs;
        self.finished(async move {
            let asked = ask(&connection, &caller, &Request::Subscribe { watch }, "").await;
            let (_send, mut recv) = asked.map_err(|e| RuntimeError::Io(e.why))?;
            let first = if at_once { Some(read(&mut recv).await.map_err(RuntimeError::Io)??) } else { None };
            let (sender, events) = Events::channel(EVENTS_WAITING);
            tokio::spawn(follow(first, recv, sender));
            Ok(events)
        })
    }
}

impl Drop for Remote {
    fn drop(&mut self) {
        self.leave();
        let (Some(rt), Some(endpoint)) = (self.rt.take(), self.endpoint.take()) else { return };
        // The session's own threads send the close: stopped now, the server would hear of it only
        // when the session times out, and go on with its calls until then. Waited for on another
        // thread: a session may be dropped on an async one, or on a screen's
        std::thread::spawn(move || {
            let _ = rt.block_on(async { tokio::time::timeout(GOODBYE, endpoint.wait_idle()).await });
            rt.shutdown_background();
        });
    }
}
