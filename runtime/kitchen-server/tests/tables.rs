//! A table kept open by the runtime, read by rows over WebTransport as a screen reads it: the
//! description first, then only the rows on screen.

use std::path::Path;
use std::sync::Arc;

use kitchen_client::{Caller, Job, Local, Produced, Request, Runner, Runtime, RuntimeError, TableColumn, TableInfo};
use kitchen_contract::{Catalog, Type};
use kitchen_network::auth::Authority;
use kitchen_network::pair::Permission;
use kitchen_server::{Remote, RemoteOptions, Server, ServerOptions};

/// A table of 1000 rows whose "bytes" are the row numbers, one byte each (mod 256); `view`
/// `{"every": n}` keeps every n-th row.
struct Rows;

impl Runner for Rows {
    fn run(
        &self,
        _: &Job,
        _: &kitchen_client::Cancel,
        _: &mut dyn FnMut(usize, usize),
    ) -> Result<Vec<Produced>, String> {
        Err("no ops".into())
    }

    fn table_open(&self, _: &Path, path: &Path, _: serde_json::Value) -> Result<TableInfo, RuntimeError> {
        let column = TableColumn { name: "n".into(), dtype: "UInt64".into(), numeric: true, ..Default::default() };
        let name = path.file_name().unwrap().to_string_lossy().to_string();
        Ok(TableInfo { id: "t1".into(), name, rows: 1000, columns: vec![column], extra: serde_json::Value::Null })
    }

    fn table_range(
        &self,
        table: &str,
        _: &[String],
        start: u64,
        len: u64,
        view: &serde_json::Value,
    ) -> Result<(u64, Vec<u8>), RuntimeError> {
        if table != "t1" {
            return Err(RuntimeError::NotFound(format!("no open table {table}")));
        }
        let every = view.get("every").and_then(|v| v.as_u64()).unwrap_or(1);
        let rows: Vec<u64> = (0..1000).step_by(every as usize).collect();
        let total = rows.len() as u64;
        let end = (start + len).min(total);
        Ok((total, rows[start.min(end) as usize..end as usize].iter().map(|n| *n as u8).collect()))
    }
}

#[test]
fn a_table_is_read_by_rows_over_webtransport() {
    let dir = std::env::temp_dir().join(format!("kitchen-server-tables-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("rates.csv"), "n\n1\n").unwrap();
    let local = Arc::new(Local::new("garnish", Catalog::new([Type::new("table")]), &dir, Arc::new(Rows), 1).unwrap());
    let authority = Arc::new(Authority::open_or_create(&dir.join("authority")).unwrap());
    // Reading a table needs no control
    let (_, token) = authority.enroll_token("ana", Permission::Read).unwrap();
    let runtime: Arc<dyn Runtime> = local.clone();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build().unwrap();
        rt.block_on(async move {
            let server = Server::bind(ServerOptions::loopback("test"), authority, runtime).unwrap();
            tx.send(RemoteOptions {
                url: server.url("127.0.0.1").unwrap(),
                certificate_sha256: server.serve_info().certificate_sha256.clone(),
            })
            .unwrap();
            server.run().await;
        });
    });
    let remote = Remote::connect(&rx.recv().unwrap(), &token).unwrap();
    let me = Caller::new("ana", "page");

    let info = remote.open_table(&me, "rates.csv", serde_json::Value::Null).unwrap();
    assert_eq!((info.id.as_str(), info.name.as_str(), info.rows), ("t1", "rates.csv", 1000));
    assert_eq!(info, local.open_table(&me, "rates.csv", serde_json::Value::Null).unwrap());

    // The rows on screen, as the in-process runtime gives them
    let rows = remote.table_rows(&me, "t1", &[], 300, 5, serde_json::Value::Null).unwrap();
    assert_eq!((rows.start, rows.total, rows.ipc.as_slice()), (300, 1000, [44u8, 45, 46, 47, 48].as_slice()));
    assert_eq!(rows.ipc, local.table_rows(&me, "t1", &[], 300, 5, serde_json::Value::Null).unwrap().ipc);

    // A view that filters says how many rows it keeps; compressed on the wire, the same rows
    for compression in ["lz4", "zstd", "none"] {
        let ask = Request::TableRange {
            table: "t1".into(),
            columns: vec![],
            start: 0,
            len: 1000,
            view: serde_json::json!({ "every": 10 }),
            compression: compression.into(),
        };
        let kitchen_client::Answer::Rows { rows } = remote.call(&me, ask).unwrap() else { panic!("not rows") };
        assert_eq!((rows.total, rows.ipc.len(), rows.ipc[1], rows.compression.as_str()), (100, 100, 10, compression));
    }

    // A file outside the folder; a table nobody opened
    assert!(matches!(remote.open_table(&me, "../x.csv", serde_json::Value::Null), Err(RuntimeError::Forbidden(_))));
    assert!(matches!(remote.table_rows(&me, "t9", &[], 0, 1, serde_json::Value::Null), Err(RuntimeError::NotFound(_))));
    // The server's keys, and an export over a file that is there
    let hidden = remote.open_table(&me, ".garnish/authority/ca.key.pem", serde_json::Value::Null);
    assert!(matches!(hidden, Err(RuntimeError::Forbidden(_))));
    remote.close_table(&me, "t1").unwrap();
    let _ = std::fs::remove_dir_all(&dir);
}
