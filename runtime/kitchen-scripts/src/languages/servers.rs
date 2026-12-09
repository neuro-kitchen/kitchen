//! The language servers and formatters, one adapter each, as Zed's `LspAdapter`s: what the
//! program is, how it starts as a server, where it is found, its version, how it is installed.
//! Each language declares its own (`python::servers`, `rust::servers`); the editor's one LSP
//! client starts them and checks that they answer. (Moved from kitchen-editor
//! `language_servers.rs`, plan 66: finding and installing is the runtime's.)

use std::path::{Path, PathBuf};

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

/// A program for a language: its server or its formatter (an adapter).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tool {
    /// `ty`, `rust-analyzer`.
    pub name: &'static str,
    /// The arguments that start it as a language server (none: not a server).
    pub server_args: Option<&'static [&'static str]>,
    pub install: Install,
}

/// The programs of the language with `id`, as it declares them: its servers and formatters, and
/// for SQL the programs that run it (DuckDB, datafusion-cli).
pub fn of(id: &str) -> Vec<Tool> {
    match id {
        "python" => super::python::servers(),
        "rust" => super::rust::servers(),
        "sql" => super::sql::engines(),
        _ => Vec::new(),
    }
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

/// `program --version`'s first line, or why it does not run (its first line of errors).
pub fn version(program: &Path) -> Result<String, String> {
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
pub fn rustup_without_component(error: &str) -> bool {
    error.contains("Unknown binary") || error.contains("is not installed for the toolchain")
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

/// Whether the server `name` is on in the user's choices (Settings › Python tools for ty and
/// ruff; any other is on).
pub fn is_on(name: &str) -> bool {
    let tools = python_tools::current();
    match name {
        "ty" => tools.ty_server,
        "ruff" => tools.ruff_server,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_language_declares_its_servers() {
        let py: Vec<&str> = of("python").iter().map(|t| t.name).collect();
        assert_eq!(py, ["ty", "ruff"]);
        assert_eq!(of("rust")[0].install.command().unwrap(), "rustup component add rust-analyzer");
        let sql: Vec<&str> = of("sql").iter().map(|t| t.name).collect();
        assert_eq!(sql, ["duckdb", "datafusion-cli"]);
        assert!(of("sql").iter().all(|t| t.server_args.is_none()), "they run queries, they are not servers");
        assert_eq!(Install::Uv("ty").command().unwrap(), "uv tool install ty");
    }

    #[test]
    fn rustup_standing_in_for_a_missing_component_is_not_found() {
        let e = "error: Unknown binary 'rust-analyzer' in official toolchain 'stable-x86_64-unknown-linux-gnu'.";
        assert!(rustup_without_component(e));
        assert!(!rustup_without_component("error: could not read the config"));
    }
}
