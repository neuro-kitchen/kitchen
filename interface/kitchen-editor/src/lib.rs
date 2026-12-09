//! The Code workspace the neuro-kitchen apps share. Code is how a user takes an app further than
//! it was written: a garnish statistic, a dspk operation, a lucem filter, each a script that
//! becomes a command (menus, search, an agent's tools) or a pipeline step with typed ports.
//!
//! - [`header`]: what a script says it is (`kitchen:` lines at its top).
//! - [`script`]: a script file.
//! - [`store`]: where the scripts are kept: files, or memory in the browser.
//! - [`run`]: running one: JSON in on stdin, its result as JSON on its last line, its errors read
//!   back onto its own lines.
//! - [`cells`]: cell documents: a script with `%%` lines cut into cells the Console runs.
//! - [`changes`]: change tracking: changed lines marked git style, against the last save, the
//!   opening or the last commit, toggled on and off.
//! - [`complete`]: completions and hover help from the app's [`Vocabulary`] and the script's own
//!   names.
//! - [`console`]: the Console: cells tried on the app's tables, and the variables.
//! - [`panels`]: the pinned group (Console, Variables, Output, Problems) any workspace docks.
//! - [`table_code`]: code on the table shown: Python, Rust or SQL steps, kept and exported.
//! - [`external`]: the script in an external editor (VS Code, Zed, PyCharm…), and the file
//!   followed while it is edited there.
//! - [`keys`]: the workspace's own keys (`[code]` in `keybindings.toml`), bound only over it.
//! - [`workspace`]: the workspace: scripts tree, editor, run panel ([`CodeWorkspace`]).
//!
//! It was kitchen-shell's Scripts workspace, and lucem's Code workspace beside it; one crate now,
//! so every app gets the same one.

// GPUI's derive macros name `gpui`; through the kit, that is gpui-kit
extern crate gpui_kit as gpui;

pub mod cells;
pub mod changes;
pub mod complete;
pub mod console;
pub mod external;
/// The user's editor for "Open in editor" (Programs › Language servers › Editor).
pub mod editor_choice;
pub mod header;
pub mod inline_lsp;
pub mod keys;
#[cfg(not(target_arch = "wasm32"))]
pub mod language_servers;
/// A language's comment, cells and outline, from its plugin (kitchen-scripts `languages`).
pub mod languages;
#[cfg(not(target_arch = "wasm32"))]
pub mod language_servers_page;
pub mod line_ops;
pub mod lsp;
pub mod panels;
/// ruff and ty on save: the Python plugin's (kitchen-scripts `languages::python::check`).
pub use kitchen_scripts::languages::python::check as python_check;
pub mod python_tools;
pub mod run;
pub mod script;
pub mod store;
#[cfg(not(target_arch = "wasm32"))]
/// Type stubs for a scripts folder: the Python plugin's (`languages::python::stubs`).
pub use kitchen_scripts::languages::python::stubs;
#[cfg(not(target_arch = "wasm32"))]
pub mod table_code;
#[cfg(not(target_arch = "wasm32"))]
pub mod table_variables;
pub mod workspace;

pub use changes::{ChangeBase, ChangeTracking};
pub use complete::{Entry, EntryKind, Vocabulary};
pub use console::{ConsoleEvent, ConsoleHost, ConsoleView, Source, language_chip, language_label};
pub use external::ExternalEditor;
pub use header::{Port, ScriptMeta};
/// What a Console host speaks.
pub use kitchen_scripts::{ColumnFile, Sent, Variable, Variables};
pub use panels::{PinnedPanel, VariablesView};
pub use run::{AsyncRunner, RunOutput, Runner, default_runner, script_errors};
pub use script::Script;
pub use store::{FileStore, MemoryStore, ScriptStore};
#[cfg(not(target_arch = "wasm32"))]
pub use table_code::{TableCode, TableCodeEvent, TableCodeHost, TableLanguage, TableStep};
#[cfg(not(target_arch = "wasm32"))]
pub use table_variables::{TableVariables, TablesHost};
pub use workspace::{CodeEvent, CodeWorkspace, ContextFn, NodeSpec};
