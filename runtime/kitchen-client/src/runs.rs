//! The runs of a [`Local`], for the program it is in: every one of them, whoever started it
//! ([`Local::watch_runs`]), what it was asked ([`Local::run_of`]) and what it says while it works
//! ([`Local::told`]).

use std::collections::VecDeque;

use kitchen_contract::RunRecord;

use crate::calls::{Caller, RunState, RuntimeError};
use crate::cancel::Cancel;
use crate::documents::Change;
use crate::events::{EVENTS_WAITING, Events};
use crate::feed::Watcher;
use crate::local::Local;
use crate::lock;
use crate::runtime::Reply;
use crate::started::{RunOf, Told};

/// Stages and lines of a run's log kept for a program that looks at them later.
const TOLD_KEPT: usize = 1000;

/// A run this runtime started.
pub(crate) struct Entry {
    pub state: RunState,
    pub cancel: Cancel,
    of: RunOf,
    /// What it does now, as it said last.
    doing: Option<String>,
    /// The stages and lines it told last, and how many it told before those.
    told: VecDeque<Told>,
    forgotten: u64,
}

impl Entry {
    pub fn new(record: &RunRecord, state: RunState, cancel: Cancel) -> Self {
        let caller = Caller { by: record.by.clone(), via: record.via.clone() };
        let of = RunOf { op: record.op.id.clone(), params: record.params.clone(), caller };
        Self { state, cancel, of, doing: None, told: VecDeque::new(), forgotten: 0 }
    }

    pub fn tell(&mut self, told: Told) {
        if let Told::Doing(line) = told {
            self.doing = Some(line);
            return;
        }
        self.told.push_back(told);
        if self.told.len() > TOLD_KEPT {
            self.told.pop_front();
            self.forgotten += 1;
        }
    }
}

impl Local {
    /// Where run `run` is.
    pub(crate) fn run_state(&self, run: &str) -> Reply<RunState> {
        if let Some(e) = lock(&self.runs).get(run) {
            return Ok(e.state.clone());
        }
        let record = self.store().run(run).map_err(|_| RuntimeError::NotFound(format!("no run {run}")))?;
        Ok(RunState::Ended { record: Box::new(record) })
    }

    /// Every run of this runtime, whoever starts it: those in progress first, then each change, and
    /// each time one tells something ([`Self::told`]). A client watches the runs it knows of
    /// instead ([`crate::Watched::runs`]).
    pub fn watch_runs(&self) -> Events {
        let (sender, events) = Events::channel(EVENTS_WAITING);
        let watcher = Watcher::of_runs(sender);
        {
            // With the runs locked: what changes after this is told after it
            let runs = lock(&self.runs);
            self.feed.join(watcher.clone());
            for (run, entry) in runs.iter().filter(|(_, e)| matches!(e.state, RunState::Running { .. })) {
                self.feed.first(&watcher, Change::Run { run: run.clone(), state: entry.state.clone() });
            }
        }
        self.feed.tell();
        events
    }

    /// What run `run` was asked, and by whom; `None`: this runtime has not started it.
    pub fn run_of(&self, run: &str) -> Option<RunOf> {
        lock(&self.runs).get(run).map(|e| e.of.clone())
    }

    /// The stages and lines run `run` told after the first `seen`, then what it does now; and how
    /// many it has told: `seen` for the next time (0 at first).
    pub fn told(&self, run: &str, seen: u64) -> (Vec<Told>, u64) {
        let runs = lock(&self.runs);
        let Some(e) = runs.get(run) else { return (Vec::new(), seen) };
        let new = e.told.iter().skip(seen.saturating_sub(e.forgotten) as usize).cloned();
        let told = new.chain(e.doing.clone().map(Told::Doing)).collect();
        (told, e.forgotten + e.told.len() as u64)
    }
}
