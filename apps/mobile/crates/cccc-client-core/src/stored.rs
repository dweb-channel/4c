//! Persisted pairing record: what the shell writes to the platform secret
//! store so a pairing survives the app being killed.
//!
//! The record is versioned JSON. Loading re-runs every pairing rule
//! (endpoint, token, name limits) by rebuilding the v1 pairing payload and
//! parsing it again, so a record edited or corrupted at rest can never
//! yield a pairing the scanner itself would have refused.

use std::fmt;

use serde_json::{Value, json};

use crate::pairing::{Pairing, PairingError};

/// Current record format. Bump on any incompatible change; older apps
/// then refuse the record instead of misreading it.
pub const STORED_PAIRING_FORMAT: u64 = 1;

/// Largest record accepted from storage. A valid record is a few hundred
/// bytes; anything larger is not ours.
const MAX_RECORD_BYTES: usize = 4096;

/// Serialize a pairing for the platform secret store.
pub fn encode_pairing(pairing: &Pairing) -> String {
    json!({
        "format": STORED_PAIRING_FORMAT,
        "endpoint": pairing.endpoint.origin(),
        "token": pairing.token,
        "name": pairing.name,
    })
    .to_string()
}

/// Read a pairing back from the platform secret store.
pub fn decode_pairing(record: &str) -> Result<Pairing, StoredPairingError> {
    if record.len() > MAX_RECORD_BYTES {
        return Err(StoredPairingError::Corrupt);
    }
    let value: Value = serde_json::from_str(record).map_err(|_| StoredPairingError::Corrupt)?;
    let object = value.as_object().ok_or(StoredPairingError::Corrupt)?;
    match object.get("format").and_then(Value::as_u64) {
        Some(STORED_PAIRING_FORMAT) => {}
        Some(_) => return Err(StoredPairingError::UnsupportedFormat),
        None => return Err(StoredPairingError::Corrupt),
    }
    if object.len() != 4 {
        return Err(StoredPairingError::Corrupt);
    }
    let field = |key: &str| {
        object
            .get(key)
            .and_then(Value::as_str)
            .ok_or(StoredPairingError::Corrupt)
    };
    let payload = format!(
        "cccc://pair?v=1&endpoint={}&token={}&name={}",
        percent_encode(field("endpoint")?),
        percent_encode(field("token")?),
        percent_encode(field("name")?),
    );
    Pairing::parse(&payload).map_err(StoredPairingError::Invalid)
}

fn percent_encode(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for byte in raw.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoredPairingError {
    /// Not a record this app wrote (unreadable, wrong shape, extra keys).
    Corrupt,
    /// Written by a newer app with a format this one does not understand.
    UnsupportedFormat,
    /// Well-formed record whose contents fail the pairing rules.
    Invalid(PairingError),
}

impl fmt::Display for StoredPairingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Corrupt => f.write_str("saved pairing is unreadable; pair again"),
            Self::UnsupportedFormat => {
                f.write_str("saved pairing was written by a newer app; update or pair again")
            }
            Self::Invalid(error) => write!(f, "saved pairing is no longer valid: {error}"),
        }
    }
}

impl std::error::Error for StoredPairingError {}

#[cfg(test)]
mod tests {
    use super::*;

    fn pairing(name: &str) -> Pairing {
        Pairing::parse(&format!(
            "cccc://pair?v=1&endpoint=https%3A%2F%2Fhome.example.ts.net%3A8443&token=tok_a%2Bb%3D&name={name}"
        ))
        .expect("pairing")
    }

    #[test]
    fn round_trips_endpoint_token_and_name() {
        for name in ["Home", "My%20Mac%20%C2%B7%20%E5%AE%B6", ""] {
            let original = pairing(name);
            let decoded = decode_pairing(&encode_pairing(&original)).expect("decode");
            assert_eq!(decoded, original, "{name}");
        }
    }

    #[test]
    fn refuses_records_that_are_not_ours() {
        for bad in [
            "",
            "not json",
            "[]",
            r#"{"endpoint":"https://a.example","token":"t","name":""}"#,
            r#"{"format":1,"endpoint":"https://a.example","token":"t"}"#,
            r#"{"format":1,"endpoint":"https://a.example","token":"t","name":"","x":1}"#,
            r#"{"format":1,"endpoint":"https://a.example","token":7,"name":""}"#,
        ] {
            assert_eq!(
                decode_pairing(bad),
                Err(StoredPairingError::Corrupt),
                "{bad}"
            );
        }
        assert_eq!(
            decode_pairing(&"x".repeat(MAX_RECORD_BYTES + 1)),
            Err(StoredPairingError::Corrupt)
        );
    }

    #[test]
    fn newer_formats_are_reported_not_misread() {
        assert_eq!(
            decode_pairing(r#"{"format":2,"endpoint":"https://a.example","token":"t","name":""}"#),
            Err(StoredPairingError::UnsupportedFormat)
        );
    }

    #[test]
    fn stored_contents_still_pass_pairing_rules() {
        assert_eq!(
            decode_pairing(
                r#"{"format":1,"endpoint":"http://evil.example","token":"t","name":""}"#
            ),
            Err(StoredPairingError::Invalid(PairingError::InsecureEndpoint))
        );
        assert_eq!(
            decode_pairing(
                r#"{"format":1,"endpoint":"https://a.example","token":"has space","name":""}"#
            ),
            Err(StoredPairingError::Invalid(PairingError::BadToken))
        );
    }
}
