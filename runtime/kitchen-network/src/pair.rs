//! Pairing with a short code, the part every side shares: the code as people type it, the
//! messages of the exchange, and a browser's side of it (which ends in a token). It has no
//! transport and no file in it, so a page built for WebAssembly uses it as the server does. The
//! server's side, and a computer's (which ends in a certificate), are in [`crate::pairing`].
//! (From dsp-kitchen `dspk-stream::pair` and lucem `lucem-stream::pair`.)

use hmac::{Hmac, KeyInit, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use spake2::{Ed25519Group, Identity, Password, Spake2};

use crate::service::service;
use crate::{NetError, NetResult};

/// The path of the WebSocket on the server for browsers (the fallback where WebTransport, UDP,
/// does not get through). The WebTransport path is the service's
/// ([`crate::Service::webtransport_path`]).
pub const WS_PATH: &str = "/ws";

/// What a server tells a page before it connects (at [`crate::Service::serve_info_path`]): its
/// name, and where its WebTransport endpoint is with the SHA-256 of its certificate (a browser
/// accepts a self-signed certificate for WebTransport only by this hash, and only for an ECDSA
/// certificate valid 14 days at most). A page on its own (GitHub Pages) ships `{"server": null}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ServeInfo {
    pub server: Option<String>,
    #[serde(default)]
    pub webtransport_port: Option<u16>,
    /// The certificate's SHA-256 (32 bytes), for `serverCertificateHashes`.
    #[serde(default)]
    pub certificate_sha256: Vec<u8>,
}

/// What a client may do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Permission {
    /// Recordings and views.
    Read,
    /// Also configure, start and stop jobs, and write.
    Control,
}

impl std::fmt::Display for Permission {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Read => "read",
            Self::Control => "control",
        })
    }
}

/// A page's first frame on the WebSocket.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "hello", rename_all = "snake_case", deny_unknown_fields)]
pub enum WebHello {
    /// A token from an earlier pairing.
    Token { token: String },
    /// Pairing with a one-time code: the first message of the exchange. The server answers
    /// [`PairReply::Spake`], the page sends a [`PairToken`], the server answers
    /// [`PairReply::Token`].
    Pair { pair: PairHello },
    /// A computer that presented a client certificate the server's authority issued (mutual
    /// TLS): it is who its certificate says.
    Certificate {},
    /// A computer pairing with a one-time code for a certificate, on the session itself (no
    /// pairing port of its own): the server answers [`PairReply::Spake`], the computer sends a
    /// [`PairKey`] (the public half of a key it made; the private half never leaves it), the
    /// server answers [`PairReply::Paired`] and lets the session in as the client it enrolled.
    PairCertificate { pair: PairHello },
}

/// The server's answer once it knows who the page is.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WebWelcome {
    pub server_name: String,
    pub server_version: String,
    pub peer_name: String,
    pub permission: Permission,
    /// Whether the server has files to list (dsp-kitchen).
    #[serde(default)]
    pub has_files: bool,
    /// The compute runtime the server processes on ("" = none or unknown; absent from older
    /// servers).
    #[serde(default)]
    pub runtime: String,
    /// The server's plugins (lucem: `hist`, `pipeline`, …).
    #[serde(default)]
    pub plugins: Vec<String>,
}

/// `42-8317-2956` (spaces and dashes optional) as its id and secret.
pub fn parse_code(code: &str) -> Option<(String, String)> {
    let digits: String = code.chars().filter(|c| !c.is_whitespace() && *c != '-').collect();
    (digits.len() == 10 && digits.chars().all(|c| c.is_ascii_digit()))
        .then(|| (digits[..2].to_string(), digits[2..].to_string()))
}

/// The computer's first message: which code, its name, its SPAKE2 message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairHello {
    pub id: String,
    pub name: String,
    pub spake: Vec<u8>,
}

/// The server's answers.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "pair", rename_all = "snake_case", deny_unknown_fields)]
pub enum PairReply {
    /// The server's SPAKE2 message.
    Spake {
        spake: Vec<u8>,
    },
    /// The certificate issued, the CA, the server's names (to connect by) and the permission,
    /// with a MAC proving the server knows the code.
    Paired {
        certificate_pem: String,
        ca_pem: String,
        names: Vec<String>,
        permission: Permission,
        mac: Vec<u8>,
    },
    /// For a browser (see [`PairToken`]): a token instead of a certificate, with a MAC proving
    /// the server knows the code.
    Token {
        token: String,
        names: Vec<String>,
        permission: Permission,
        mac: Vec<u8>,
    },
    Error {
        reason: String,
    },
}

/// A browser's second message: it asks for a token (it cannot hold a certificate), with a MAC
/// proving it knows the code.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairToken {
    pub mac: Vec<u8>,
}

/// The computer's public key (SubjectPublicKeyInfo, DER) and its MAC.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PairKey {
    pub public_key: Vec<u8>,
    pub mac: Vec<u8>,
}

fn hmac_of(key: &[u8], parts: &[&[u8]]) -> Hmac<Sha256> {
    let mut m = <Hmac<Sha256> as KeyInit>::new_from_slice(key).expect("HMAC takes any key length");
    for p in parts {
        m.update(&(p.len() as u64).to_le_bytes());
        m.update(p);
    }
    m
}

pub(crate) fn mac(key: &[u8], parts: &[&[u8]]) -> Vec<u8> {
    hmac_of(key, parts).finalize().into_bytes().to_vec()
}

pub(crate) fn mac_ok(key: &[u8], parts: &[&[u8]], tag: &[u8]) -> bool {
    hmac_of(key, parts).verify_slice(tag).is_ok()
}

/// What a browser keeps after pairing.
#[derive(Debug, Clone)]
pub struct PairedToken {
    pub token: String,
    pub names: Vec<String>,
    pub permission: Permission,
}

/// The computer's side, step by step. Its private key is made here and never sent.
pub struct ClientPairing {
    pub(crate) state: Spake2<Ed25519Group>,
    pub(crate) name: String,
}

impl ClientPairing {
    /// Starts pairing as `name` with `code`: the state and the first message to send.
    pub fn start(code: &str, name: &str) -> NetResult<(Self, PairHello)> {
        let (id, secret) = parse_code(code)
            .ok_or_else(|| NetError::Server("a pairing code is ten digits, like 42-8317-2956".into()))?;
        let service = service();
        let (state, outbound) = Spake2::<Ed25519Group>::start_a(
            &Password::new(secret.as_bytes()),
            &Identity::new(service.pair_client_id().as_bytes()),
            &Identity::new(service.pair_server_id().as_bytes()),
        );
        Ok((Self { state, name: name.into() }, PairHello { id, name: name.into(), spake: outbound }))
    }
}

/// A browser's side after the server's SPAKE2 message: waits for its token.
pub struct ClientPairingToken {
    shared: Vec<u8>,
}

impl ClientPairing {
    /// With the server's first answer, for a browser: the request for a token to send.
    pub fn token(self, reply: PairReply) -> NetResult<(ClientPairingToken, PairToken)> {
        let PairReply::Spake { spake } = reply else {
            return Err(NetError::Server(match reply {
                PairReply::Error { reason } => reason,
                _ => "the server answered out of turn".into(),
            }));
        };
        let shared = self.state.finish(&spake).map_err(|_| NetError::Server("pairing failed".into()))?;
        let tag = mac(&shared, &[b"client-token", self.name.as_bytes()]);
        Ok((ClientPairingToken { shared }, PairToken { mac: tag }))
    }
}

impl ClientPairingToken {
    /// With the server's last answer: the token to keep, once the server has proved it knows
    /// the code.
    pub fn finish(self, reply: PairReply) -> NetResult<PairedToken> {
        match reply {
            PairReply::Token { token, names, permission, mac: tag } => {
                if !mac_ok(&self.shared, &[b"server-token", token.as_bytes(), names.join(",").as_bytes()], &tag) {
                    return Err(NetError::Server("the server could not prove it knows the code: not paired".into()));
                }
                Ok(PairedToken { token, names, permission })
            }
            PairReply::Error { reason } => Err(NetError::Server(reason)),
            _ => Err(NetError::Server("the server answered out of turn".into())),
        }
    }
}
/// A pairing link: everything a computer or a page needs to pair, in one line an app prints (on
/// the terminal itself, never in a log):
///
/// `https://host:port/#pair=42-8317-2956&cert=<sha-256 hex>&at=host:port`
///
/// - `host:port` before `#`: the server's page (or its session, when it serves no page);
/// - `pair`: the one-time code;
/// - `cert` (optional): the SHA-256 of the server's WebTransport certificate, so a computer knows
///   which server it must be (a page came over that server and needs none);
/// - `at` (optional): where computers pair and connect, when not at the page's address (an app
///   whose sessions have a port of their own).
///
/// A browser opens it (the page signs in and takes the code out of the address bar and its history
/// at once); a computer's program asks for it (so the code is in neither a shell's history nor the
/// process list). What follows `#` is never sent to a server, so the code reaches no log or proxy,
/// and no Referer carries it. Never hand it to the system as an address of an app's own scheme
/// (`app://…`): any program can claim a scheme and read the code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairLink {
    /// `host:port` of the page (or the session).
    pub page: String,
    /// The one-time code (`42-8317-2956`).
    pub code: String,
    /// The SHA-256 of the server's WebTransport certificate.
    pub certificate_sha256: Option<Vec<u8>>,
    /// Where computers pair and connect, when not at `page`.
    pub at: Option<String>,
}

impl PairLink {
    /// A link to the server at `page` (`host:port`) with `code`.
    pub fn new(page: impl Into<String>, code: impl Into<String>) -> Self {
        Self { page: page.into(), code: code.into(), certificate_sha256: None, at: None }
    }

    /// With the server's certificate hash.
    pub fn certificate(mut self, sha256: &[u8]) -> Self {
        self.certificate_sha256 = Some(sha256.to_vec());
        self
    }

    /// With the address computers pair and connect at.
    pub fn at(mut self, addr: impl Into<String>) -> Self {
        self.at = Some(addr.into());
        self
    }

    /// Where a computer pairs and connects: `at`, else the page's address.
    pub fn session_addr(&self) -> &str {
        self.at.as_deref().unwrap_or(&self.page)
    }

    /// Reads a link (spaces around it, and `http://` for a loopback page, are accepted).
    pub fn parse(text: &str) -> NetResult<Self> {
        let bad = |why: &str| NetError::Protocol(format!("not a pairing link: {why}"));
        let text = text.trim();
        let rest = text
            .strip_prefix("https://")
            .or_else(|| text.strip_prefix("http://"))
            .ok_or_else(|| bad("it starts with https://"))?;
        let (place, fragment) = rest.split_once('#').ok_or_else(|| bad("no #pair=… part"))?;
        let page = place.split('/').next().unwrap_or_default();
        if !is_host_port(page) {
            return Err(bad("no host:port"));
        }
        let field = |name: &str| fragment.split('&').find_map(|p| p.strip_prefix(name)).map(str::to_string);
        let code = field("pair=").ok_or_else(|| bad("no pairing code (pair=…)"))?;
        parse_code(&code).ok_or_else(|| bad("its code is not a pairing code"))?;
        let certificate_sha256 =
            field("cert=").map(|h| hex32(&h).ok_or_else(|| bad("cert= is not 64 hex digits"))).transpose()?;
        let at = field("at=");
        if at.as_deref().is_some_and(|a| !is_host_port(a)) {
            return Err(bad("at= is not host:port"));
        }
        Ok(Self { page: page.to_string(), code, certificate_sha256, at })
    }
}

impl std::fmt::Display for PairLink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "https://{}/#pair={}", self.page, self.code)?;
        if let Some(h) = &self.certificate_sha256 {
            f.write_str("&cert=")?;
            for b in h {
                write!(f, "{b:02x}")?;
            }
        }
        if let Some(at) = &self.at {
            write!(f, "&at={at}")?;
        }
        Ok(())
    }
}

fn is_host_port(s: &str) -> bool {
    s.rsplit_once(':').is_some_and(|(host, port)| !host.is_empty() && port.parse::<u16>().is_ok())
}

fn hex32(s: &str) -> Option<Vec<u8>> {
    (s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| (0..32).map(|i| u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()).collect::<Option<Vec<u8>>>())
        .flatten()
}

#[cfg(test)]
mod link_tests {
    use super::*;

    #[test]
    fn a_pairing_link_reads_back() {
        let hash = [0xab; 32];
        let link = PairLink::new("10.0.0.5:4443", "42-8317-2956").certificate(&hash);
        let text = link.to_string();
        assert_eq!(text, format!("https://10.0.0.5:4443/#pair=42-8317-2956&cert={}", "ab".repeat(32)));
        assert_eq!(PairLink::parse(&format!("  {text}\n")).unwrap(), link);
        assert_eq!(link.session_addr(), "10.0.0.5:4443");
        // A page's own link, and one whose sessions have a port of their own
        let page = PairLink::parse("https://lab:8443/#pair=42-8317-2956").unwrap();
        assert_eq!((page.certificate_sha256, page.at), (None, None));
        let at = PairLink::new("lab:8443", "42-8317-2956").at("lab:4433");
        assert_eq!(PairLink::parse(&at.to_string()).unwrap().session_addr(), "lab:4433");
    }

    #[test]
    fn a_bad_pairing_link_is_refused() {
        let cert = "ab".repeat(32);
        for bad in [
            format!("lucem://h:1/#pair=42-8317-2956&cert={cert}"),
            format!("https://h/#pair=42-8317-2956&cert={cert}"),
            "https://h:1/".to_string(),
            format!("https://h:1/#pair=nope&cert={cert}"),
            "https://h:1/#pair=42-8317-2956&cert=abcd".to_string(),
            "https://h:1/#pair=42-8317-2956&at=nowhere".to_string(),
        ] {
            assert!(PairLink::parse(&bad).is_err(), "{bad}");
        }
    }
}
