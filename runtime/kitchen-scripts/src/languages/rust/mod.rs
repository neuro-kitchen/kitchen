//! Rust, as a plugin: its facts (`config.toml`), its outline (`outline.scm`), its server
//! (rust-analyzer) and formatter (rustfmt), and how it runs: ops compiled once per version
//! ([`build`], [`op`], the harness), Console cells ([`console`]), a file once ([`run`]). Its
//! toolchain is `rustc` (`crate::Tools`); its project is marked by `Cargo.toml`.

pub mod build;
pub(crate) mod console;
pub(crate) mod op;
pub(crate) mod run;

use super::servers::{Install, Tool};

/// Rust's server and formatter.
pub fn servers() -> Vec<Tool> {
    vec![
        Tool { name: "rust-analyzer", server_args: Some(&[]), install: Install::Rustup(&["rust-analyzer"]) },
        Tool { name: "rustfmt", server_args: None, install: Install::Rustup(&["rustfmt"]) },
    ]
}
