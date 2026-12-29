//! The runtime API's client side ([standard §6](../../../standard/spec/06-runtime-api.md)): the calls
//! as data ([`Request`], [`Answer`], made by a [`Caller`]), anything that answers them
//! ([`Runtime`]), and the in-process runtime ([`Local`]) an app's view-models use with no
//! encoding and no network.
//!
//! A view-model, the Python package, a generated page and an agent all reach the runtime through a
//! [`Runtime`]: in the app it is [`Local`]; across the network it is a connection to a server
//! (WebTransport, or Connect as the fallback: step 4c and 4d), which carries the same messages.
//!
//! The work people do is kept as [`Documents`] of the app's [`Kind`]s, and whoever watches is told
//! of changes through [`Events`]; a call no longer wanted is stopped with a [`Cancel`].

pub mod calls;
pub mod cancel;
#[cfg(not(target_family = "wasm"))]
mod clients;
#[cfg(all(feature = "conformance", not(target_family = "wasm")))]
pub mod conformance;
pub mod documents;
pub mod events;
mod feed;
pub mod host;
#[cfg(not(target_family = "wasm"))]
mod limit;
#[cfg(not(target_family = "wasm"))]
pub mod local;
#[cfg(not(target_family = "wasm"))]
mod runs;
pub mod runtime;
#[cfg(not(target_family = "wasm"))]
mod started;
pub mod tables;
pub mod views;

use std::sync::{Mutex, MutexGuard};

pub use calls::{
    Answer, Caller, OpsFilter, Overview, PreviewOutput, Processing, Request, ResultsFilter, RunState, RuntimeError,
    Source, SourceEntry, SourceView, Target, ViewBlock, Viewed, ViewedBlock, Watched,
};
pub use cancel::{Cancel, Cancelled};
#[cfg(not(target_family = "wasm"))]
pub use clients::{for_clients, inside, new_for_clients};
pub use documents::{Change, DocInfo, DocKind, DocState, Document, Event, Kind, Method};
pub use events::{EVENTS_WAITING, EventSender, Events};
pub use feed::Reach;
pub use host::Documents;
#[cfg(not(target_family = "wasm"))]
pub use limit::Limit;
#[cfg(not(target_family = "wasm"))]
pub use local::{Job, Local, MAX_REGION_BYTES, Produced, Runner};
pub use runtime::{Reply, Runtime};
#[cfg(not(target_family = "wasm"))]
pub use started::{AppRun, Made, RunOf, Told};
pub use tables::{TableColumn, TableInfo, TableRows};
pub use views::{OverviewState, TellOverview};

/// Locks `mutex`, also after a thread that held it panicked.
#[cfg(not(all(target_family = "wasm", target_feature = "atomics")))]
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|e| e.into_inner())
}

/// Locks `mutex`, also after a thread that held it panicked, without waiting: a page's main thread
/// may not wait, and tells events that a worker reads.
#[cfg(all(target_family = "wasm", target_feature = "atomics"))]
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    loop {
        match mutex.try_lock() {
            Ok(guard) => return guard,
            Err(std::sync::TryLockError::Poisoned(e)) => return e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => std::hint::spin_loop(),
        }
    }
}
