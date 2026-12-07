//! What every app's admin commands share (`lucem clients`, `dspk clients`, `… pair`): showing a
//! secret where no log keeps it, asking for one where no history keeps it, this computer's name,
//! and where a running server is ([`Running`], for a whole pairing link). The commands' parsing
//! stays the app's; the authority's operations are [`kitchen_network::auth::Authority`]'s.
//! (From lucem `access.rs` and dsp-kitchen `secret.rs`, 0.0.15.)

use std::fs::{File, OpenOptions};
use std::io::Write as _;
use std::path::{Path, PathBuf};

use kitchen_network::pair::PairLink;

/// Writes `text` (a pairing code or link) to `out`, a new file only this user can read, else to
/// the terminal itself: never standard output or error, which a service manager or a container
/// keeps in its log.
///
/// # Errors
/// With neither a file nor a terminal, or when `out` exists (never overwritten: its mode could be
/// wider).
pub fn show_secret(text: &str, out: Option<&Path>) -> Result<(), String> {
    if let Some(path) = out {
        let mut file = private_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
        return writeln!(file, "{text}").map_err(|e| format!("{}: {e}", path.display()));
    }
    let mut tty = terminal().map_err(|_| {
        "no terminal here (a service, or `podman exec` without -it): --out FILE writes the code to a file only you can read"
            .to_string()
    })?;
    writeln!(tty, "{text}").and_then(|()| tty.flush()).map_err(|e| format!("the terminal: {e}"))
}

/// Whether a secret can be shown on this process's terminal.
pub fn has_terminal() -> bool {
    std::io::IsTerminal::is_terminal(&std::io::stderr()) && terminal().is_ok()
}

/// Asks for a secret (a pairing link) on the terminal: one line, read from standard input, so it
/// is in neither the shell's history nor the process list.
pub fn ask_secret(prompt: &str) -> Result<String, String> {
    use std::io::BufRead as _;
    eprint!("{prompt}: ");
    let _ = std::io::stderr().flush();
    let mut line = String::new();
    std::io::stdin().lock().read_line(&mut line).map_err(|e| format!("reading from the terminal: {e}"))?;
    let line = line.trim();
    if line.is_empty() {
        return Err("nothing given".into());
    }
    Ok(line.to_string())
}

/// The controlling terminal, for writing.
fn terminal() -> std::io::Result<File> {
    let name = if cfg!(windows) { "CONOUT$" } else { "/dev/tty" };
    OpenOptions::new().read(cfg!(windows)).write(true).open(name)
}

/// A new file only this user can read.
pub fn private_file(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

/// This computer's name, as a server lists it (letters, digits, `-`, `_`, `.`).
pub fn computer_name() -> String {
    // /etc/hostname is not on every system (Fedora Silverblue, containers): the kernel's name too
    let raw = ["/etc/hostname", "/proc/sys/kernel/hostname"]
        .iter()
        .find_map(|p| std::fs::read_to_string(p).ok().filter(|s| !s.trim().is_empty()))
        .or_else(|| std::env::var("COMPUTERNAME").ok())
        .or_else(|| std::env::var("HOSTNAME").ok())
        .unwrap_or_else(|| "computer".into());
    let clean: String = raw
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.') { c } else { '-' })
        .collect();
    if clean.is_empty() { "computer".into() } else { clean }
}

/// Where a running server is, kept while it runs (`serve.json` in the app's state folder) so its
/// admin command prints a whole pairing link: its `host:port` and its WebTransport certificate's
/// hash (public: a browser is shown it anyway). Never a code.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Running {
    /// `host:port`, as a client reaches it.
    pub addr: String,
    /// The SHA-256 of its WebTransport certificate (new at each start).
    pub certificate_sha256: Vec<u8>,
}

impl Running {
    /// The file in `state` (`<folder>/.lucem`, dspk's authority folder).
    pub fn path(state: &Path) -> PathBuf {
        state.join("serve.json")
    }

    /// Kept in `state` (when the server starts).
    pub fn save(&self, state: &Path) -> Result<(), String> {
        let path = Self::path(state);
        let body = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        std::fs::write(&path, body).map_err(|e| format!("{}: {e}", path.display()))
    }

    /// Saves `serve.json` in `state` and removes it when the returned guard is dropped so a
    /// stopped server does not leave a stale pairing link behind.
    pub fn keep(&self, state: &Path) -> Result<RunningGuard, String> {
        self.save(state)?;
        Ok(RunningGuard { path: Self::path(state) })
    }

    /// Removes `serve.json` from `state` if it is present.
    pub fn remove(state: &Path) {
        let _ = std::fs::remove_file(Self::path(state));
    }

    /// The server last started with `state`, if any.
    pub fn read(state: &Path) -> Option<Self> {
        serde_json::from_slice(&std::fs::read(Self::path(state)).ok()?).ok()
    }

    /// A pairing link with `code`: a browser opens it, a computer's `pair` reads it.
    pub fn link(&self, code: &str) -> PairLink {
        PairLink::new(&self.addr, code).certificate(&self.certificate_sha256)
    }
}

/// Removes a server's `serve.json` when dropped (returned by [`Running::keep`]).
#[must_use = "dropping the guard removes serve.json immediately"]
pub struct RunningGuard {
    path: PathBuf,
}

impl Drop for RunningGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// The text an admin command shows for a new pairing `code`: the whole link when a server is
/// running with `state` (or the page's own address, behind a proxy), else the code alone.
pub fn pairing_text(app: &str, code: &str, what: &str, page: Option<&str>, running: Option<&Running>) -> String {
    let minutes = kitchen_network::pairing::CODE_MINUTES;
    match (page, running) {
        (Some(page), _) => format!(
            "pairing link {}\n             ({what}; once, {minutes} minutes: open it in a browser)",
            PairLink::new(page.trim_start_matches("https://").trim_end_matches('/'), code)
        ),
        (None, Some(running)) => format!(
            "pairing link {}\n             ({what}; once, {minutes} minutes: open it in a browser, or paste it into `{app} pair` on a computer)",
            running.link(code)
        ),
        (None, None) => {
            format!("pairing code {code} ({what}; once, {minutes} minutes; no server is running, so no link)")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_secret_file_is_private_and_never_overwritten() {
        let dir = std::env::temp_dir().join(format!("kitchen-secret-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("code.txt");
        show_secret("42", Some(&path)).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "42\n");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(show_secret("43", Some(&path)).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "42\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_running_server_gives_a_whole_link() {
        let dir = std::env::temp_dir().join(format!("kitchen-running-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(Running::read(&dir), None);
        let running = Running { addr: "lab:4443".into(), certificate_sha256: vec![7; 32] };
        running.save(&dir).unwrap();
        assert_eq!(Running::read(&dir).as_ref(), Some(&running));
        let link = running.link("42-8317-2956");
        assert_eq!(PairLink::parse(&link.to_string()).unwrap(), link);
        assert!(
            pairing_text("app", "42-8317-2956", "control", None, Some(&running)).contains("#pair=42-8317-2956&cert=")
        );
        assert!(
            pairing_text("app", "42-8317-2956", "read", Some("https://lab:8443/"), None)
                .contains("https://lab:8443/#pair=")
        );
        assert!(computer_name().chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.')));
        Running::remove(&dir);
        assert_eq!(Running::read(&dir), None);
        {
            let _guard = running.keep(&dir).unwrap();
            assert_eq!(Running::read(&dir).as_ref(), Some(&running));
        }
        assert_eq!(Running::read(&dir), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
