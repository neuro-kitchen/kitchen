//! Panels written as scripts: a folder with a `panel.json` ([`Manifest`]) and a `main.js`, drawn
//! natively beside the app's own. An app gives [`Panels`] its runtime and the folders; each panel
//! becomes one of kitchen-shell's, with a tab, a place in the layout and a command:
//!
//! ```ignore
//! let host = kitchen_panels::Host::new(core.local().clone(), || "ana".into()).folder(folder).values(values);
//! self.panels = Some(kitchen_panels::Panels::open(host, &shell, cx));
//! ```
//!
//! - **What a script reaches** is the module `kitchen` ([`DECLARATIONS`]) and nothing else: no
//!   files, network, processes or clipboard. Its calls are the runtime API's, made as a client's
//!   (`panel:<id>`), and only those its `panel.json` lists.
//! - **What it cannot break**: calls are answered off the UI thread; a script that throws or loops
//!   for ever is stopped and its error shown in the panel; saving a file loads the panel again, and
//!   one that does not load leaves the last that did. The work is in the core, not in the panel.
//! - **[`check()`]** says what is wrong with a panel, with file and line, without opening the app;
//!   `kitchen-panels check <folder>` is the same as a program.
//!
//! The engine is gpui-shell, behind this crate: no type of it is in the API. In a browser the crate
//! is empty.

#![cfg(not(target_family = "wasm"))]
#![warn(missing_docs)]

// GPUI's derive macros name `gpui`; through the kit, that is gpui-kit
extern crate gpui_kit as gpui;

mod calls;
mod check;
mod convert;
mod engine;
mod folder;
mod manifest;
mod module;
mod new;
mod panels;
mod problem;
mod session;
mod values;
mod view;

pub use check::{Report, check, methods_from_json};
pub use engine::{draw_once, start, write_editor_files};
pub use manifest::{MAIN, MANIFEST, Manifest, Side};
pub use module::DECLARATIONS;
pub use new::new_panel;
pub use panels::{Host, Panels};
pub use problem::Problem;
pub use values::{Changed, ValueEvents, Values};
