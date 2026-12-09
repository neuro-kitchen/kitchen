//! Names and ids. A path names an entity where people see it (`/session/cam0/keypoints`); an id
//! stays the same when the path is renamed, and is what links, selections and run records keep.

use std::fmt;
use std::str::FromStr;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Where an entity sits in the scene's tree: `/`-separated parts of letters, digits, `_`, `-`
/// and `.`, starting with `/`. The root is `/`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(try_from = "String", into = "String")]
#[schemars(with = "String")]
pub struct EntityPath(String);

impl EntityPath {
    /// The root, `/`.
    pub fn root() -> Self {
        Self("/".into())
    }

    /// `path` checked (`a/b` and `/a/b/` are read as `/a/b`).
    pub fn parse(path: &str) -> Result<Self, String> {
        let parts: Vec<&str> = path.split('/').filter(|p| !p.is_empty()).collect();
        for part in &parts {
            let ok = part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'));
            if !ok || *part == "." || *part == ".." {
                return Err(format!(
                    "entity path {path:?}: part {part:?} may hold only letters, digits, '_', '-', '.'"
                ));
            }
        }
        Ok(Self(format!("/{}", parts.join("/"))))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Its parts (none for the root).
    pub fn parts(&self) -> impl Iterator<Item = &str> {
        self.0.split('/').filter(|p| !p.is_empty())
    }

    /// The last part (empty for the root).
    pub fn name(&self) -> &str {
        self.parts().last().unwrap_or("")
    }

    /// The path one level up (none for the root).
    pub fn parent(&self) -> Option<EntityPath> {
        let (head, _) = self.0.rsplit_once('/')?;
        (self.0 != "/").then(|| Self(if head.is_empty() { "/".into() } else { head.into() }))
    }

    /// The child `part` (checked).
    pub fn join(&self, part: &str) -> Result<EntityPath, String> {
        Self::parse(&format!("{}/{part}", self.0))
    }

    /// Whether this path is `other` or below it.
    pub fn is_within(&self, other: &EntityPath) -> bool {
        other.0 == "/" || self.0 == other.0 || self.0.starts_with(&format!("{}/", other.0))
    }

    /// Whether this path matches `pattern`, where a `*` part matches one part and a `**` part
    /// any number (`/session/*/keypoints`, `/session/**`).
    pub fn matches(&self, pattern: &str) -> bool {
        let pat: Vec<&str> = pattern.split('/').filter(|p| !p.is_empty()).collect();
        let parts: Vec<&str> = self.parts().collect();
        glob(&pat, &parts)
    }
}

fn glob(pat: &[&str], parts: &[&str]) -> bool {
    match (pat.first(), parts.first()) {
        (None, None) => true,
        (Some(&"**"), _) => glob(&pat[1..], parts) || (!parts.is_empty() && glob(pat, &parts[1..])),
        (Some(p), Some(q)) => (*p == "*" || p == q) && glob(&pat[1..], &parts[1..]),
        _ => false,
    }
}

impl TryFrom<String> for EntityPath {
    type Error = String;
    fn try_from(s: String) -> Result<Self, String> {
        Self::parse(&s)
    }
}

impl From<EntityPath> for String {
    fn from(p: EntityPath) -> String {
        p.0
    }
}

impl FromStr for EntityPath {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        Self::parse(s)
    }
}

impl fmt::Display for EntityPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// A UUIDv7: 48 bits of milliseconds since 1970, then random bits. Sorted by creation time.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Uuid7(u128);

impl Uuid7 {
    /// A new id now.
    pub fn now() -> Self {
        let ms = web_time::SystemTime::now().duration_since(web_time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64);
        let mut random = [0u8; 10];
        // Without randomness the ids are still unique within a millisecond only by luck: the
        // time part still sorts them, and a store refuses duplicates
        let _ = getrandom::fill(&mut random);
        Self::from_parts(ms, random)
    }

    /// The id with time `ms` and these random bytes (version and variant bits set here).
    pub fn from_parts(ms: u64, random: [u8; 10]) -> Self {
        let mut b = [0u8; 16];
        b[..6].copy_from_slice(&ms.to_be_bytes()[2..]);
        b[6..].copy_from_slice(&random);
        b[6] = (b[6] & 0x0f) | 0x70;
        b[8] = (b[8] & 0x3f) | 0x80;
        Self(u128::from_be_bytes(b))
    }

    /// Milliseconds since 1970 when it was made.
    pub fn millis(&self) -> u64 {
        (self.0 >> 80) as u64
    }

    /// Parses `xxxxxxxx-xxxx-7xxx-yxxx-xxxxxxxxxxxx` (any UUID version is kept as is).
    pub fn parse(s: &str) -> Result<Self, String> {
        let hex: String = s.chars().filter(|c| *c != '-').collect();
        if hex.len() != 32 || s.len() != 36 {
            return Err(format!("{s:?} is not a UUID"));
        }
        u128::from_str_radix(&hex, 16).map(Self).map_err(|_| format!("{s:?} is not a UUID"))
    }
}

impl fmt::Display for Uuid7 {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let h = format!("{:032x}", self.0);
        write!(f, "{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
    }
}

macro_rules! uuid_id {
    ($(#[$doc:meta])* $name:ident) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
        #[serde(try_from = "String", into = "String")]
        #[schemars(with = "String")]
        pub struct $name(pub Uuid7);

        impl $name {
            /// A new id.
            pub fn new() -> Self {
                Self(Uuid7::now())
            }
        }

        impl Default for $name {
            fn default() -> Self {
                Self::new()
            }
        }

        impl TryFrom<String> for $name {
            type Error = String;
            fn try_from(s: String) -> Result<Self, String> {
                Uuid7::parse(&s).map(Self)
            }
        }

        impl From<$name> for String {
            fn from(id: $name) -> String {
                id.0.to_string()
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                self.0.fmt(f)
            }
        }
    };
}

uuid_id!(
    /// An entity's id: kept when its path changes, so links and selections survive renames.
    EntityId
);
uuid_id!(
    /// A row's id: one write of data (a sorting's units, a tracking run's keypoints).
    RowId
);

/// One part of an entity: a unit of a sorting, a ROI, a body part, a channel. Stable within its
/// entity (a unit keeps its number when others merge).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema)]
#[serde(transparent)]
pub struct InstanceKey(pub u64);
