//! Finding servers without typing an address: on the local network (mDNS / DNS-SD) and on this
//! computer (a pairing code left in a private file).
//!
//! - **On the network**: a server [`announce`]s itself as `_<service>._udp.local.` with its name,
//!   kind and the fingerprint of its authority's certificate; an app [`browse`]s and gets each
//!   one as a [`Found`]. The fingerprint lets the app check, when it pairs, that the server it
//!   reached is the one announced.
//! - **On this computer**: a server writes a fresh pairing code to a file in [`local_dir`],
//!   readable by its owner only ([`write_local`]); an app of the same person reads it
//!   ([`read_local`]) and pairs with it at once. Nobody else on the computer can read the code,
//!   and it expires as any code does. A container shares the folder by mounting it.

use std::collections::{BTreeMap, HashMap};
use std::net::IpAddr;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use serde::{Deserialize, Serialize};

use crate::pairing::PairingCode;
use crate::service::require_service;
use crate::{NetError, NetResult};

/// The DNS-SD type the project's servers announce (`_dspk._udp.local.`).
pub fn service_type() -> String {
    format!("_{}._udp.local.", require_service().name)
}

/// A server found on the network or on this computer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    /// Its name (`ephys-01`).
    pub name: String,
    /// What it is (`ephys`, `video`, `coordinator`), as it says.
    pub kind: String,
    /// Where to reach it (`192.168.1.20:4433`).
    pub addr: String,
    /// The SHA-256 of its authority's certificate, hex: the same server when it pairs.
    pub fingerprint: String,
    /// A pairing code, when it left one for this computer.
    pub code: Option<String>,
    /// When the code expires (seconds since 1970).
    pub expires_unix: Option<u64>,
}

fn txt(found: &Found) -> HashMap<String, String> {
    HashMap::from([
        ("name".to_string(), found.name.clone()),
        ("kind".to_string(), found.kind.clone()),
        ("fp".to_string(), found.fingerprint.clone()),
    ])
}

/// A server's announcement on the network: it lasts until dropped (or [`Announcer::stop`]).
pub struct Announcer {
    daemon: ServiceDaemon,
    fullname: String,
}

impl Announcer {
    /// Stops announcing.
    pub fn stop(self) {
        drop(self);
    }
}

impl Drop for Announcer {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

fn mdns_err(e: mdns_sd::Error) -> NetError {
    NetError::Server(format!("mDNS: {e}"))
}

/// Announces `me` (its `addr` port; the addresses are this computer's, kept up to date).
pub fn announce(me: &Found) -> NetResult<Announcer> {
    let port: u16 = me
        .addr
        .rsplit(':')
        .next()
        .and_then(|p| p.parse().ok())
        .ok_or_else(|| NetError::Protocol(format!("no port in {}", me.addr)))?;
    let daemon = ServiceDaemon::new().map_err(mdns_err)?;
    let host = format!("{}.local.", sanitize_host(&me.name));
    let info =
        ServiceInfo::new(&service_type(), &me.name, &host, "", port, txt(me)).map_err(mdns_err)?.enable_addr_auto();
    let fullname = info.get_fullname().to_string();
    daemon.register(info).map_err(mdns_err)?;
    Ok(Announcer { daemon, fullname })
}

/// A host name from a server's name: letters, digits and dashes.
fn sanitize_host(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
    if s.is_empty() { "kitchen".into() } else { s }
}

/// Looking for servers on the network ([`browse`]).
pub struct Browser {
    daemon: ServiceDaemon,
    events: mdns_sd::Receiver<ServiceEvent>,
    found: BTreeMap<String, Found>,
}

/// Starts looking for the project's servers on the network.
pub fn browse() -> NetResult<Browser> {
    let daemon = ServiceDaemon::new().map_err(mdns_err)?;
    let events = daemon.browse(&service_type()).map_err(mdns_err)?;
    Ok(Browser { daemon, events, found: BTreeMap::new() })
}

impl Browser {
    /// Takes what was heard since the last call; returns every server known now (a server that
    /// said goodbye is gone).
    pub fn poll(&mut self) -> Vec<Found> {
        while let Ok(event) = self.events.try_recv() {
            match event {
                ServiceEvent::ServiceResolved(s) => {
                    let ip = pick_ip(s.addresses.iter().map(|a| a.to_ip_addr()));
                    let Some(ip) = ip else { continue };
                    let addr = match ip {
                        IpAddr::V6(v6) => format!("[{v6}]:{}", s.port),
                        IpAddr::V4(v4) => format!("{v4}:{}", s.port),
                    };
                    let prop = |k: &str| s.get_property_val_str(k).unwrap_or_default().to_string();
                    let name = Some(prop("name"))
                        .filter(|n| !n.is_empty())
                        .unwrap_or_else(|| mdns_sd::instance_name_unescaped(&s.fullname));
                    let found = Found {
                        name,
                        kind: prop("kind"),
                        addr,
                        fingerprint: prop("fp"),
                        code: None,
                        expires_unix: None,
                    };
                    self.found.insert(s.fullname.clone(), found);
                }
                ServiceEvent::ServiceRemoved(_, fullname) => {
                    self.found.remove(&fullname);
                }
                _ => {}
            }
        }
        self.found.values().cloned().collect()
    }
}

impl Drop for Browser {
    fn drop(&mut self) {
        let _ = self.daemon.stop_browse(&service_type());
        let _ = self.daemon.shutdown();
    }
}

/// The address to use among a server's: IPv4 before IPv6, never a link-local one when another
/// is there.
fn pick_ip(ips: impl Iterator<Item = IpAddr>) -> Option<IpAddr> {
    let mut ips: Vec<IpAddr> = ips.collect();
    ips.sort_by_key(|ip| match ip {
        IpAddr::V4(v4) if v4.is_link_local() => 2,
        IpAddr::V4(_) => 0,
        IpAddr::V6(v6) if (v6.segments()[0] & 0xffc0) == 0xfe80 => 3,
        IpAddr::V6(_) => 1,
    });
    ips.into_iter().next()
}

/// The folder where servers leave codes for this computer: `$KITCHEN_LOCAL_DIR`, else the
/// user's runtime folder (`$XDG_RUNTIME_DIR/<service>`), else the cache folder.
pub fn local_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("KITCHEN_LOCAL_DIR") {
        return PathBuf::from(dir);
    }
    let name = require_service().name;
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cache")))
        .unwrap_or_else(std::env::temp_dir)
        .join(name)
        .join("local")
}

fn now_unix() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Leaves `code` for this computer in `dir` ([`local_dir`]): `<name>.json`, readable by its
/// owner only. A new code replaces the last.
pub fn write_local(dir: &Path, me: &Found, code: &PairingCode) -> NetResult<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let entry = Found { code: Some(code.display()), expires_unix: Some(code.expires_unix), ..me.clone() };
    let path = dir.join(format!("{}.json", sanitize_host(&me.name)));
    let json = serde_json::to_vec_pretty(&entry).map_err(|e| NetError::Protocol(e.to_string()))?;
    crate::auth::replace_private(&path, &json)?;
    Ok(path)
}

/// The servers that left a code in `dir` that has not expired, by name.
pub fn read_local(dir: &Path) -> Vec<Found> {
    let now = now_unix();
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<Found> = entries
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "json"))
        .filter_map(|e| serde_json::from_slice::<Found>(&std::fs::read(e.path()).ok()?).ok())
        .filter(|f| f.code.is_some() && f.expires_unix.is_some_and(|t| t > now))
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

/// Removes the code `name` left (it paired, or it stopped).
pub fn remove_local(dir: &Path, name: &str) {
    let _ = std::fs::remove_file(dir.join(format!("{}.json", sanitize_host(name))));
}

#[cfg(test)]
mod tests {
    use std::net::{Ipv4Addr, Ipv6Addr};

    use super::*;
    use crate::pair::Permission;

    fn me() -> Found {
        Found {
            name: "ephys 01".into(),
            kind: "ephys".into(),
            addr: "127.0.0.1:4433".into(),
            fingerprint: "ab12".into(),
            code: None,
            expires_unix: None,
        }
    }

    fn code(expires_unix: u64) -> PairingCode {
        PairingCode {
            id: "42".into(),
            secret: "83172956".into(),
            permission: Permission::Control,
            expires_unix,
            tries_left: 3,
        }
    }

    #[test]
    fn a_local_code_is_read_back_until_it_expires_and_is_private() {
        let dir = std::env::temp_dir().join(format!("kitchen-network-local-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = write_local(&dir, &me(), &code(now_unix() + 600)).unwrap();
        assert!(path.ends_with("ephys-01.json"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            assert_eq!(std::fs::metadata(&path).unwrap().permissions().mode() & 0o077, 0, "owner only");
        }
        let found = read_local(&dir);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].code.as_deref(), Some("42-8317-2956"));
        assert_eq!(found[0].name, "ephys 01");
        // An expired code is not offered
        write_local(&dir, &me(), &code(now_unix().saturating_sub(1))).unwrap();
        assert!(read_local(&dir).is_empty());
        remove_local(&dir, "ephys 01");
        assert!(!path.exists());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn ipv4_comes_before_ipv6_and_link_local_last() {
        let ll = IpAddr::V4(Ipv4Addr::new(169, 254, 1, 2));
        let v4 = IpAddr::V4(Ipv4Addr::new(192, 168, 1, 20));
        let v6ll = IpAddr::V6(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 1));
        let v6 = IpAddr::V6(Ipv6Addr::new(0x2001, 0xdb8, 0, 0, 0, 0, 0, 1));
        assert_eq!(pick_ip([v6ll, ll, v6, v4].into_iter()), Some(v4));
        assert_eq!(pick_ip([v6ll, v6].into_iter()), Some(v6));
        assert_eq!(pick_ip(std::iter::empty()), None);
    }

    #[test]
    fn host_names_keep_letters_digits_and_dashes() {
        assert_eq!(sanitize_host("ephys 01"), "ephys-01");
        assert_eq!(sanitize_host(""), "kitchen");
    }
}
