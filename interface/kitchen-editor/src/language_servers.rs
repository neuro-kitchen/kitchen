//! The language servers Code uses, and their health (as `hx --health`): for each language its
//! server and formatter, where each is, its version, and whether the server answers. Programs ›
//! Language servers shows them with Install (a job with its log) and Check; Code says so when
//! a script's server is missing. Each language plugin declares its own (kitchen-scripts
//! `languages::servers`: finding, versions and installing are there); an app or plugin registers
//! more with [`register`]. Whether a server answers is checked here, with the editor's LSP client.

use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::Duration;

use kitchen_scripts::languages::servers as adapters;
pub use kitchen_scripts::languages::servers::{Install, Tool, find, install};

/// A language Code knows: its file extension, server and formatter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Language {
    pub name: &'static str,
    pub extension: &'static str,
    pub tools: Vec<Tool>,
}

static REGISTERED: RwLock<Vec<Language>> = RwLock::new(Vec::new());

/// Adds `language` (an app's or plugin's), or more tools for one kitchen knows.
pub fn register(language: Language) {
    REGISTERED.write().unwrap_or_else(|e| e.into_inner()).push(language);
}

/// Every language: the plugins', then the registered ones (their tools joined to a known language).
pub fn languages() -> Vec<Language> {
    let mut all: Vec<Language> = kitchen_scripts::languages::all()
        .iter()
        .filter_map(|l| {
            let tools = adapters::of(&l.id);
            let extension = l.path_suffixes.first()?;
            (!tools.is_empty()).then(|| Language {
                name: l.name.as_str(),
                extension: extension.as_str(),
                tools,
            })
        })
        .collect();
    for l in REGISTERED.read().unwrap_or_else(|e| e.into_inner()).iter() {
        match all.iter_mut().find(|a| a.name == l.name) {
            Some(a) => {
                let more: Vec<Tool> = l.tools.iter().filter(|t| !a.tools.contains(t)).cloned().collect();
                a.tools.extend(more);
            }
            None => all.push(l.clone()),
        }
    }
    all
}

/// The language of a file extension.
pub fn language_of(extension: &str) -> Option<Language> {
    languages().into_iter().find(|l| l.extension == extension)
}

/// A tool's health.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Health {
    pub found: Option<PathBuf>,
    pub version: Option<String>,
    /// A server: whether it started and answered (`Err`: why not). Not a server: `None`.
    pub answers: Option<Result<(), String>>,
}

impl Health {
    /// ✓ or ✗ and why, in a few words.
    pub fn summary(&self) -> String {
        match (&self.found, &self.answers) {
            (None, _) => "✗ not found".into(),
            (Some(_), Some(Err(e))) => format!("✗ {e}"),
            (Some(_), Some(Ok(()))) => "✓ answers".into(),
            (Some(_), None) => "✓ found".into(),
        }
    }

    pub fn ok(&self) -> bool {
        self.found.is_some() && !matches!(self.answers, Some(Err(_)))
    }
}

/// Checks `tool` (blocking, a few seconds at most: run it off the UI thread). A server is
/// started in an empty folder and asked to initialize, then stopped.
pub fn check(tool: &Tool) -> Health {
    let mut found = find(tool.name);
    let ran = found.as_deref().map(adapters::version);
    if let Some(Err(e)) = &ran
        && adapters::rustup_without_component(e)
    {
        // Not installed: rustup only stands in for it, so Install shows
        found = None;
    }
    let answers = match (&found, &ran, tool.server_args) {
        (Some(_), Some(Err(e)), _) => Some(Err(format!("does not run: {e}"))),
        (Some(p), _, Some(args)) => Some(answers(tool.name, p, args)),
        _ => None,
    };
    let version = ran.and_then(Result::ok);
    Health { found, version, answers }
}

fn answers(name: &'static str, program: &Path, args: &'static [&'static str]) -> Result<(), String> {
    let root = std::env::temp_dir().join(format!("kitchen-lsp-health-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&root);
    let (tx, rx) = std::sync::mpsc::channel();
    let program = program.to_path_buf();
    std::thread::spawn(move || {
        let r = crate::lsp::LspClient::start(name, &program, args, &root)
            .map(drop)
            .map_err(|e| format!("did not start: {e}"));
        let _ = tx.send(r);
    });
    rx.recv_timeout(Duration::from_secs(10)).unwrap_or_else(|_| Err("started but did not answer in 10 s".into()))
}

/// The language servers of `extension` that are on but missing (Code's line "ty not found").
pub fn missing_for(extension: &str) -> Vec<&'static str> {
    let Some(l) = language_of(extension) else { return Vec::new() };
    l.tools
        .iter()
        .filter(|t| t.server_args.is_some())
        .filter(|t| adapters::is_on(t.name))
        .filter(|t| find(t.name).is_none())
        .map(|t| t.name)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn languages_are_registered_and_joined() {
        register(Language {
            name: "Python",
            extension: "py",
            tools: vec![Tool { name: "pyright", server_args: Some(&["--stdio"]), install: Install::Page("https://x") }],
        });
        let py = language_of("py").unwrap();
        assert_eq!(py.tools.iter().map(|t| t.name).collect::<Vec<_>>(), ["ty", "ruff", "pyright"]);
        assert_eq!(
            language_of("rs").unwrap().tools[0].install.command().unwrap(),
            "rustup component add rust-analyzer"
        );
        assert_eq!(Install::Uv("ty").command().unwrap(), "uv tool install ty");
        let h = Health { found: None, version: None, answers: None };
        assert_eq!(h.summary(), "✗ not found");
        assert!(!h.ok());
    }
}
