//! The runtime API from a browser page ([standard §6](../../../standard/spec/06-runtime-api.md),
//! decision 0017), compiled for WebAssembly:
//!
//! - [`page`]: the page's link to a runtime, a [`kitchen_client::Runtime`]: the server that
//!   served the page over WebTransport (Connect over `fetch` where UDP is blocked), pairing with a
//!   code or coming back with a token; or the page's own engine worker.
//! - `returning`: that link, coming back by itself when the connection is lost (a server started
//!   again, a computer that slept).
//! - `sign_in`: a page signs in to its server: the link's code, the kept token, else the app's
//!   form (or `prompt()`).
//! - [`worker`]: the engine worker's side, an app's own runtime answering the same calls (plain
//!   Rust, so it is tested natively too).
//! - `web/`: the JavaScript a page ships with it: `kitchen-transport.js` (WebTransport for the
//!   link), `files.js` (picking files and folders, drops), `engine-worker.js` (the module
//!   worker that loads an app's engine), `helpers.js` and `helper-worker.js` (the engine's
//!   background work on the device's other cores, when it names a helper module), `isolate-sw.js`
//!   (cross-origin isolation where a host cannot send the headers, for a build with threads).
//! - `web/start/`: the start page every app shares (its look from the app's `app.json`), and
//!   `stage.sh`, which puts it and the compressed files into an app's built web folder.
//!
//! On other targets only [`worker`] is here.

pub mod worker;

#[cfg(any(test, target_family = "wasm"))]
mod reconnect;

#[cfg(target_family = "wasm")]
pub mod returning;

#[cfg(target_family = "wasm")]
pub mod page;

#[cfg(target_family = "wasm")]
pub mod sign_in;

#[cfg(all(target_family = "wasm", feature = "check"))]
mod check;

/// Locks without waiting on the page's main thread (which may not wait): held for an instant.
#[cfg(any(test, target_family = "wasm"))]
pub(crate) fn lock<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    loop {
        match mutex.try_lock() {
            Ok(guard) => return guard,
            Err(std::sync::TryLockError::Poisoned(e)) => return e.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => std::hint::spin_loop(),
        }
    }
}
