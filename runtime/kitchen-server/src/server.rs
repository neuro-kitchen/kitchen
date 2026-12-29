//! The server: a WebTransport endpoint answering the runtime API's calls with a
//! [`Runtime`](kitchen_client::Runtime).

use std::net::SocketAddr;
use std::sync::Arc;
use std::time::Duration;

use kitchen_client::Runtime;
use kitchen_network::auth::{Authority, Peer};
use kitchen_network::pair::{PairKey, PairReply, PairToken, ServeInfo, WebHello, WebWelcome};
use wtransport::error::ConnectionError;

use crate::sessions::Sessions;
use crate::{HELLO_TIMEOUT, ServerError, ServerResult, frames};

/// Where and as what a server serves.
#[derive(Clone, Debug)]
pub struct ServerOptions {
    /// The UDP address (port 0: any free port).
    pub bind: SocketAddr,
    /// The names the server is reached by (host names, addresses), put in its certificate and
    /// told to a pairing client. Loopback names are always added.
    pub names: Vec<String>,
    /// Its name, told to callers.
    pub server_name: String,
    /// Whether Connect, gRPC and gRPC-Web are served on TCP too, on the same port number.
    pub http: Http,
    /// A folder of pages to serve on TCP (an app's page and its WebAssembly), cross-origin
    /// isolated so a build with threads runs; with or without it, `/kitchen-serve.json` says
    /// where WebTransport is and its certificate's hash.
    pub web_root: Option<std::path::PathBuf>,
    /// How long the documents of a client whose connection was lost stay open, for it to come back
    /// to them. One that leaves is done with them at once.
    pub grace: Duration,
    /// How long a session may be silent before it is lost (`None`: QUIC's usual 30 seconds). Both
    /// sides go by it; a client that is there answers in time by itself.
    pub idle_timeout: Option<Duration>,
}

/// The fallback on TCP ([`crate::http`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Http {
    /// WebTransport only.
    Off,
    /// Plain HTTP (HTTP/1.1, and HTTP/2 without TLS), on a loopback address only: nothing leaves
    /// the computer.
    Plain,
    /// TLS with a certificate from the server's authority (HTTP/2 and HTTP/1.1 by ALPN): a client
    /// trusts the authority's CA (`ca.pem`), as a paired computer does.
    Authority,
}

/// The usual [`ServerOptions::grace`].
const GRACE: Duration = Duration::from_secs(600);

/// How often a session shows that it is there.
const KEEP_ALIVE: Duration = Duration::from_secs(5);

impl ServerOptions {
    /// On this computer only, on any free port.
    pub fn loopback(server_name: impl Into<String>) -> Self {
        Self {
            bind: SocketAddr::from(([127, 0, 0, 1], 0)),
            names: Vec::new(),
            server_name: server_name.into(),
            http: Http::Plain,
            web_root: None,
            grace: GRACE,
            idle_timeout: None,
        }
    }
}

pub(crate) struct State {
    pub(crate) authority: Arc<Authority>,
    pub(crate) runtime: Arc<dyn Runtime>,
    sessions: Arc<Sessions>,
    pub(crate) names: Vec<String>,
    server_name: String,
    path: String,
    /// Pairings over HTTP between their two requests: id → (when started, the server's side).
    pub(crate) info: ServeInfo,
    pub(crate) web_root: Option<std::path::PathBuf>,
    pub(crate) pairings: std::sync::Mutex<
        std::collections::HashMap<String, (std::time::Instant, kitchen_network::pairing::ServerPairing)>,
    >,
}

/// Client certificates the authority issued, when a client presents one; none is let through to
/// the hello (a page, a token, a pairing).
fn client_verifier(authority: &Authority) -> ServerResult<Arc<dyn rustls::server::danger::ClientCertVerifier>> {
    let mut roots = rustls::RootCertStore::empty();
    roots
        .add(rustls::pki_types::CertificateDer::from(authority.ca_certificate().to_vec()))
        .map_err(|e| ServerError::Tls(e.to_string()))?;
    rustls::server::WebPkiClientVerifier::builder_with_provider(
        Arc::new(roots),
        Arc::new(rustls::crypto::aws_lc_rs::default_provider()),
    )
    .allow_unauthenticated()
    .build()
    .map_err(|e| ServerError::Tls(e.to_string()))
}

/// The runtime API's endpoint, bound.
pub struct Server {
    tcp: Option<(tokio::net::TcpListener, Option<tokio_rustls::TlsAcceptor>)>,
    endpoint: wtransport::Endpoint<wtransport::endpoint::endpoint_side::Server>,
    info: ServeInfo,
    state: Arc<State>,
}

impl Server {
    /// Binds `options.bind` (UDP) with a new 14-day certificate, answering the callers
    /// `authority` lets in with `runtime`. Call from within a Tokio runtime.
    pub fn bind(options: ServerOptions, authority: Arc<Authority>, runtime: Arc<dyn Runtime>) -> ServerResult<Self> {
        let ServerOptions { bind, names, server_name, http, web_root, grace, idle_timeout } = options;
        let web_root = web_root.map(|r| r.canonicalize()).transpose()?;
        let mut sans = names.clone();
        for loopback in ["localhost", "127.0.0.1", "::1"] {
            if !sans.iter().any(|n| n == loopback) {
                sans.push(loopback.into());
            }
        }
        if !bind.ip().is_unspecified() && !sans.contains(&bind.ip().to_string()) {
            sans.push(bind.ip().to_string());
        }
        // TCP first (its port, when any port will do), then UDP on the same port number
        let (tcp, bind) = match http {
            Http::Off => (None, bind),
            Http::Plain | Http::Authority => {
                if http == Http::Plain && !bind.ip().is_loopback() {
                    return Err(ServerError::Tls(format!(
                        "plain HTTP is served on a loopback address only, not on {bind}"
                    )));
                }
                let tls = match http {
                    Http::Authority => {
                        let (chain, key) =
                            authority.server_certificate(&sans).map_err(|e| ServerError::Tls(e.to_string()))?;
                        let mut crypto = rustls::ServerConfig::builder_with_provider(Arc::new(
                            rustls::crypto::aws_lc_rs::default_provider(),
                        ))
                        .with_safe_default_protocol_versions()
                        .map_err(|e| ServerError::Tls(e.to_string()))?
                        .with_client_cert_verifier(client_verifier(&authority)?)
                        .with_single_cert(chain, key)
                        .map_err(|e| ServerError::Tls(e.to_string()))?;
                        crypto.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
                        Some(tokio_rustls::TlsAcceptor::from(Arc::new(crypto)))
                    }
                    _ => None,
                };
                let listener = std::net::TcpListener::bind(bind)?;
                listener.set_nonblocking(true)?;
                let bound = listener.local_addr()?;
                (Some((tokio::net::TcpListener::from_std(listener)?, tls)), bound)
            }
        };
        let identity =
            wtransport::Identity::self_signed(&sans).map_err(|e| ServerError::Tls(format!("the certificate: {e}")))?;
        let certificate_sha256 =
            identity.certificate_chain().as_slice().first().map(|c| c.hash().as_ref().to_vec()).unwrap_or_default();
        // The browser's certificate (accepted by its hash), and a computer's client certificate
        // checked against the authority when it presents one (mutual TLS); a page presents none
        let chain = identity
            .certificate_chain()
            .as_slice()
            .iter()
            .map(|c| rustls::pki_types::CertificateDer::from(c.der().to_vec()))
            .collect();
        let key = rustls::pki_types::PrivateKeyDer::Pkcs8(identity.private_key().secret_der().to_vec().into());
        let mut crypto =
            rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
                .with_protocol_versions(&[&rustls::version::TLS13])
                .map_err(|e| ServerError::Tls(e.to_string()))?
                .with_client_cert_verifier(client_verifier(&authority)?)
                .with_single_cert(chain, key)
                .map_err(|e| ServerError::Tls(e.to_string()))?;
        crypto.alpn_protocols = vec![wtransport::tls::WEBTRANSPORT_ALPN.to_vec()];
        let config = wtransport::ServerConfig::builder()
            .with_bind_address(bind)
            .with_custom_tls(crypto)
            .keep_alive_interval(Some(idle_timeout.map_or(KEEP_ALIVE, |idle| KEEP_ALIVE.min(idle / 3))));
        let config = match idle_timeout {
            Some(idle) => config
                .max_idle_timeout(idle_timeout)
                .map_err(|_| ServerError::Protocol(format!("not a time a session can be silent: {idle:?}")))?,
            None => config,
        };
        let endpoint = wtransport::Endpoint::server(config.build())?;
        let port = endpoint.local_addr()?.port();
        let info = ServeInfo { server: Some(server_name.clone()), webtransport_port: Some(port), certificate_sha256 };
        let path = kitchen_network::service().webtransport_path();
        Ok(Self {
            tcp,
            endpoint,
            info: info.clone(),
            state: Arc::new(State {
                sessions: Sessions::new(runtime.clone(), grace),
                authority,
                runtime,
                names,
                server_name,
                path,
                pairings: Default::default(),
                info,
                web_root,
            }),
        })
    }

    /// The address it is bound to (UDP).
    pub fn local_addr(&self) -> ServerResult<SocketAddr> {
        Ok(self.endpoint.local_addr()?)
    }

    /// What a page is told before it connects: the port and the certificate's hash.
    pub fn serve_info(&self) -> &ServeInfo {
        &self.info
    }

    /// The URL of Connect, gRPC and gRPC-Web at `host` (`None` when TCP is off): the base a
    /// client is given (the method is [`crate::CALL_PATH`] under it).
    pub fn http_url(&self, host: &str) -> ServerResult<Option<String>> {
        let Some((listener, tls)) = &self.tcp else { return Ok(None) };
        let scheme = if tls.is_some() { "https" } else { "http" };
        Ok(Some(format!("{scheme}://{host}:{}", listener.local_addr()?.port())))
    }

    /// The session's URL at `host` (a name in its certificate).
    pub fn url(&self, host: &str) -> ServerResult<String> {
        Ok(format!("https://{host}:{}{}", self.local_addr()?.port(), self.state.path))
    }

    /// Serves sessions (and, when on, TCP connections) until the task is dropped.
    pub async fn run(self) {
        let Self { tcp, endpoint, state, .. } = self;
        let http = {
            let state = state.clone();
            async move {
                let Some((listener, tls)) = tcp else { return std::future::pending::<()>().await };
                loop {
                    let (stream, remote) = match listener.accept().await {
                        Ok(c) => c,
                        Err(e) => {
                            tracing::warn!("runtime server: accept failed: {e}");
                            continue;
                        }
                    };
                    let (tls, state) = (tls.clone(), state.clone());
                    tokio::spawn(async move {
                        let builder =
                            hyper_util::server::conn::auto::Builder::new(hyper_util::rt::TokioExecutor::new());
                        let serve = |certified: Option<Peer>| {
                            let (state, certified) = (state.clone(), certified.map(Arc::new));
                            hyper::service::service_fn(move |request| {
                                crate::http::handle(request, state.clone(), certified.clone())
                            })
                        };
                        let served = match tls {
                            Some(tls) => match tls.accept(stream).await {
                                Ok(stream) => {
                                    // A client certificate the verifier accepted: who it names
                                    let certified = stream
                                        .get_ref()
                                        .1
                                        .peer_certificates()
                                        .and_then(|c| c.first())
                                        .and_then(|c| state.authority.authorize(c));
                                    builder
                                        .serve_connection(hyper_util::rt::TokioIo::new(stream), serve(certified))
                                        .await
                                }
                                Err(e) => {
                                    tracing::debug!("runtime server: TLS with {remote} failed: {e}");
                                    return;
                                }
                            },
                            None => builder.serve_connection(hyper_util::rt::TokioIo::new(stream), serve(None)).await,
                        };
                        if let Err(e) = served {
                            tracing::debug!("runtime server: a connection with {remote} ended: {e}");
                        }
                    });
                }
            }
        };
        let webtransport = async move {
            loop {
                let incoming = endpoint.accept().await;
                let state = state.clone();
                tokio::spawn(async move {
                    if let Err(e) = session(incoming, state).await {
                        tracing::debug!("runtime server: a session ended: {e}");
                    }
                });
            }
        };
        tokio::join!(http, webtransport);
    }
}

/// The runtime API on a server that has endpoints and a protocol of its own (dsp-kitchen's signal
/// service): the same callers, calls and sessions as [`Server`]'s, handed over request by request,
/// so one address and one certificate answer both. Its clones are the same service.
#[derive(Clone)]
pub struct Beside {
    state: Arc<State>,
}

impl Beside {
    /// Answers those `authority` lets in with `runtime`. `server_name` is told to callers, `names`
    /// (what the server is reached by) to one that pairs; `grace` as [`ServerOptions::grace`]
    /// (`None`: the usual). Its sessions are at [`kitchen_network::Service::runtime_path`].
    pub fn new(
        server_name: &str,
        names: Vec<String>,
        authority: Arc<Authority>,
        runtime: Arc<dyn Runtime>,
        grace: Option<Duration>,
    ) -> Self {
        Self {
            state: Arc::new(State {
                sessions: Sessions::new(runtime.clone(), grace.unwrap_or(GRACE)),
                authority,
                runtime,
                names,
                server_name: server_name.into(),
                path: kitchen_network::service().runtime_path(),
                info: ServeInfo { server: None, webtransport_port: None, certificate_sha256: Vec::new() },
                web_root: None,
                pairings: Default::default(),
            }),
        }
    }

    /// Whether a WebTransport session at `path` is one of its own.
    pub fn is_session(&self, path: &str) -> bool {
        path == self.state.path
    }

    /// Whether an HTTP request to `path` is one of its own ([`crate::http`]'s paths).
    pub fn is_call(&self, path: &str) -> bool {
        path.starts_with("/kitchen.runtime.v1.")
    }

    /// Answers one session, until it ends. Call from within a Tokio runtime.
    pub async fn session(&self, request: wtransport::endpoint::SessionRequest) -> ServerResult<()> {
        answer(request, self.state.clone()).await
    }

    /// Answers one HTTP request; `certified`: who the connection's client certificate names.
    pub async fn http(
        &self,
        request: hyper::Request<hyper::body::Incoming>,
        certified: Option<Peer>,
    ) -> hyper::Response<crate::http::Reply> {
        let Ok(response) = crate::http::handle(request, self.state.clone(), certified.map(Arc::new)).await;
        response
    }
}

/// Whether a session's `Origin` is the page's own (`authority`: the `host:port` it reached). No
/// origin: not a browser (a program, a test), which still needs a token or a code. (From
/// lucem-stream.)
pub(crate) fn same_origin(origin: Option<&str>, authority: &str) -> bool {
    let Some(origin) = origin else { return true };
    let host =
        origin.strip_prefix("https://").or_else(|| origin.strip_prefix("http://")).unwrap_or("").trim_end_matches('/');
    if host.is_empty() {
        return false;
    }
    if host.eq_ignore_ascii_case(authority) {
        return true;
    }
    // This computer by any of its loopback names, on the same port
    let split =
        |a: &str| a.rsplit_once(':').map(|(h, p)| (h.trim_matches(['[', ']']).to_ascii_lowercase(), p.to_string()));
    let loopback = |h: &str| h == "localhost" || h == "::1" || h.starts_with("127.");
    matches!((split(host), split(authority)), (Some((h1, p1)), Some((h2, p2))) if p1 == p2 && loopback(&h1) && loopback(&h2))
}

async fn session(incoming: wtransport::endpoint::IncomingSession, state: Arc<State>) -> ServerResult<()> {
    let request = incoming.await.map_err(ServerError::protocol)?;
    if request.path() != state.path {
        request.not_found().await;
        return Ok(());
    }
    answer(request, state).await
}

/// One session at the service's path, from its first word to its end.
async fn answer(request: wtransport::endpoint::SessionRequest, state: Arc<State>) -> ServerResult<()> {
    if !same_origin(request.origin(), request.authority()) {
        tracing::warn!("runtime server: refused a session from {:?} (not the page's origin)", request.origin());
        request.forbidden().await;
        return Ok(());
    }
    let connection = request.accept().await.map_err(ServerError::protocol)?;
    let certified = connection
        .peer_identity()
        .and_then(|chain| chain.as_slice().first().and_then(|c| state.authority.authorize(c.der())));
    let (mut send, mut recv) = connection.accept_bi().await.map_err(ServerError::protocol)?;
    let peer = match tokio::time::timeout(HELLO_TIMEOUT, identify(&mut send, &mut recv, &state, certified)).await {
        Ok(Ok(Some(peer))) => peer,
        Ok(Ok(None)) => {
            let _ = send.finish().await;
            connection.close(wtransport::VarInt::from_u32(1), b"not let in");
            return Err(ServerError::Refused("an unknown token or a wrong code".into()));
        }
        Ok(Err(e)) => {
            connection.close(wtransport::VarInt::from_u32(1), b"not let in");
            return Err(e);
        }
        Err(_) => {
            // Another code than a refusal: whoever is only slow may try again
            connection.close(wtransport::VarInt::from_u32(2), b"too slow");
            return Err(ServerError::Protocol("the caller did not say who it is".into()));
        }
    };
    frames::send_json(&mut send, &welcome(&state, &peer)).await?;
    let _ = send.finish().await;
    tracing::info!("runtime server: {} connected ({})", peer.name, peer.permission);
    let (session, peer) = (state.sessions.begin(&peer.name), Arc::new(peer));
    // One stream per call, answered concurrently. A call ends with its stream, so with the session
    let ended = loop {
        let (mut send, mut recv) = match connection.accept_bi().await {
            Ok(stream) => stream,
            Err(ended) => break ended,
        };
        let (state, peer, session) = (state.clone(), peer.clone(), session.clone());
        tokio::spawn(async move {
            crate::calls::serve(&state, &peer, &session, &mut send, &mut recv).await;
        });
    };
    drop(connection);
    tracing::info!("runtime server: {}'s session ended: {ended}", peer.name);
    if said_goodbye(&ended) {
        let _ = tokio::task::spawn_blocking(move || session.left()).await;
    } else {
        session.lost().await;
    }
    Ok(())
}

/// Whether a session ended because its client closed it, as [`crate::Remote`] and a page do (code
/// 0). A connection that only broke (silence, a reset, a protocol error) says nothing of the kind.
fn said_goodbye(ended: &ConnectionError) -> bool {
    matches!(ended, ConnectionError::ApplicationClosed(close) if close.code() == wtransport::VarInt::from_u32(0))
}

/// What a caller let in is told: the server, and who it takes the caller for.
pub(crate) fn welcome(state: &State, peer: &Peer) -> WebWelcome {
    WebWelcome {
        server_name: state.server_name.clone(),
        server_version: env!("CARGO_PKG_VERSION").into(),
        peer_name: peer.name.clone(),
        permission: peer.permission,
        has_files: false,
        runtime: String::new(),
        plugins: Vec::new(),
    }
}

/// Who the caller is: by its certificate, by its token, or by pairing now (a page then gets a
/// token, a computer a certificate). `None`: not let in.
async fn identify(
    send: &mut wtransport::SendStream,
    recv: &mut wtransport::RecvStream,
    state: &State,
    certified: Option<Peer>,
) -> ServerResult<Option<Peer>> {
    match frames::next_json::<WebHello>(recv).await? {
        WebHello::Certificate {} => Ok(certified),
        WebHello::Token { token } => Ok(state.authority.authorize_token(&token)),
        WebHello::Pair { pair } => {
            let pairing = match state.authority.pairing_start(&pair) {
                Ok((pairing, reply)) => {
                    frames::send_json(send, &reply).await?;
                    pairing
                }
                Err(refusal) => {
                    frames::send_json(send, &refusal).await?;
                    return Ok(None);
                }
            };
            let proof: PairToken = frames::next_json(recv).await?;
            let reply = state.authority.pairing_finish_token(pairing, &proof, &state.names);
            let peer = match &reply {
                PairReply::Token { token, .. } => state.authority.authorize_token(token),
                _ => None,
            };
            frames::send_json(send, &reply).await?;
            Ok(peer)
        }
        WebHello::PairCertificate { pair } => {
            let pairing = match state.authority.pairing_start(&pair) {
                Ok((pairing, reply)) => {
                    frames::send_json(send, &reply).await?;
                    pairing
                }
                Err(refusal) => {
                    frames::send_json(send, &refusal).await?;
                    return Ok(None);
                }
            };
            let key: PairKey = frames::next_json(recv).await?;
            let reply = state.authority.pairing_finish(pairing, &key, &state.names);
            // The session goes on as the client just enrolled: the certificate it was issued
            let peer = match &reply {
                PairReply::Paired { certificate_pem, .. } => {
                    use rustls::pki_types::pem::PemObject as _;
                    rustls::pki_types::CertificateDer::from_pem_slice(certificate_pem.as_bytes())
                        .ok()
                        .and_then(|der| state.authority.authorize(der.as_ref()))
                }
                _ => None,
            };
            frames::send_json(send, &reply).await?;
            Ok(peer)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_pages_own_origin_or_a_program_connects() {
        assert!(same_origin(None, "127.0.0.1:4433"));
        assert!(same_origin(Some("https://127.0.0.1:4433"), "127.0.0.1:4433"));
        assert!(same_origin(Some("http://localhost:4433"), "127.0.0.1:4433"));
        assert!(!same_origin(Some("https://evil.example"), "127.0.0.1:4433"));
        assert!(!same_origin(Some("http://localhost:9999"), "127.0.0.1:4433"));
        assert!(!same_origin(Some("null"), "127.0.0.1:4433"));
    }
}
