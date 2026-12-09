//! A language server for the open Python script (Settings › Python tools): ty's (`ty server`:
//! type problems as you type, hover with types and docs, completions from the installed packages,
//! go to definition) and ruff's (`ruff server`: lint problems). One server process per tool and
//! folder, spoken to in LSP over its stdin and stdout (JSON-RPC, `Content-Length` frames), the
//! whole text sent on each change. Its answers join the app's own: completions are the app's
//! vocabulary and the server's, hover and definitions the server's when it has them. Desktop only
//! (a browser runs no programs).
//!
//! - [`client`]: one running server, spoken to over its stdin and stdout.
//! - [`servers`]: the process's servers, one per tool and folder.
//! - [`provider`]: the editor's completions, hover and definitions over a server.

use std::path::Path;

mod client;
mod provider;
mod servers;

pub use client::{LspClient, diagnostics};
pub use provider::ServerProvider;
pub use servers::Servers;

/// A problem the server published: its line (1-based) and what it says.
pub type Problem = (usize, String);

/// The `file://` uri of `path`.
pub fn uri(path: &Path) -> String {
    let p = path.to_string_lossy().replace('\\', "/");
    if p.starts_with('/') { format!("file://{p}") } else { format!("file:///{p}") }
}

/// LSP's position (line, UTF-16 column) of byte `offset` in `text`.
pub fn position(text: &str, offset: usize) -> (u32, u32) {
    let before = &text[..offset.min(text.len())];
    let line = before.matches('\n').count() as u32;
    let start = before.rfind('\n').map_or(0, |i| i + 1);
    (line, before[start..].encode_utf16().count() as u32)
}

#[cfg(test)]
mod tests {
    use super::client::read_message;
    use super::*;
    use serde_json::json;

    #[test]
    fn frames_positions_and_diagnostics() {
        let body = r#"{"jsonrpc":"2.0","id":1,"result":null}"#;
        let framed = format!("Content-Length: {}\r\nContent-Type: x\r\n\r\n{body}", body.len());
        let msg = read_message(&mut std::io::Cursor::new(framed)).expect("one message");
        assert_eq!(msg["id"], 1);
        assert_eq!(position("ab\nαβc", 3 + 4), (1, 2), "UTF-16 columns");
        let d = json!([{"range": {"start": {"line": 4, "character": 0}}, "severity": 1, "code": "unresolved-reference",
                        "message": "Name `x` used when not defined"}]);
        assert_eq!(diagnostics(&d), vec![(5, "error[unresolved-reference] Name `x` used when not defined".into())]);
        assert_eq!(uri(Path::new("/s/a.py")), "file:///s/a.py");
    }
}
