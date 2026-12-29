//! The rules of the runtime API (`kitchen_client::conformance`) over WebTransport: the same runtime
//! as in process, served, reached by two people who may control and one who may only read. Once by a
//! `Remote`, once by a `Reconnecting`.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use kitchen_client::conformance::Reached;
use kitchen_client::{Local, Runtime};
use kitchen_network::auth::Authority;
use kitchen_network::pair::Permission;
use kitchen_server::{Http, ReconnectOptions, Reconnecting, Remote, RemoteOptions, Server, ServerOptions};

/// Serves `local` on a free loopback port from a thread of its own, and connects each with its token.
fn served(local: Arc<Local>, connect: impl Fn(&RemoteOptions, &str) -> Arc<dyn Runtime>) -> Reached {
    static SERVED: AtomicU64 = AtomicU64::new(0);
    let number = SERVED.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("kitchen-server-conformance-{}-{number}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let authority = Arc::new(Authority::open_or_create(&dir).unwrap());
    let token = |name: &str, permission| authority.enroll_token(name, permission).unwrap().1;
    let tokens = [token("ana", Permission::Control), token("ben", Permission::Control), token("cyd", Permission::Read)];
    let (tx, rx) = std::sync::mpsc::channel();
    let served = authority.clone();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        rt.block_on(async move {
            let options = ServerOptions { http: Http::Off, ..ServerOptions::loopback("conformance") };
            let server = Server::bind(options, served, local).unwrap();
            let certificate_sha256 = server.serve_info().certificate_sha256.clone();
            tx.send(RemoteOptions { url: server.url("127.0.0.1").unwrap(), certificate_sha256 }).unwrap();
            server.run().await;
        });
    });
    let options = rx.recv().unwrap();
    let [ana, ben, cyd] = tokens.map(|token| connect(&options, &token));
    let _ = std::fs::remove_dir_all(&dir);
    Reached { ana, ben, cyd: Some(cyd) }
}

fn over_webtransport(local: Arc<Local>) -> Reached {
    served(local, |options, token| Arc::new(Remote::connect(options, token).unwrap()))
}

fn coming_back(local: Arc<Local>) -> Reached {
    let connect = |options: &RemoteOptions, token: &str| -> Arc<dyn Runtime> {
        Arc::new(Reconnecting::connect(options, token, ReconnectOptions::default()).unwrap())
    };
    served(local, connect)
}

kitchen_client::conformance_tests!(over_webtransport);

mod reconnecting {
    kitchen_client::conformance_tests!(super::coming_back);
}
