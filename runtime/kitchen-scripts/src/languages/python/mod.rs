//! Python, as a plugin: its facts (`config.toml`), its outline (`outline.scm`), its servers (ty,
//! ruff), its checks on save ([`check`]: ruff and ty when their servers are off), its type stubs
//! ([`stubs`]), and how it runs: ops by a warm worker ([`worker`]), Console cells
//! ([`console`]), a file once ([`run`]), the check before a script is confirmed ([`probe`]).
//! Its toolchain is the project's Python environment (`crate::Tools::for_project`); its project
//! is marked by `pyproject.toml`.

pub mod check;
pub(crate) mod console;
pub(crate) mod interface;
pub(crate) mod probe;
pub(crate) mod run;
pub mod stubs;
pub mod worker;

use super::servers::{Install, Tool};

/// Python's servers: ty (types) and ruff (lint, format), each as a language server.
pub fn servers() -> Vec<Tool> {
    vec![
        Tool { name: "ty", server_args: Some(&["server"]), install: Install::Uv("ty") },
        Tool { name: "ruff", server_args: Some(&["server"]), install: Install::Uv("ruff") },
    ]
}
