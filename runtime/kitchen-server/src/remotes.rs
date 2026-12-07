//! The servers this computer is paired with, for every app the same way (from lucem `paired.rs`,
//! 0.0.15): where each is, its certificate's hash, and this computer's identity for it (a client
//! certificate the server's authority signed, with the private key made here), kept in
//! `~/.config/<app>/servers/` (readable by this user only; `<app>` is the service's name). The
//! identity is presented in the handshake (mutual TLS); the server revokes it by name.
//!
//! Pairing happens on the server's own session ([`Remote::pair_certificate`]): one address, no
//! pairing port. Connections are made once per address and shared ([`connection`]).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use kitchen_network::auth::ClientIdentity;
use kitchen_network::pair::PairLink;
use serde::{Deserialize, Serialize};

use crate::{Remote, RemoteOptions};

/// Where paired servers are kept: `~/.config/<app>/servers`.
pub fn servers_dir() -> PathBuf {
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
        .or_else(|| std::env::var_os("APPDATA").map(PathBuf::from))
        .unwrap_or_else(std::env::temp_dir)
        .join(kitchen_network::service::service().name)
        .join("servers")
}

/// A server this computer is paired with.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PairedServer {
    /// `host:port` (the name in `<app>://host:port/path`).
    pub addr: String,
    /// Its WebTransport session (`https://host:port/<app>`).
    pub url: String,
    /// The SHA-256 of its certificate, in hex.
    pub certificate: String,
    /// This computer's identity for it (certificate, private key, the server's CA; PEM, mode
    /// 0600). None: paired with a token, before certificates: pair again.
    #[serde(default)]
    pub identity: Option<PathBuf>,
    /// Its name, as it told it.
    #[serde(default)]
    pub name: String,
}

impl PairedServer {
    /// Every paired server.
    pub fn all() -> Vec<Self> {
        let Ok(dir) = std::fs::read_dir(servers_dir()) else { return Vec::new() };
        let mut out: Vec<Self> = dir
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
            .filter_map(|e| std::fs::read(e.path()).ok())
            .filter_map(|b| serde_json::from_slice(&b).ok())
            .collect();
        out.sort_by(|a, b| a.addr.cmp(&b.addr));
        out
    }

    /// The one at `addr`.
    pub fn find(addr: &str) -> Option<Self> {
        Self::all().into_iter().find(|s| s.addr == addr)
    }

    fn options(&self) -> Result<RemoteOptions, String> {
        Ok(RemoteOptions { url: self.url.clone(), certificate_sha256: hex(&self.certificate)? })
    }

    /// A session with it, as the computer its identity names (blocking).
    pub fn connect(&self) -> Result<Remote, String> {
        let path = self
            .identity
            .as_ref()
            .ok_or_else(|| format!("{}: paired before certificates; pair again with a new link", self.addr))?;
        let identity = ClientIdentity::from_file(path).map_err(|e| format!("{}: {e}", path.display()))?;
        Remote::connect_with_certificate(&self.options()?, &identity).map_err(|e| format!("{}: {e}", self.addr))
    }

    /// The file name its records start with (`host_port`).
    fn stem(&self) -> String {
        self.addr.replace([':', '[', ']', '/'], "_")
    }

    /// Kept, readable by this user only.
    pub fn save(&self) -> Result<PathBuf, String> {
        let dir = servers_dir();
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = dir.join(format!("{}.json", self.stem()));
        let body = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        // Written as an identity is: a new file, mode 0600, put in place at once
        kitchen_network::pairing::save_identity(&path, &String::from_utf8_lossy(&body))
            .map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(path)
    }

    /// Forgets it: its record and its identity (the server still lists it until revoked there).
    pub fn forget(&self) -> Result<(), String> {
        let dir = servers_dir();
        for path in [dir.join(format!("{}.json", self.stem())), dir.join(format!("{}.pem", self.stem()))] {
            match std::fs::remove_file(&path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(format!("{}: {e}", path.display())),
            }
        }
        lock(connections()).remove(&self.addr);
        Ok(())
    }
}

/// A session's URL at `addr` (`host:port`): `https://host:port/<app>`.
pub fn session_url(addr: &str) -> String {
    format!("https://{addr}{}", kitchen_network::service::service().webtransport_path())
}

/// `host:port` of a session URL (`https://host:port/<app>`).
pub fn addr_of(url: &str) -> Result<String, String> {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    let addr = rest.split('/').next().unwrap_or_default();
    if addr.is_empty() || !addr.contains(':') {
        return Err(format!("{url}: not a server's address (https://host:port/…, as the server prints it)"));
    }
    Ok(addr.to_string())
}

/// Pairs this computer as `name` with the server a link names (blocking): on its session, SPAKE2
/// proves both know the code, this computer makes its key pair and sends only the public half,
/// and the server's authority signs it a certificate. Keeps the identity and the record; returns
/// them and the session, already let in as this computer.
pub fn pair_link(link: &PairLink, name: &str) -> Result<(PairedServer, Arc<Remote>), String> {
    let certificate = link
        .certificate_sha256
        .as_deref()
        .ok_or("the link has no certificate hash (&cert=…): a page's link; ask the server for a computer's")?;
    pair(&session_url(link.session_addr()), &to_hex(certificate), &link.code, name)
}

/// [`pair_link`] with the pieces: the session's `url`, its certificate's SHA-256 in hex, the code.
pub fn pair(url: &str, certificate: &str, code: &str, name: &str) -> Result<(PairedServer, Arc<Remote>), String> {
    let options = RemoteOptions { url: url.to_string(), certificate_sha256: hex(certificate)? };
    let (remote, paired) =
        Remote::pair_certificate(&options, code, name).map_err(|e| format!("pairing with {url}: {e}"))?;
    let server = keep_identity(url, certificate, &paired.identity_pem, Some(remote))?;
    let remote = connection(&server.addr)?;
    Ok((server, remote))
}

/// Keeps an identity file (the server's `clients enroll` wrote it) for the server at `url`,
/// connects with it and keeps the record (blocking).
pub fn keep_file(url: &str, certificate: &str, identity: &Path) -> Result<(PairedServer, Arc<Remote>), String> {
    let pem = std::fs::read_to_string(identity).map_err(|e| format!("{}: {e}", identity.display()))?;
    let server = keep_identity(url, certificate, &pem, None)?;
    let remote = connection(&server.addr)?;
    Ok((server, remote))
}

fn keep_identity(
    url: &str,
    certificate: &str,
    identity_pem: &str,
    session: Option<Remote>,
) -> Result<PairedServer, String> {
    ClientIdentity::from_pem(identity_pem.as_bytes()).map_err(|e| format!("not an identity: {e}"))?;
    let mut server = PairedServer {
        addr: addr_of(url)?,
        url: url.to_string(),
        certificate: to_hex(&hex(certificate)?),
        identity: None,
        name: String::new(),
    };
    let dir = servers_dir();
    std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let path = dir.join(format!("{}.pem", server.stem()));
    kitchen_network::pairing::save_identity(&path, identity_pem).map_err(|e| format!("{}: {e}", path.display()))?;
    server.identity = Some(path);
    // The pairing's session is let in already; a handed-over file is tried at once
    let remote = match session {
        Some(remote) => remote,
        None => server.connect()?,
    };
    server.name = remote.welcome().server_name.clone();
    server.save()?;
    lock(connections()).insert(server.addr.clone(), Arc::new(remote));
    Ok(server)
}

/// The connections made, by address.
fn connections() -> &'static Mutex<BTreeMap<String, Arc<Remote>>> {
    static C: OnceLock<Mutex<BTreeMap<String, Arc<Remote>>>> = OnceLock::new();
    C.get_or_init(Default::default)
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The session with the paired server at `addr`, made once and shared (blocking: call it off a
/// UI thread).
pub fn connection(addr: &str) -> Result<Arc<Remote>, String> {
    if let Some(r) = lock(connections()).get(addr) {
        return Ok(r.clone());
    }
    let app = kitchen_network::service::service().name;
    let server = PairedServer::find(addr).ok_or_else(|| {
        format!("this computer is not paired with {addr}: `{app} pair` (with the server's link) pairs it")
    })?;
    let remote = Arc::new(server.connect()?);
    lock(connections()).insert(addr.to_string(), remote.clone());
    Ok(remote)
}

/// Drops the shared session with `addr` (after an error: the next [`connection`] makes a new one).
pub fn disconnect(addr: &str) {
    lock(connections()).remove(addr);
}

fn to_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn hex(s: &str) -> Result<Vec<u8>, String> {
    let s: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if s.len() != 64 {
        return Err(format!("a certificate's SHA-256 is 64 hex digits (got {})", s.len()));
    }
    (0..32).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).map_err(|e| e.to_string())).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_url_names_its_address_and_a_hash_reads_back() {
        assert_eq!(addr_of("https://10.0.0.5:4443/kitchen").unwrap(), "10.0.0.5:4443");
        assert_eq!(addr_of(&session_url("lab:4443")).unwrap(), "lab:4443");
        assert!(addr_of("https://nowhere/kitchen").is_err());
        assert_eq!(hex(&"ab".repeat(32)).unwrap(), vec![0xab; 32]);
        assert_eq!(to_hex(&hex(&"AB".repeat(32)).unwrap()), "ab".repeat(32));
        assert!(hex("abcd").is_err());
    }

    #[test]
    fn a_page_link_cannot_pair_a_computer() {
        let link = PairLink::new("lab:4443", "42-8317-2956");
        let Err(why) = pair_link(&link, "me") else { panic!("a page's link paired a computer") };
        assert!(why.contains("certificate hash"), "{why}");
    }
}
