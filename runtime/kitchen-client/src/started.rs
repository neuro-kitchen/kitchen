//! What an app's own call starts when it takes long: a run like any other, queued on the same
//! workers, watched, cancelled and recorded, answered at once with its id
//! ([`crate::Method::starts_run`]).

use std::any::Any;
use std::collections::BTreeMap;

use kitchen_contract::ParamValue;
use serde_json::Value;

use crate::calls::Caller;
use crate::cancel::Cancel;
use crate::local::Produced;

/// A run's work, on a compute worker: told whether to stop, and telling how it goes.
pub(crate) type Task = Box<dyn FnOnce(&Cancel, &mut dyn FnMut(Told)) -> Result<Made, String> + Send>;

/// What a run tells while it works. Whoever watches it hears of its pieces
/// ([`crate::RunState::Running`]); the rest is for the program the runtime is in, which shows it
/// ([`crate::Local::told`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Told {
    /// Pieces done, of pieces.
    Pieces {
        /// Pieces done.
        done: usize,
        /// Pieces in all.
        pieces: usize,
    },
    /// What it does now, in one line.
    Doing(String),
    /// Stage `step` of `steps` (from 1) began.
    Stage {
        /// Which, from 1.
        step: usize,
        /// How many there are.
        steps: usize,
        /// Its name.
        name: String,
    },
    /// A line of its log.
    Log(String),
}

/// A run as it was asked for, for the program the runtime is in ([`crate::Local::run_of`]).
#[derive(Clone, Debug, PartialEq)]
pub struct RunOf {
    /// The operation, `pipeline`, or the app's call that started it.
    pub op: String,
    /// What it was asked.
    pub params: BTreeMap<String, ParamValue>,
    /// Who started it, and through what.
    pub caller: Caller,
}

/// What [`crate::Runner::app_start`] gives: what the run's record says it was asked, and its work.
pub struct AppRun {
    pub(crate) params: BTreeMap<String, ParamValue>,
    pub(crate) task: Task,
}

impl AppRun {
    /// A run that does `task`: told whether to stop, and telling (done, pieces). A task that ends
    /// after it was told to stop is recorded as cancelled, whatever it gives.
    pub fn new(
        task: impl FnOnce(&Cancel, &mut dyn FnMut(usize, usize)) -> Result<Made, String> + Send + 'static,
    ) -> Self {
        Self::telling(move |cancel, tell| task(cancel, &mut |done, pieces| tell(Told::Pieces { done, pieces })))
    }

    /// [`Self::new`], for a task that also says what it does, its stages, its log.
    pub fn telling(task: impl FnOnce(&Cancel, &mut dyn FnMut(Told)) -> Result<Made, String> + Send + 'static) -> Self {
        Self { params: BTreeMap::new(), task: Box::new(task) }
    }

    /// With what it was asked, for its record.
    pub fn with(mut self, name: impl Into<String>, value: ParamValue) -> Self {
        self.params.insert(name.into(), value);
        self
    }
}

/// What a run made.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Made {
    /// The outputs the runtime keeps in its store, each identified by its content.
    pub outputs: Vec<Produced>,
    /// What else its record says, by name: the file it wrote where the app keeps such files, how
    /// much was found.
    pub metrics: BTreeMap<String, Value>,
}

impl Made {
    /// Nothing for the store.
    pub fn nothing() -> Self {
        Self::default()
    }

    /// Saying `value` as `name`.
    pub fn with(mut self, name: impl Into<String>, value: impl Into<Value>) -> Self {
        self.metrics.insert(name.into(), value.into());
        self
    }
}

impl From<Vec<Produced>> for Made {
    fn from(outputs: Vec<Produced>) -> Self {
        Self { outputs, metrics: BTreeMap::new() }
    }
}

/// `work`, whose panic is its failure: the worker goes on with the next run.
pub(crate) fn guarded(work: impl FnOnce() -> Result<Made, String>) -> Result<Made, String> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(work))
        .unwrap_or_else(|panic| Err(format!("it failed inside the app: {}", said(&*panic))))
}

fn said(panic: &(dyn Any + Send)) -> &str {
    let text = panic.downcast_ref::<&str>().copied();
    text.or_else(|| panic.downcast_ref::<String>().map(String::as_str)).unwrap_or("it did not say why")
}
