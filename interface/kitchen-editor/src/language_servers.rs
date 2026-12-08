//! The language servers Code uses, and their health (as `hx --health`): for each language its
//! server and formatter, where each is, its version, and whether the server answers. Programs ›
//! Language servers shows them with Install (a job with its log) and Check; Code says so when
//! a script's server is missing. kitchen registers Python (ty, ruff) and Rust (rust-analyzer,
//! rustfmt); an app or plugin registers more with [`register`].

use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::Duration;

use kitchen_services::python_tools::{self, PyTool};

/// How a program is installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Install {
    /// `uv tool install <package>`.
    Uv(&'static str),
    /// `rustup component add <components>`.
    Rustup(&'static [&'static str]),
    /// Only from its page.
    Page(&'static str),
}

impl Install {
    /// The command, as shown (`uv tool install ty`).
    pub fn command(&self) -> Option<String> {
        match self {
            Install::Uv(p) => Some(format!("uv tool install {p}")),
            Install::Rustup(c) => Some(format!("rustup component add {}", c.join(" "))),
            Install::Page(_) => None,
        }
    }

    /// The installer the command needs, and its page when it is missing.
    pub fn needs(&self) -> Option<(&'static str, &'static str)> {
        match self {
            Install::Uv(_) => Some(("uv", "https://docs.astral.sh/uv/getting-started/installation/")),
            Install::Rustup(_) => Some(("rustup", "https://rustup.rs")),
            Install::Page(_) => None,
        }
    }
}

/// A program for a language: its server or its formatter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tool {
    /// `ty`, `rust-analyzer`.
    pub name: &'static str,
    /// The arguments that start it as a language server (none: not a server).
    pub server_args: Option<&'static [&'static str]>,
    pub install: Install,
}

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

/// Every language: kitchen's, then the registered ones (their tools joined to a known language).
pub fn languages() -> Vec<Language> {
    let mut all = vec![
        Language {
            name: "Python",
            extension: "py",
            tools: vec![
                Tool { name: "ty", server_args: Some(&["server"]), install: Install::Uv("ty") },
                Tool { name: "ruff", server_args: Some(&["server"]), install: Install::Uv("ruff") },
            ],
        },
        Language {
            name: "Rust",
            extension: "rs",
            tools: vec![
                Tool { name: "rust-analyzer", server_args: Some(&[]), install: Install::Rustup(&["rust-analyzer"]) },
                Tool { name: "rustfmt", server_args: None, install: Install::Rustup(&["rustfmt"]) },
            ],
        },
    ];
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

/// Where `name` is: the Python tools' choice for uv, ruff and ty, else the `PATH`, then
/// `~/.cargo/bin` and `~/.local/bin`.
pub fn find(name: &str) -> Option<PathBuf> {
    let py = match name {
        "ty" => Some(PyTool::Ty),
        "ruff" => Some(PyTool::Ruff),
        "uv" => Some(PyTool::Uv),
        _ => None,
    };
    if let Some(t) = py {
        return python_tools::find(t);
    }
    let exe = if cfg!(windows) { format!("{name}.exe") } else { name.to_string() };
    let on_path =
        std::env::var_os("PATH").and_then(|p| std::env::split_paths(&p).map(|d| d.join(&exe)).find(|c| c.is_file()));
    on_path.or_else(|| {
        let home = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")).map(PathBuf::from)?;
        [home.join(".cargo/bin").join(&exe), home.join(".local/bin").join(&exe)].into_iter().find(|c| c.is_file())
    })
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

/// `program --version`'s first line, or why it does not run (its first line of errors).
fn version(program: &Path) -> Result<String, String> {
    let out = std::process::Command::new(program).arg("--version").output().map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout).lines().next().unwrap_or("").trim().to_string();
    if out.status.success() && !text.is_empty() {
        return Ok(text);
    }
    let err =
        String::from_utf8_lossy(&out.stderr).lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim().to_string();
    Err(if err.is_empty() { format!("exited with {}", out.status) } else { err })
}

/// rustup's stand-in for a component that is not installed (`~/.cargo/bin/rust-analyzer` is a
/// link to rustup until `rustup component add rust-analyzer`).
fn rustup_without_component(error: &str) -> bool {
    error.contains("Unknown binary") || error.contains("is not installed for the toolchain")
}

/// Checks `tool` (blocking, a few seconds at most: run it off the UI thread). A server is
/// started in an empty folder and asked to initialize, then stopped.
pub fn check(tool: &Tool) -> Health {
    let mut found = find(tool.name);
    let ran = found.as_deref().map(version);
    if let Some(Err(e)) = &ran
        && rustup_without_component(e)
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

/// Installs `tool` (blocking): its output, or why it failed.
pub fn install(tool: &Tool) -> Result<String, String> {
    let (program, args): (&str, Vec<&str>) = match &tool.install {
        Install::Uv(p) => ("uv", vec!["tool", "install", p]),
        Install::Rustup(c) => ("rustup", [&["component", "add"][..], c].concat()),
        Install::Page(url) => return Err(format!("installed from its page: {url}")),
    };
    let exe = find(program).ok_or_else(|| {
        let (n, url) = tool.install.needs().unwrap_or((program, ""));
        format!("{n} is needed first: {url}")
    })?;
    let out = std::process::Command::new(exe).args(&args).output().map_err(|e| format!("{program}: {e}"))?;
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    if out.status.success() { Ok(text) } else { Err(text) }
}

/// The language servers of `extension` that are on but missing (Code's line "ty not found").
pub fn missing_for(extension: &str) -> Vec<&'static str> {
    let Some(l) = language_of(extension) else { return Vec::new() };
    let tools = python_tools::current();
    l.tools
        .iter()
        .filter(|t| t.server_args.is_some())
        .filter(|t| match t.name {
            "ty" => tools.ty_server,
            "ruff" => tools.ruff_server,
            _ => true,
        })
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

    #[test]
    fn rustup_standing_in_for_a_missing_component_is_not_found() {
        let e = "error: Unknown binary 'rust-analyzer' in official toolchain 'stable-x86_64-unknown-linux-gnu'.";
        assert!(rustup_without_component(e));
        assert!(!rustup_without_component("error: could not read the config"));
    }
}
