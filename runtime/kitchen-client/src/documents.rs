//! Documents: the work people do (a sorting's curation, a session), kept by the runtime and not by
//! a screen ([standard §6.5](../../../standard/spec/06-runtime-api.md)). A screen, an agent and a
//! script send the same edits to the same document and are told of each other's; one of them may
//! close or crash, the work stays.
//!
//! An app gives its kinds ([`Kind`]: how one is opened, what an edit is); [`Documents`] keeps the
//! open ones, their revisions and who watches them.

use std::path::Path;

use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::calls::{Caller, RunState, RuntimeError};
use crate::feed::Reach;
use crate::runtime::Reply;

/// One of the app's own calls, described so that anyone (an agent too) can make it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Method {
    /// Its name in `app.call`.
    pub name: String,
    /// One line: what it does.
    pub summary: String,
    /// Whether it changes anything: a caller that may only read is refused it.
    pub changes: bool,
    /// Whether it starts a run: its answer is `{"run": id}`, at once, and the run is watched and
    /// cancelled like any other (`run.watch`, `run.cancel`, a subscription).
    #[serde(default)]
    pub starts_run: bool,
    /// The JSON Schema of its body.
    pub takes: Value,
    /// The JSON Schema of its answer; of one that starts a run, what its record's metrics say.
    pub gives: Value,
}

/// A kind of document, described.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DocKind {
    /// Its name (`curation`).
    pub kind: String,
    /// One line: what it is.
    pub summary: String,
    /// The JSON Schema of one edit.
    pub edit: Value,
    /// The JSON Schema of the body.
    pub body: Value,
}

/// Where an open document is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocInfo {
    /// Its id: the same for everyone while it is open.
    pub doc: String,
    /// Its kind.
    pub kind: String,
    /// Its file or folder, as it was opened.
    pub path: String,
    /// One more with every change (an apply, an undo, a redo, a discard); a save does not change it.
    pub revision: u64,
    /// Whether a save would write something new.
    pub unsaved: bool,
    /// Whether there is something to undo.
    pub can_undo: bool,
    /// Whether there is something to redo.
    pub can_redo: bool,
}

/// An open document.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DocState {
    /// Where it is.
    pub info: DocInfo,
    /// What it holds, as its kind's schema says.
    pub body: Value,
}

/// Something that changed, for a subscriber.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// From 1, one more with each event of this subscription.
    pub sequence: u64,
    /// What changed.
    #[serde(flatten)]
    pub change: Change,
}

/// What an [`Event`] tells.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "changed", rename_all = "snake_case")]
pub enum Change {
    /// A document.
    Doc {
        /// Where it is now.
        info: DocInfo,
        /// Who changed it.
        by: Caller,
        /// The edits just applied; none for an undo, a discard, a save or a subscription's first
        /// event: read the document.
        #[serde(default)]
        edits: Vec<Value>,
        /// Per edit, what it made (a merge: the new unit's id), as [`crate::Answer::Applied`] has
        /// it; none when there are no edits.
        #[serde(default)]
        made: Vec<Value>,
        /// It is no longer open.
        #[serde(default)]
        closed: bool,
    },
    /// A run.
    Run {
        /// Its id.
        run: String,
        /// Where it is.
        state: RunState,
    },
    /// The overview of a signal ([`crate::Overview`]): at first, as parts of it are built, and when
    /// it is whole.
    Overview {
        /// Which of the subscription's overviews, from 0.
        of: u32,
        /// How far it is.
        #[serde(flatten)]
        state: crate::OverviewState,
    },
    /// The subscriber was too slow, or its connection was lost for a while: events were left out;
    /// read again what is watched.
    Missed {
        /// How many. 0 after a lost connection, when nobody counted: where each thing is now comes
        /// next, and a document not told of again is no longer open.
        events: u64,
    },
}

/// A kind of document an app has.
pub trait Kind: Send + Sync {
    /// Its name, its edits, its body.
    fn describe(&self) -> DocKind;

    /// Opens the one at `path`, as last saved.
    fn open(&self, path: &Path) -> Reply<Box<dyn Document>>;
}

/// One open document. Never called from two threads at once: [`Documents`] keeps the order.
pub trait Document: Send {
    /// What it holds.
    fn body(&self) -> Reply<Value>;

    /// Applies `edits` together, or none of them, as made by `caller`; per edit, what it made. An
    /// edit that no longer makes sense (a unit merged away meanwhile) is refused, saying why.
    fn apply(&mut self, caller: &Caller, edits: &[Value]) -> Reply<Vec<Value>>;

    /// [`Self::apply`], knowing what the caller may name: with [`Reach::Clients`], a kind whose
    /// edits hold paths refuses those that [`crate::for_clients`] refuses.
    fn apply_by(&mut self, caller: &Caller, reach: Reach, edits: &[Value]) -> Reply<Vec<Value>> {
        let _ = reach;
        self.apply(caller, edits)
    }

    /// Takes the last [`Self::apply`] back, whole; false with nothing to undo.
    fn undo(&mut self) -> bool;

    /// Puts back what was undone last; false with nothing to redo.
    fn redo(&mut self) -> bool;

    /// (something to undo, something to redo)
    fn history(&self) -> (bool, bool);

    /// Whether a save would write something new.
    fn unsaved(&self) -> bool;

    /// Writes it where it is kept. Refused with `conflict` when the file was changed by something
    /// else since it was read.
    fn save(&mut self) -> Reply<()>;

    /// Throws the unsaved edits away: it holds what its file holds now, with nothing to undo or to
    /// redo. When it cannot, nothing is changed.
    fn discard(&mut self) -> Reply<()> {
        Err(RuntimeError::Unsupported("this kind of document cannot discard its edits: undo them".into()))
    }
}
