//! Per-author signed event chains (§7). The envelope stays CCCS v1; replication
//! metadata travels in `data.sg`. Each author's events are numbered without gaps
//! and each names the hash of the author's previous event, so an altered,
//! dropped or reordered event breaks the chain on every replica.
use super::{Hlc, Roster, agent_owner, sha256_hex, user_principal, verify};
use crate::instance_identity::InstanceIdentity;
use cccc_contracts::Event;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SgMeta {
    pub author: String,
    pub seq: u64,
    pub hlc: String,
    /// SHA-256 hex of the author's previous event; empty for seq 1.
    pub prev: String,
    #[serde(default)]
    pub sig: String,
}

impl SgMeta {
    #[must_use]
    pub fn of(event: &Event) -> Option<Self> {
        serde_json::from_value(event.data.get("sg")?.clone()).ok()
    }
}

/// The last accepted event of one author: what the next one must follow.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChainHead {
    pub seq: u64,
    pub hash: String,
}

#[derive(Debug, PartialEq, Eq, thiserror::Error)]
pub enum EventChainError {
    #[error("the event has no shared-Group metadata")]
    Unsealed,
    #[error("the event belongs to another Group")]
    WrongGroup,
    #[error("{0} is not a member of this Group")]
    UnknownAuthor(String),
    #[error("{author} was removed; seq {seq} is after its last accepted event")]
    Removed { author: String, seq: u64 },
    #[error("seq {seq} of {author} is already held")]
    AlreadyHeld { author: String, seq: u64 },
    #[error("seq {seq} of {author} arrived before seq {expected}")]
    Gap {
        author: String,
        seq: u64,
        expected: u64,
    },
    #[error("seq {seq} of {author} does not follow the author's previous event")]
    BrokenChain { author: String, seq: u64 },
    #[error("the signature of {author} seq {seq} does not verify")]
    BadSignature { author: String, seq: u64 },
    #[error("the clock value is malformed")]
    BadClock,
    #[error("{author} may not write {what}")]
    Unauthorized { author: String, what: String },
}

/// Signing material: the canonical event (sorted keys, compact) without `data.sg.sig`.
fn material(event: &Event) -> Vec<u8> {
    let mut value = serde_json::to_value(event).expect("an event always serializes");
    if let Some(sg) = value.pointer_mut("/data/sg").and_then(Value::as_object_mut) {
        sg.remove("sig");
    }
    serde_json::to_vec(&value).expect("a JSON value always serializes")
}

/// SHA-256 hex of the complete canonical event, signature included.
#[must_use]
pub fn event_hash(event: &Event) -> String {
    sha256_hex(&serde_json::to_vec(event).expect("an event always serializes"))
}

/// Seal a locally authored event: attach `data.sg` and sign it. Returns the new head.
pub fn seal_event(
    identity: &InstanceIdentity,
    event: &mut Event,
    author: &str,
    head: &ChainHead,
    hlc: Hlc,
) -> io::Result<ChainHead> {
    let seq = head.seq + 1;
    event.data.insert(
        "sg".into(),
        json!({"author": author, "seq": seq, "hlc": hlc.to_string(), "prev": head.hash}),
    );
    let sig = identity.sign(&material(event))?;
    if let Some(Value::Object(sg)) = event.data.get_mut("sg") {
        sg.insert("sig".into(), Value::String(sig));
    }
    Ok(ChainHead {
        seq,
        hash: event_hash(event),
    })
}

/// Check an imported event against the roster and its author's current head (§7).
/// On success returns the event's metadata and the author's new head.
pub fn verify_event(
    roster: &Roster,
    event: &Event,
    head: &ChainHead,
) -> Result<(SgMeta, ChainHead), EventChainError> {
    let meta = SgMeta::of(event).ok_or(EventChainError::Unsealed)?;
    if event.group_id != roster.group_id {
        return Err(EventChainError::WrongGroup);
    }
    let author = roster
        .member(&meta.author)
        .ok_or_else(|| EventChainError::UnknownAuthor(meta.author.clone()))?;
    let (name, seq) = (meta.author.clone(), meta.seq);
    if author
        .removed
        .as_ref()
        .is_some_and(|removed| seq > removed.final_seq)
    {
        return Err(EventChainError::Removed { author: name, seq });
    }
    if seq <= head.seq {
        return Err(EventChainError::AlreadyHeld { author: name, seq });
    }
    if seq != head.seq + 1 {
        return Err(EventChainError::Gap {
            author: name,
            seq,
            expected: head.seq + 1,
        });
    }
    if meta.prev != head.hash {
        return Err(EventChainError::BrokenChain { author: name, seq });
    }
    if Hlc::parse(&meta.hlc).is_none() {
        return Err(EventChainError::BadClock);
    }
    if !verify(&author.key, &meta.sig, &material(event)) {
        return Err(EventChainError::BadSignature { author: name, seq });
    }
    check_authority(roster, event, &meta.author)?;
    let head = ChainHead {
        seq,
        hash: event_hash(event),
    };
    Ok((meta, head))
}

/// Whether `author` may write this event (§9). The event's own principal must be
/// the author's person, one of the author's agents, or the author's daemon.
pub fn check_authority(
    roster: &Roster,
    event: &Event,
    author: &str,
) -> Result<(), EventChainError> {
    let deny = |what: String| EventChainError::Unauthorized {
        author: author.into(),
        what,
    };
    let is_owner = roster.owner().handle == author;
    let principal_ok = match event.by.as_str() {
        // Only the owner speaks as the system; a member's own system events stay
        // on its replica. Agent cards are signed by `system` from any member and
        // are checked by agent ownership below.
        "system" => is_owner || event.kind == super::append::AGENT_KIND,
        "" | "user" => false,
        by => match by.strip_prefix("user:") {
            Some(handle) => handle == author,
            None => agent_owner(by, roster) == author,
        },
    };
    if !principal_ok {
        return Err(deny(format!("as {:?}", event.by)));
    }
    if event.kind.starts_with("group.") && !is_owner {
        return Err(deny(format!("{} (owner only)", event.kind)));
    }
    if event.kind.starts_with("actor.") || event.kind == super::append::AGENT_KIND {
        for actor in referenced_actors(event) {
            if agent_owner(&actor, roster) != author {
                return Err(deny(format!("{} for agent {actor}", event.kind)));
            }
        }
    }
    if event.kind == "runtime.delivery" {
        // Only the member hosting the recipient records its delivery.
        for actor in referenced_actors(event) {
            if agent_owner(&actor, roster) != author {
                return Err(deny(format!("a delivery to {actor}")));
            }
        }
    }
    Ok(())
}

fn referenced_actors(event: &Event) -> Vec<String> {
    let mut actors = Vec::new();
    if let Some(id) = event.data.get("actor_id").and_then(Value::as_str) {
        actors.push(id.to_owned());
    }
    if let Some(id) = event
        .data
        .get("actor")
        .and_then(|actor| actor.get("id"))
        .and_then(Value::as_str)
    {
        actors.push(id.to_owned());
    }
    actors
}

/// Rewrite a locally typed `user` principal as this member's person (§6).
#[must_use]
pub fn resolve_user(principal: &str, own_handle: &str) -> String {
    if principal == "user" {
        user_principal(own_handle)
    } else {
        principal.to_owned()
    }
}
