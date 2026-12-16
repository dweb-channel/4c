//! Shared Groups (docs/standards/CCCC_SHARED_GROUP_V1.md): one Group replicated
//! across several people's instances. This module holds the pure, transport-free
//! parts: the owner-signed roster, join keys, per-author signed event chains,
//! hybrid logical clocks, version vectors and their owner-only storage.
use std::collections::BTreeMap;
use std::io;

pub mod agents;
pub mod append;
pub mod chain;
pub mod import;
pub mod join_key;
pub mod roster;
pub mod store;
#[cfg(test)]
#[path = "shared_group/tests.rs"]
mod tests;

pub use chain::{EventChainError, SgMeta, event_hash, seal_event, verify_event};
pub use join_key::JoinKey;
pub use roster::{Removed, Roster, RosterError, RosterMember};
pub use store::SharedGroupStore;

/// QUIC ALPN for shared-Group traffic (§3).
pub const SHARED_GROUP_ALPN: &[u8] = b"cccc-shared-group/1";
/// v1 limits (§19.1).
pub const MAX_MEMBER_INSTANCES: usize = 64;
pub const MAX_AGENTS: usize = 256;
/// An event this far ahead of the receiver's clock is held (§10).
pub const MAX_CLOCK_LEAD_MS: u64 = 5 * 60 * 1000;

/// A handle is 2-12 lowercase ASCII letters or digits, starting with a letter (§2).
pub fn validate_handle(value: &str) -> io::Result<()> {
    let ok = (2..=12).contains(&value.len())
        && value.as_bytes()[0].is_ascii_lowercase()
        && value
            .bytes()
            .all(|byte| byte.is_ascii_lowercase() || byte.is_ascii_digit());
    if ok {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a handle is 2-12 lowercase letters or digits, starting with a letter",
        ))
    }
}

/// Derive a free handle from a display name: its ASCII letters and digits,
/// lowercased, then a number when that handle was ever used in this Group.
#[must_use]
pub fn derive_handle(name: &str, taken: &[&str]) -> String {
    derive_handle_avoiding(name, taken, &[])
}

/// `derive_handle`, also skipping any handle that an existing agent ID already
/// starts with (`<handle>-`). Agent ownership follows the prefix (§6), so a new
/// member whose handle matched an earlier agent would take that agent's history.
#[must_use]
pub fn derive_handle_avoiding(name: &str, taken: &[&str], agent_ids: &[String]) -> String {
    let free = |candidate: &str| {
        !taken.contains(&candidate)
            && !agent_ids.iter().any(|id| {
                id.strip_prefix(candidate)
                    .is_some_and(|rest| rest.starts_with('-'))
            })
    };
    let mut base: String = name
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|ch| ch.to_ascii_lowercase())
        .skip_while(char::is_ascii_digit)
        .take(10)
        .collect();
    if base.len() < 2 {
        base = "member".into();
    }
    if free(&base) {
        return base;
    }
    (2..)
        .map(|number| format!("{base}{number}"))
        .find(|candidate| free(candidate))
        .expect("an unbounded range always yields a free handle")
}

/// Who may own an agent ID (§6): a member's agents are `<handle>-<name>`; any
/// other ID belongs to the owner.
#[must_use]
pub fn agent_owner<'a>(actor_id: &str, roster: &'a Roster) -> &'a str {
    roster
        .members
        .iter()
        .filter(|member| member.key != roster.owner_key)
        .find(|member| {
            actor_id
                .strip_prefix(member.handle.as_str())
                .is_some_and(|rest| rest.starts_with('-'))
        })
        .map_or_else(
            || roster.owner().handle.as_str(),
            |member| member.handle.as_str(),
        )
}

/// The principal a person has in a shared Group (§6).
#[must_use]
pub fn user_principal(handle: &str) -> String {
    format!("user:{handle}")
}

/// A hybrid logical clock value, `<unix_ms>-<counter>` (§10).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Hlc {
    pub ms: u64,
    pub counter: u32,
}

impl Hlc {
    #[must_use]
    pub fn parse(value: &str) -> Option<Self> {
        let (ms, counter) = value.split_once('-')?;
        Some(Self {
            ms: ms.parse().ok()?,
            counter: counter.parse().ok()?,
        })
    }

    /// The next value for a local append: after both the wall clock and every
    /// value seen so far.
    #[must_use]
    pub fn tick(self, now_ms: u64) -> Self {
        if now_ms > self.ms {
            Self {
                ms: now_ms,
                counter: 0,
            }
        } else {
            Self {
                ms: self.ms,
                counter: self.counter + 1,
            }
        }
    }

    /// Whether an incoming value runs too far ahead of the local clock (§10).
    #[must_use]
    pub fn too_far_ahead(self, now_ms: u64) -> bool {
        self.ms > now_ms.saturating_add(MAX_CLOCK_LEAD_MS)
    }
}

impl std::fmt::Display for Hlc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}-{}", self.ms, self.counter)
    }
}

/// The highest contiguous `seq` held per author handle (§7).
pub type VersionVector = BTreeMap<String, u64>;

/// What `have` lacks of `theirs`: per author, the first missing seq and the last.
#[must_use]
pub fn missing(have: &VersionVector, theirs: &VersionVector) -> Vec<(String, u64, u64)> {
    theirs
        .iter()
        .filter_map(|(author, &last)| {
            let held = have.get(author).copied().unwrap_or(0);
            (last > held).then(|| (author.clone(), held + 1, last))
        })
        .collect()
}

pub(crate) fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::Digest;
    let digest = sha2::Sha256::digest(bytes);
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// Verify an Ed25519 signature by a raw base64 instance public key.
pub(crate) fn verify(key_b64: &str, signature: &str, material: &[u8]) -> bool {
    crate::instance_identity::peer_id_from_public_key(key_b64).is_some_and(|peer_id| {
        crate::instance_identity::verify_signature(&peer_id, key_b64, signature, material)
    })
}
