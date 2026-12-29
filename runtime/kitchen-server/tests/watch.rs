//! How calls end when their caller goes, and events over TCP (gRPC, gRPC-Web, Connect).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::StatusCode;
use hyper_util::rt::{TokioExecutor, TokioIo};
use kitchen_client::{
    Answer, Caller, Cancel, Change, DocInfo, EventSender, Events, Reply, Request, Runtime, RuntimeError, SourceView,
    Watched,
};
use kitchen_network::auth::Authority;
use kitchen_network::pair::{Permission, WebHello};
use kitchen_server::{CALL_PATH, Remote, RemoteOptions, Server, ServerOptions, WATCH_PATH};
use prost::Message;

/// Answers a view only once it is cancelled; keeps what tells a subscription, except of `short`,
/// which ends after its events.
#[derive(Default)]
struct Slow {
    viewing: AtomicBool,
    stopped: AtomicBool,
    telling: Mutex<Option<EventSender>>,
}

impl Runtime for Slow {
    fn call(&self, _: &Caller, _: Request) -> Reply<Answer> {
        Ok(Answer::Done)
    }

    fn call_from_client_cancellable(&self, caller: &Caller, request: Request, cancel: &Cancel) -> Reply<Answer> {
        if !matches!(request, Request::SourceView { .. }) {
            return self.call(caller, request);
        }
        self.viewing.store(true, Ordering::SeqCst);
        let end = Instant::now() + Duration::from_secs(40);
        while !cancel.is_cancelled() && Instant::now() < end {
            std::thread::sleep(Duration::from_millis(2));
        }
        self.stopped.store(cancel.is_cancelled(), Ordering::SeqCst);
        Err(RuntimeError::Io("stopped".into()))
    }

    fn subscribe_from_client(&self, caller: &Caller, watch: Watched) -> Reply<Events> {
        let Some(doc) = watch.docs.first().filter(|d| *d != "none") else {
            return Err(RuntimeError::NotFound("no open document none".into()));
        };
        let (sender, events) = Events::channel(8);
        for revision in 1..=2 {
            let info = DocInfo { doc: doc.clone(), revision, ..Default::default() };
            let by = caller.clone();
            sender.send(Change::Doc { info, by, edits: vec![], made: vec![], closed: false });
        }
        if doc != "short" {
            *self.telling.lock().unwrap() = Some(sender);
        }
        Ok(events)
    }
}

impl Slow {
    fn unwatched(&self) -> bool {
        self.telling.lock().unwrap().as_ref().is_some_and(|s| s.is_unwatched())
    }
}

async fn until(what: &str, there: impl Fn() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !there() {
        assert!(Instant::now() < end, "{what}: never");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

struct Served {
    runtime: Arc<Slow>,
    options: RemoteOptions,
    addr: String,
    token: String,
}

async fn serve(name: &str) -> Served {
    let dir = std::env::temp_dir().join(format!("kitchen-server-watch-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let authority = Arc::new(Authority::open_or_create(&dir).unwrap());
    let (_, token) = authority.enroll_token("ana", Permission::Read).unwrap();
    let runtime = Arc::new(Slow::default());
    let server = Server::bind(ServerOptions::loopback("test"), authority, runtime.clone()).unwrap();
    let certificate_sha256 = server.serve_info().certificate_sha256.clone();
    let options = RemoteOptions { url: server.url("127.0.0.1").unwrap(), certificate_sha256 };
    let addr = server.http_url("127.0.0.1").unwrap().unwrap().trim_start_matches("http://").to_string();
    tokio::spawn(server.run());
    Served { runtime, options, addr, token }
}

fn me() -> Caller {
    Caller::new("ana", "test")
}

fn watch(doc: &str) -> Watched {
    Watched { docs: vec![doc.into()], ..Default::default() }
}

fn encoded(request: Request) -> Vec<u8> {
    kitchen_wire::encode_request(&me(), &request).encode_to_vec()
}

fn framed(message: &[u8]) -> Vec<u8> {
    let mut out = (message.len() as u32).to_be_bytes().to_vec();
    out.extend_from_slice(message);
    out
}

#[tokio::test(flavor = "multi_thread")]
async fn a_closed_session_stops_its_calls() {
    let s = serve("closed").await;
    let digest: [u8; 32] = s.options.certificate_sha256.as_slice().try_into().unwrap();
    let config = wtransport::ClientConfig::builder()
        .with_bind_address("0.0.0.0:0".parse().unwrap())
        .with_server_certificate_hashes([wtransport::tls::Sha256Digest::new(digest)])
        .build();
    let endpoint = wtransport::Endpoint::client(config).unwrap();
    let session = endpoint.connect(s.options.url.clone()).await.unwrap();
    let (mut send, mut recv) = session.open_bi().await.unwrap().await.unwrap();
    let hello = serde_json::to_vec(&WebHello::Token { token: s.token.clone() }).unwrap();
    send.write_all(&framed(&hello)).await.unwrap();
    let mut welcome = [0u8; 4];
    recv.read_exact(&mut welcome).await.unwrap();

    let (mut send, _recv) = session.open_bi().await.unwrap().await.unwrap();
    let view = Request::SourceView { view: SourceView::default() };
    send.write_all(&framed(&encoded(view))).await.unwrap();
    until("the view begins", || s.runtime.viewing.load(Ordering::SeqCst)).await;
    assert!(!s.runtime.stopped.load(Ordering::SeqCst));
    session.close(wtransport::VarInt::from_u32(0), b"gone");
    until("the view stops", || s.runtime.stopped.load(Ordering::SeqCst)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn a_subscription_ends_with_either_side() {
    let s = serve("ends").await;
    let (options, token) = (s.options.clone(), s.token.clone());
    let remote = tokio::task::spawn_blocking(move || Remote::connect(&options, &token).unwrap()).await.unwrap();

    // The runtime's side ends it
    let mut short = remote.subscribe(&me(), watch("short")).unwrap();
    assert_eq!(short.next().await.unwrap().sequence, 1);
    assert_eq!(short.next().await.unwrap().sequence, 2);
    assert!(short.next().await.is_none());
    assert!(matches!(remote.subscribe(&me(), watch("none")), Err(RuntimeError::NotFound(_))));

    // The subscriber drops it; then the whole session goes
    let events = remote.subscribe(&me(), watch("doc-1")).unwrap();
    assert!(!s.runtime.unwatched());
    drop(events);
    until("the runtime hears that nobody watches", || s.runtime.unwatched()).await;
    let mut events = remote.subscribe(&me(), watch("doc-2")).unwrap();
    assert!(events.next().await.is_some());
    assert!(!s.runtime.unwatched());
    drop(remote);
    until("a session's subscriptions end with it", || s.runtime.unwatched()).await;
}

/// POSTs `body`, over HTTP/2 or HTTP/1.1.
async fn post(
    s: &Served,
    http2: bool,
    path: &str,
    content_type: &str,
    body: Vec<u8>,
) -> hyper::Response<hyper::body::Incoming> {
    let io = TokioIo::new(tokio::net::TcpStream::connect(&s.addr).await.unwrap());
    let request = hyper::Request::post(format!("http://{}{path}", s.addr))
        .header("content-type", content_type)
        .header("host", &s.addr)
        .header("authorization", format!("Bearer {}", s.token))
        .body(Full::new(Bytes::from(body)))
        .unwrap();
    if http2 {
        let (mut sender, connection) = hyper::client::conn::http2::handshake(TokioExecutor::new(), io).await.unwrap();
        tokio::spawn(connection);
        sender.send_request(request).await.unwrap()
    } else {
        let (mut sender, connection) = hyper::client::conn::http1::handshake(io).await.unwrap();
        tokio::spawn(connection);
        sender.send_request(request).await.unwrap()
    }
}

/// A message with gRPC's and Connect's prefix.
fn prefixed(message: &[u8]) -> Vec<u8> {
    let mut out = vec![0];
    out.extend(framed(message));
    out
}

/// The whole frames of a body: (flags, message).
fn frames(mut body: &[u8]) -> Vec<(u8, Vec<u8>)> {
    let mut out = Vec::new();
    while body.len() >= 5 {
        let end = 5 + u32::from_be_bytes(body[1..5].try_into().unwrap()) as usize;
        if body.len() < end {
            break;
        }
        out.push((body[0], body[5..end].to_vec()));
        body = &body[end..];
    }
    out
}

async fn answered(response: hyper::Response<hyper::body::Incoming>) -> Vec<(u8, Vec<u8>)> {
    frames(&response.into_body().collect().await.unwrap().to_bytes())
}

fn sequence(message: &[u8]) -> u64 {
    match kitchen_wire::parse_answer(message).unwrap() {
        Ok(Answer::Event { event }) => event.sequence,
        other => panic!("{other:?}"),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn events_come_over_grpc_grpc_web_and_connect() {
    let s = serve("protocols").await;
    let short = || prefixed(&encoded(Request::Subscribe { watch: watch("short") }));

    // gRPC: a message per event, the status in the trailers
    let response = post(&s, true, WATCH_PATH, "application/grpc", short()).await;
    assert_eq!(response.headers()["content-type"], "application/grpc+proto");
    let body = response.into_body().collect().await.unwrap();
    assert_eq!(body.trailers().unwrap()["grpc-status"], "0");
    let got: Vec<u64> = frames(&body.to_bytes()).iter().map(|(_, m)| sequence(m)).collect();
    assert_eq!(got, [1, 2]);

    // gRPC-Web: the trailers as the last frame
    let got = answered(post(&s, false, WATCH_PATH, "application/grpc-web+proto", short()).await).await;
    assert_eq!((sequence(&got[0].1), sequence(&got[1].1)), (1, 2));
    assert_eq!((got.len(), got[2].0, got[2].1.as_slice()), (3, 0x80, b"grpc-status: 0\r\n".as_slice()));

    // Connect with JSON: the end as a last frame
    let json = br#"{"caller": {"by": "ana", "via": "curl"}, "subscribe": {"docs": ["short"]}}"#;
    let got = answered(post(&s, false, WATCH_PATH, "application/connect+json", prefixed(json)).await).await;
    let event: serde_json::Value = serde_json::from_slice(&got[1].1).unwrap();
    assert_eq!(event["event"]["doc"]["info"]["doc"], "short", "{event}");
    assert_eq!((got.len(), got[2].0, got[2].1.as_slice()), (3, 2, b"{}".as_slice()));

    // What the runtime refuses is in the one answer
    let none = prefixed(&encoded(Request::Subscribe { watch: watch("none") }));
    let got = answered(post(&s, false, WATCH_PATH, "application/connect+proto", none).await).await;
    assert!(matches!(kitchen_wire::parse_answer(&got[0].1).unwrap(), Err(RuntimeError::NotFound(_))));

    // Each method takes its own calls
    let response = post(&s, true, WATCH_PATH, "application/grpc", prefixed(&encoded(Request::Types))).await;
    assert_eq!(response.headers()["grpc-status"], "3");
    let subscribe = encoded(Request::Subscribe { watch: watch("short") });
    let response = post(&s, false, CALL_PATH, "application/proto", subscribe).await;
    let body = response.into_body().collect().await.unwrap().to_bytes();
    assert!(matches!(kitchen_wire::parse_answer(&body).unwrap(), Err(RuntimeError::Unsupported(_))));
    let response = post(&s, false, WATCH_PATH, "application/json", b"{}".to_vec()).await;
    assert_eq!(response.status(), StatusCode::UNSUPPORTED_MEDIA_TYPE);
}

#[tokio::test(flavor = "multi_thread")]
async fn events_come_as_they_happen_over_tcp_and_end_with_the_caller() {
    let s = serve("live").await;
    let subscribe = prefixed(&encoded(Request::Subscribe { watch: watch("doc-1") }));
    let mut response = post(&s, true, WATCH_PATH, "application/grpc", subscribe).await;
    let mut got = Vec::new();
    while frames(&got).len() < 2 {
        let frame = response.body_mut().frame().await.unwrap().unwrap();
        got.extend_from_slice(&frame.into_data().unwrap());
    }
    assert!(!s.runtime.unwatched(), "the stream stays open");
    drop(response);
    until("nobody watches", || s.runtime.unwatched()).await;
}
