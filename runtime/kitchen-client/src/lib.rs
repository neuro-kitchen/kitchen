//! The runtime API's client side ([standard §6](../../../standard/spec/06-runtime-api.md)): the calls
//! as data ([`Request`], [`Answer`], made by a [`Caller`]), anything that answers them
//! ([`Runtime`]), and the in-process runtime ([`Local`]) an app's view-models use with no
//! encoding and no network.
//!
//! A view-model, the Python package, a generated page and an agent all reach the runtime through a
//! [`Runtime`]: in the app it is [`Local`]; across the network it is a connection to a server
//! (WebTransport, or Connect as the fallback: step 4c and 4d), which carries the same messages.

pub mod calls;
#[cfg(not(target_family = "wasm"))]
mod clients;
#[cfg(not(target_family = "wasm"))]
pub mod local;
pub mod runtime;
pub mod tables;

pub use calls::{
    Answer, Caller, OpsFilter, PreviewOutput, Request, ResultsFilter, RunState, RuntimeError, Source, SourceEntry,
    Target,
};
#[cfg(not(target_family = "wasm"))]
pub use clients::{for_clients, inside, new_for_clients};
#[cfg(not(target_family = "wasm"))]
pub use local::{Cancel, Job, Local, MAX_REGION_BYTES, Produced, Runner};
pub use runtime::{Reply, Runtime};
pub use tables::{TableColumn, TableInfo, TableRows};
