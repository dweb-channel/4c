//! What the rest of the Web uses from this module without a browser: identities,
//! ChatGPT conversation addresses, and the shape of a surface's state. A build
//! without the `browser-automation` feature keeps this file.
use serde_json::{Value, json};

// Browser ownership includes the provider: changing runtime must retire the old
// window and its manual-close marker without changing the Actor's task identity.
pub(crate) fn actor_identity(actor: &cccc_contracts::Actor) -> String {
    format!(
        "{:?}:{}",
        actor.runtime,
        cccc_core::actors::generation_identity(actor)
    )
}

#[derive(Debug)]
pub(crate) struct BrowserSurfaceContentChanged;

impl std::fmt::Display for BrowserSurfaceContentChanged {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("the shared browser session has a different initial URL")
    }
}

impl std::error::Error for BrowserSurfaceContentChanged {}

pub(super) fn idle() -> Value {
    json!({
        "active":false,"state":"idle","message":"No browser surface session is active for this slot.",
        "width":0,"height":0,"last_frame_seq":0,"controller_attached":false,
        "viewer":{"kind":"screencast","vnc":{"available":false,"error":"browser_surface_not_active"}}
    })
}

pub(crate) const BOUND_CONVERSATION_ERROR_MARKER: &str = "chatgpt_bound_conversation_unavailable:";

pub(crate) enum PromptSubmissionOutcome {
    Verified(Value),
    Deferred(Value),
    Ambiguous(Value),
}

pub(crate) fn is_chatgpt_url(value: &str) -> bool {
    reqwest::Url::parse(value).is_ok_and(|url| {
        url.host_str().is_some_and(|host| {
            let host = host.trim_end_matches('.').to_ascii_lowercase();
            host == "chatgpt.com" || host.ends_with(".chatgpt.com")
        })
    })
}

pub(crate) fn has_chatgpt_conversation_route(value: &str) -> bool {
    if !is_chatgpt_url(value) {
        return false;
    }
    reqwest::Url::parse(value)
        .ok()
        .and_then(|url| chatgpt_conversation_id(&url))
        .is_some()
}

pub(crate) fn normalized_chatgpt_conversation_url(value: &str) -> Option<String> {
    if !is_chatgpt_url(value) {
        return None;
    }
    let mut url = reqwest::Url::parse(value).ok()?;
    if url.scheme() != "https" {
        return None;
    }
    let conversation_id = chatgpt_conversation_id(&url)?;
    if provisional_conversation_id(&conversation_id) {
        return None;
    }
    url.set_query(None);
    url.set_fragment(None);
    Some(url.to_string())
}

pub(super) fn chatgpt_conversation_identity(value: &str) -> Option<(String, Option<u16>, String)> {
    let normalized = normalized_chatgpt_conversation_url(value)?;
    let url = reqwest::Url::parse(&normalized).ok()?;
    if !url.username().is_empty() || url.password().is_some() {
        return None;
    }
    Some((
        url.host_str()?.to_owned(),
        url.port(),
        chatgpt_conversation_id(&url)?,
    ))
}

pub(crate) fn conversation_target_matches(expected: &str, observed: &str) -> bool {
    if let (Some(expected), Some(observed)) = (
        chatgpt_conversation_identity(expected),
        chatgpt_conversation_identity(observed),
    ) {
        return expected == observed;
    }
    normalized_chatgpt_conversation_url(expected)
        .zip(normalized_chatgpt_conversation_url(observed))
        .is_some_and(|(expected, observed)| expected == observed)
}

pub(super) fn conversation_route_id(url: &reqwest::Url) -> Option<String> {
    let segments = url.path_segments()?.collect::<Vec<_>>();
    segments.windows(2).find_map(|pair| {
        (matches!(pair[0], "c" | "chat" | "app") && !pair[1].is_empty()).then(|| pair[1].to_owned())
    })
}

pub(super) fn chatgpt_conversation_id(url: &reqwest::Url) -> Option<String> {
    let segments = url.path_segments()?.collect::<Vec<_>>();
    segments
        .windows(2)
        .find_map(|pair| (pair[0] == "c" && !pair[1].is_empty()).then(|| pair[1].to_owned()))
}

pub(super) fn provisional_conversation_id(value: &str) -> bool {
    let value = value.trim().to_ascii_uppercase();
    value.starts_with("WEB:")
        || value.starts_with("WEB%3A")
        || value.starts_with("LOCAL-CHATGPT:")
        || value.starts_with("LOCAL-CHATGPT%3A")
}

// CCCC's setup message, around the one-time code. The route sends it; the guard
// in `pairing.rs` recognizes a copy that an interrupted attempt left unsent in the composer.
pub(super) const PROMPT_HEAD: &str = "Connect this conversation to the Actor selected in CCCC. Send this temporary CCCC pairing code to cccc_pair through the same CCCC connector: {\"code\":\"";
pub(super) const PROMPT_TAIL: &str = "\"}. This records a pending link; reply with the returned receipt exactly as plain text so CCCC can verify this window and activate the link. Subsequent CCCC tool calls will use that Actor's configured permissions. This setup does not read workspace files or run tasks; wait for the next task message. If ChatGPT requires my approval, ask me. If the call is blocked or fails, report the error.";

pub(crate) fn pairing_prompt(code: &str) -> String {
    format!("{PROMPT_HEAD}{code}{PROMPT_TAIL}")
}
