//! `kitchen-mcp`: a runtime as an MCP server, so that an agent works with an app that has no
//! window open.
//!
//! - [`RuntimeTools`]: the tools of any [`kitchen_client::Runtime`], made from what it says of
//!   itself: its kinds of document, its methods, its ops. Nothing is written per app.
//! - [`McpServer`]: the protocol over any [`Tools`], served by [`serve_io`] over a byte stream or
//!   by [`serve_stdio`] over this program's stdin and stdout. kitchen-chat serves an app's
//!   commands with it.
//!
//! Over stdio, stdout is the protocol's: the program writes its logs to stderr.

#![warn(missing_docs)]

pub mod runtime;
mod schema;
pub mod server;

pub use runtime::RuntimeTools;
pub use server::{Answering, Failed, McpServer, ToolInfo, Tools, serve_io, serve_stdio, tool_name};
