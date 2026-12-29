//! A document whose kind takes its time holds up nobody but its own callers.

use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use kitchen_client::{Caller, Change, DocKind, Document, Documents, Kind, Reach, Reply, RuntimeError, Watched};
use serde_json::{Value, json};

/// A count. Opening `slow` and saving wait for a word on `go`.
struct Counts {
    begun: Mutex<Sender<()>>,
    go: Arc<Mutex<Receiver<()>>>,
}

struct Count {
    n: u64,
    begun: Sender<()>,
    go: Arc<Mutex<Receiver<()>>>,
}

impl Kind for Counts {
    fn describe(&self) -> DocKind {
        DocKind { kind: "count".into(), summary: "A count".into(), edit: json!({}), body: json!({}) }
    }

    fn open(&self, path: &Path) -> Reply<Box<dyn Document>> {
        let begun = self.begun.lock().unwrap().clone();
        match path.to_str() {
            Some("/slow") => {
                begun.send(()).unwrap();
                self.go.lock().unwrap().recv().unwrap();
            }
            Some("/broken") => return Err(RuntimeError::Io("broken".into())),
            _ => {}
        }
        Ok(Box::new(Count { n: 0, begun, go: self.go.clone() }))
    }
}

impl Document for Count {
    fn body(&self) -> Reply<Value> {
        Ok(json!(self.n))
    }

    fn apply(&mut self, _: &Caller, edits: &[Value]) -> Reply<Vec<Value>> {
        self.n += edits.len() as u64;
        Ok(vec![Value::Null; edits.len()])
    }

    fn undo(&mut self) -> bool {
        false
    }

    fn redo(&mut self) -> bool {
        false
    }

    fn history(&self) -> (bool, bool) {
        (false, false)
    }

    fn unsaved(&self) -> bool {
        false
    }

    fn save(&mut self) -> Reply<()> {
        self.begun.send(()).unwrap();
        self.go.lock().unwrap().recv().unwrap();
        Ok(())
    }
}

#[test]
fn a_slow_open_or_save_holds_up_only_its_own_document() {
    let (begun, begins) = channel();
    let (go, goes) = channel();
    let kind = Counts { begun: Mutex::new(begun), go: Arc::new(Mutex::new(goes)) };
    let documents = Documents::new([Arc::new(kind) as Arc<dyn Kind>]);
    let me = Caller::new("ana", "test");
    let open = |path: &str| documents.open(&me, "count", Path::new(path), path, true);
    let quick = open("/quick").unwrap().info;

    std::thread::scope(|s| {
        // Two open the same one while it is slow: it is opened once
        let first = s.spawn(|| open("/slow").unwrap().info);
        begins.recv_timeout(Duration::from_secs(20)).unwrap();
        let second = s.spawn(|| open("/slow").unwrap().info);
        documents.apply(&me, &quick.doc, vec![json!(1)], None).unwrap();
        assert_eq!(documents.docs(Reach::Everything).len(), 1, "not open yet");
        go.send(()).unwrap();
        let (first, second) = (first.join().unwrap(), second.join().unwrap());
        assert_eq!(first.doc, second.doc);

        // A save, meanwhile: everyone else goes on, and can begin to watch it
        let (all, by) = (&documents, &me);
        let saving = s.spawn(move || all.save(by, &first.doc).unwrap());
        begins.recv_timeout(Duration::from_secs(20)).unwrap();
        documents.apply(&me, &quick.doc, vec![json!(1)], None).unwrap();
        assert_eq!(documents.docs(Reach::Everything).len(), 2);
        let watch = Watched { all_docs: true, ..Default::default() };
        let events = documents.subscribe(watch, Reach::Everything).unwrap();
        let firsts = [events.try_recv().unwrap(), events.try_recv().unwrap()];
        assert!(firsts.iter().all(|e| matches!(&e.change, Change::Doc { .. })));
        go.send(()).unwrap();
        saving.join().unwrap();
        assert!(events.recv_timeout(Duration::from_secs(20)).is_some(), "the save");
    });

    // One that cannot be opened leaves nothing behind
    assert!(matches!(open("/broken"), Err(RuntimeError::Io(_))));
    assert!(matches!(open("/broken"), Err(RuntimeError::Io(_))));
    assert_eq!(documents.docs(Reach::Everything).len(), 2);
}
