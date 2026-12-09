//! The process's servers: one per tool and folder, started on first use and kept while it runs.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::LspClient;

/// The servers of a process, one per tool and folder (started on first use, kept while it runs).
#[derive(Default)]
pub struct Servers {
    running: HashMap<(&'static str, PathBuf), Arc<LspClient>>,
    /// Folders a server would not start in (not tried again).
    failed: Vec<(&'static str, PathBuf)>,
}

impl Servers {
    /// The server `name` (`ty`, `ruff`, `rust-analyzer`) for `root`, started with `program args`.
    pub fn get(&mut self, name: &'static str, program: &Path, args: &[&str], root: &Path) -> Option<Arc<LspClient>> {
        let key = (name, root.to_path_buf());
        if let Some(c) = self.running.get(&key) {
            return Some(c.clone());
        }
        if self.failed.contains(&key) {
            return None;
        }
        match LspClient::start(name, program, args, root) {
            Ok(c) => {
                self.running.insert(key, c.clone());
                Some(c)
            }
            Err(_) => {
                self.failed.push(key);
                None
            }
        }
    }
}
