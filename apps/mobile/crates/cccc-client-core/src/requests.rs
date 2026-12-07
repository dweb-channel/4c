//! Request construction for the daemon HTTP API. The shell injects the
//! actual transport; everything here is pure and testable. Auth is the
//! existing access-token Bearer scheme (`crates/cccc-web/src/auth.rs`) —
//! Bearer writes are exempt from the cookie CSRF origin check, which is
//! what makes a native client possible without new daemon surface.

use serde_json::{Value, json};

use crate::pairing::Pairing;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: &'static str,
    pub url: String,
    pub authorization: String,
    pub body: Option<String>,
}

pub(crate) fn authorized(
    pairing: &Pairing,
    method: &'static str,
    path: &str,
    body: Option<Value>,
) -> HttpRequest {
    HttpRequest {
        method,
        url: pairing.endpoint.url(path),
        authorization: format!("Bearer {}", pairing.token),
        body: body.map(|value| value.to_string()),
    }
}

/// Percent-encode one path segment. Group/event ids are daemon-generated,
/// but they arrive from the network; never interpolate them raw, or a
/// crafted id could walk the path (`../`) into another endpoint.
fn segment(raw: &str) -> String {
    // A bare "." or ".." segment survives percent-encoding of slashes
    // and is then collapsed by URL normalization in the transport,
    // walking the path exactly as a raw "../" would. Encode its dots.
    if matches!(raw, "." | "..") {
        return raw.replace('.', "%2E");
    }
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

pub fn summary_request(pairing: &Pairing) -> HttpRequest {
    authorized(pairing, "GET", "/api/v1/reply-requests/summary", None)
}

pub fn pending_request(pairing: &Pairing, group_id: &str) -> HttpRequest {
    authorized(
        pairing,
        "GET",
        &format!(
            "/api/v1/groups/{}/reply-requests/pending?limit=50",
            segment(group_id)
        ),
        None,
    )
}

/// One answer to one Waiting item. `client_id` is the idempotency key the
/// daemon requires: a retry with the same id returns the first result
/// instead of answering twice, so the shell must reuse it across retries
/// of the same tap and mint a fresh one per new answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnswerRequest {
    Option { option_id: String },
    Text { text: String },
    OptionWithNote { option_id: String, note: String },
}

impl AnswerRequest {
    fn answer_json(&self) -> Result<Value, AnswerError> {
        match self {
            Self::Option { option_id } => {
                check_option_id(option_id)?;
                Ok(json!({"v": 1, "option_id": option_id}))
            }
            Self::Text { text } => {
                check_text(text)?;
                Ok(json!({"v": 1, "text": text}))
            }
            Self::OptionWithNote { option_id, note } => {
                check_option_id(option_id)?;
                check_text(note)?;
                Ok(json!({"v": 2, "option_id": option_id, "note": note}))
            }
        }
    }

    pub fn build(
        &self,
        pairing: &Pairing,
        group_id: &str,
        event_id: &str,
        client_id: &str,
    ) -> Result<HttpRequest, AnswerError> {
        if client_id.trim().is_empty() || client_id.chars().count() > 200 {
            return Err(AnswerError::BadClientId);
        }
        Ok(authorized(
            pairing,
            "POST",
            &format!(
                "/api/v1/groups/{}/messages/{}/reply-request/answer",
                segment(group_id),
                segment(event_id)
            ),
            Some(json!({"client_id": client_id, "answer": self.answer_json()?})),
        ))
    }
}

fn check_option_id(option_id: &str) -> Result<(), AnswerError> {
    if matches!(option_id, "A" | "B" | "C" | "D") {
        Ok(())
    } else {
        Err(AnswerError::BadOptionId)
    }
}

fn check_text(text: &str) -> Result<(), AnswerError> {
    // Mirror the contract limit (MAX_ANSWER_CHARS, scalar values) so the
    // user gets a local refusal instead of a daemon round trip.
    if text.trim().is_empty() || text.chars().count() > 4000 {
        Err(AnswerError::BadText)
    } else {
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AnswerError {
    BadOptionId,
    BadText,
    BadClientId,
}

impl std::fmt::Display for AnswerError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let message = match self {
            Self::BadOptionId => "option id must be one of A, B, C, D",
            Self::BadText => "answer text must be 1-4000 characters",
            Self::BadClientId => "client_id must be 1-200 characters",
        };
        f.write_str(message)
    }
}

impl std::error::Error for AnswerError {}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pairing::Pairing;

    fn pairing() -> Pairing {
        Pairing::parse(
            "cccc://pair?v=1&endpoint=https%3A%2F%2Fhome.example.ts.net&token=tok_abc123",
        )
        .expect("pairing")
    }

    #[test]
    fn summary_and_pending_requests_carry_bearer_auth() {
        let summary = summary_request(&pairing());
        assert_eq!(summary.method, "GET");
        assert_eq!(
            summary.url,
            "https://home.example.ts.net/api/v1/reply-requests/summary"
        );
        assert_eq!(summary.authorization, "Bearer tok_abc123");
        let pending = pending_request(&pairing(), "g1");
        assert!(
            pending
                .url
                .ends_with("/groups/g1/reply-requests/pending?limit=50")
        );
    }

    #[test]
    fn path_segments_cannot_walk_to_another_endpoint() {
        let pending = pending_request(&pairing(), "../access-tokens");
        assert!(
            pending.url.contains("/groups/..%2Faccess-tokens/"),
            "{}",
            pending.url
        );
        // Bare dot segments must not survive for URL normalization to
        // collapse into a different endpoint.
        let dotdot = pending_request(&pairing(), "..");
        assert!(
            dotdot.url.contains("/groups/%2E%2E/reply-requests/pending"),
            "{}",
            dotdot.url
        );
    }

    #[test]
    fn answer_builds_contract_shapes() {
        let option = AnswerRequest::Option {
            option_id: "A".into(),
        }
        .build(&pairing(), "g1", "evt1", "tap-1")
        .expect("option answer");
        assert_eq!(option.method, "POST");
        assert!(option.url.ends_with("/messages/evt1/reply-request/answer"));
        assert_eq!(
            option.body.as_deref(),
            Some(r#"{"answer":{"option_id":"A","v":1},"client_id":"tap-1"}"#)
        );
        let noted = AnswerRequest::OptionWithNote {
            option_id: "B".into(),
            note: "after CI".into(),
        }
        .build(&pairing(), "g1", "evt1", "tap-2")
        .expect("noted answer");
        assert!(noted.body.expect("body").contains(r#""v":2"#));
    }

    #[test]
    fn invalid_answers_are_refused_locally() {
        let pairing = pairing();
        assert_eq!(
            AnswerRequest::Option {
                option_id: "Z".into()
            }
            .build(&pairing, "g1", "e", "tap"),
            Err(AnswerError::BadOptionId)
        );
        assert_eq!(
            AnswerRequest::Text { text: "  ".into() }.build(&pairing, "g1", "e", "tap"),
            Err(AnswerError::BadText)
        );
        assert_eq!(
            AnswerRequest::Text {
                text: "x".repeat(4001)
            }
            .build(&pairing, "g1", "e", "tap"),
            Err(AnswerError::BadText)
        );
        assert_eq!(
            AnswerRequest::Text { text: "ok".into() }.build(&pairing, "g1", "e", ""),
            Err(AnswerError::BadClientId)
        );
    }
}
