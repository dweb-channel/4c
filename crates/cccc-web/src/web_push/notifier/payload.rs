use std::collections::HashMap;

use cccc_contracts::needs_you::{NeedsYouItem, NeedsYouKind};
use cccc_contracts::{Event, reply_question};
use serde_json::{Value, json};

use super::super::store::is_page_origin;

const TITLE_CHARS: usize = 80;
const BODY_CHARS: usize = 140;

pub(super) struct GroupNames {
    pub(super) title: String,
    pub(super) actors: HashMap<String, String>,
}

impl GroupNames {
    pub(super) fn unknown(group_id: &str) -> Self {
        Self {
            title: group_id.to_owned(),
            actors: HashMap::new(),
        }
    }
}

pub(super) fn request_key(event: &Event) -> String {
    format!("{}:{}", event.group_id, event.id)
}

/// The Group a request key names.
pub(super) fn request_group(request: &str) -> Option<&str> {
    request.split_once(':').map(|(group_id, _)| group_id)
}

/// The notification's title and one-line body: Group and sender, then the
/// question a request asks, or the message text.
pub(super) fn summary(event: &Event, names: &GroupNames) -> (String, String) {
    let sender = names
        .actors
        .get(&event.by)
        .map_or(event.by.as_str(), String::as_str);
    let title = shorten(&format!("{} · {sender}", names.title), TITLE_CHARS);
    let text = match reply_question::stored(&event.data) {
        reply_question::Stored::Valid(question) => question.prompt,
        _ => event
            .data
            .get("text")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
    };
    (title, shorten(&text, BODY_CHARS))
}

fn shorten(text: &str, limit: usize) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().count() <= limit {
        return line;
    }
    let mut short = line.chars().take(limit - 1).collect::<String>();
    short.push('…');
    short
}

/// One declarative push message (W3C Push API) for every browser. A browser
/// that supports them shows it itself and opens `navigate` when it is
/// clicked; any other hands it to the service worker, which reads the same
/// fields. `None` unless the origin is one a binding could have stored: a
/// browser drops a declarative message without a link, and opens the link
/// it is given.
pub(super) fn payload(
    event: &Event,
    request: bool,
    title: &str,
    body: &str,
    origin: &str,
) -> Option<Vec<u8>> {
    if !is_page_origin(origin) {
        return None;
    }
    let mut navigate = url::Url::parse(origin).ok()?.join("/ui/").ok()?;
    navigate
        .query_pairs_mut()
        .append_pair("group", &event.group_id)
        .append_pair("event", &event.id);
    let envelope = json!({
        "web_push": 8030,
        "notification": {
            "title": title,
            "body": body,
            "navigate": navigate.as_str(),
            "tag": request_key(event),
            "data": {
                "v": 1,
                "kind": if request { "request" } else { "message" },
                "group_id": event.group_id,
                "event_id": event.id,
            },
        },
    });
    Some(envelope.to_string().into_bytes())
}

pub(super) fn urgent_item_fingerprint(item: &NeedsYouItem) -> String {
    match item.kind {
        NeedsYouKind::WaitingApproval => {
            let req = item.action_payload["request_id"]
                .as_str()
                .unwrap_or(&item.since);
            format!("approval:{}:{}:{req}", item.group_id, item.actor_id)
        }
        NeedsYouKind::MemberError => {
            format!("error:{}:{}:{}", item.group_id, item.actor_id, item.since)
        }
        _ => format!("{:?}:{}:{}", item.kind, item.group_id, item.since),
    }
}

pub(super) fn urgent_payload(
    item: &NeedsYouItem,
    fingerprint: &str,
    names: Option<&GroupNames>,
    origin: &str,
) -> Option<Vec<u8>> {
    if !is_page_origin(origin) {
        return None;
    }
    let mut navigate = url::Url::parse(origin).ok()?.join("/ui/").ok()?;
    navigate
        .query_pairs_mut()
        .append_pair("group", &item.group_id);
    let group_title = names.map_or(item.group_id.as_str(), |n| n.title.as_str());
    let actor_label = names
        .and_then(|n| n.actors.get(&item.actor_id))
        .map_or(item.actor_id.as_str(), String::as_str);
    let (prefix, kind_str) = match item.kind {
        NeedsYouKind::WaitingApproval => ("Approval needed", "approval"),
        NeedsYouKind::MemberError => ("Member error", "member_error"),
        _ => ("Needs attention", "request"),
    };
    let title = shorten(
        &format!("{prefix} · {group_title} · {actor_label}"),
        TITLE_CHARS,
    );
    let body = shorten(
        if item.summary.trim().is_empty() {
            prefix
        } else {
            &item.summary
        },
        BODY_CHARS,
    );
    let envelope = json!({
        "web_push": 8030,
        "notification": {
            "title": title,
            "body": body,
            "navigate": navigate.as_str(),
            "tag": fingerprint,
            "data": {
                "v": 1,
                "kind": kind_str,
                "group_id": item.group_id,
                "actor_id": item.actor_id,
            },
        },
    });
    Some(envelope.to_string().into_bytes())
}
