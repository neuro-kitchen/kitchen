//! One Console per project, shared by every view that shows it (the Code workspace's Console,
//! the table view's): one Python process, one set of variables, one place that checks each
//! language's program. Each view keeps its own history (plan 66 row 6, the user 2026-12-09).

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

use crate::console::{CellOutput, Console, Stop, Variables};

/// The project's Console, cheap to clone: every clone is the same Console.
#[derive(Clone)]
pub struct Session {
    console: Arc<Mutex<Console>>,
    stops: [Stop; 2],
    dir: PathBuf,
}

impl Session {
    /// The Console of the project in `folder` (its Python is the project's), its files in `dir`.
    pub fn new(folder: &Path, dir: &Path) -> Self {
        let console = Console::new(folder, dir);
        let stops = console.stops();
        Self { console: Arc::new(Mutex::new(console)), stops, dir: dir.to_path_buf() }
    }

    /// The Console's files.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    fn console(&self) -> MutexGuard<'_, Console> {
        self.console.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Runs a cell of language `id` (`python`, `rust`, `sql`), blocking: run it off the UI thread.
    /// A cell another view runs meanwhile waits its turn.
    pub fn run(&self, id: &str, code: &str, variables: &dyn Variables) -> CellOutput {
        self.console().run_cell(id, code, variables)
    }

    /// Whether cells of language `id` can run here, else what is missing (blocking).
    pub fn can_run(&self, id: &str) -> Result<(), String> {
        self.console().can_run(id)
    }

    /// Whether the project's Python has pandas or polars ([`Console::has_frames`]).
    pub fn has_frames(&self) -> Result<(), String> {
        self.console().has_frames()
    }

    /// Stops the cell that runs, whichever view started it (not blocked by the run itself).
    pub fn stop(&self) {
        for s in &self.stops {
            s.stop();
        }
    }

    /// Stops, and forgets what Python holds (blocking).
    pub fn reset(&self) {
        self.stop();
        self.console().reset();
    }

    /// Whether two handles are the same Console.
    pub fn same(&self, other: &Session) -> bool {
        Arc::ptr_eq(&self.console, &other.console)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Nothing;

    impl Variables for Nothing {
        fn list(&self) -> Vec<crate::Variable> {
            Vec::new()
        }
        fn column(&self, _: &str, _: &str) -> Result<crate::ColumnFile, String> {
            Err("none".into())
        }
    }

    /// Two views on one session run in one Console; a language that does not exist says so,
    /// nothing is tried.
    #[test]
    fn views_share_one_console_and_unknown_languages_say_so() {
        let dir = std::env::temp_dir().join(format!("kitchen-session-{}", std::process::id()));
        let a = Session::new(&dir, &dir.join("console"));
        let b = a.clone();
        assert!(a.same(&b));
        assert!(!a.same(&Session::new(&dir, &dir.join("other"))));
        let out = b.run("cobol", "DISPLAY 1", &Nothing);
        assert!(out.error.unwrap().contains("cobol"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
