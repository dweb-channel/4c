//! The Waiting queue model: pending reply requests addressed to the user.
//!
//! Shapes mirror the daemon's existing HTTP API (see
//! `web/src/services/api/pendingReplies.ts`): a per-Group summary, then a
//! page of ledger events per Group. Structured questions follow
//! `crates/cccc-contracts/src/reply_question.rs`; a malformed or unknown
//! question degrades to plain text, never to a guessed choice.

use serde_json::Value;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupWaiting {
    pub group_id: String,
    /// `None` when the daemon could not read the Group (`state: unknown`).
    pub pending: Option<u64>,
    pub oldest_ts: Option<String>,
    /// Opaque per-Group revision from the summary, when the daemon sends
    /// one. Equal revisions mean the pending page has not changed, so the
    /// shell may reuse what it fetched last time.
    pub revision: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QuestionOption {
    pub id: String,
    pub label: String,
    pub consequence: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Question {
    pub context: String,
    pub prompt: String,
    pub options: Vec<QuestionOption>,
    pub recommended_option_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WaitingItem {
    pub group_id: String,
    pub event_id: String,
    pub ts: String,
    pub by: String,
    pub text: String,
    /// `None` for an ordinary message or an unavailable question; the UI
    /// then offers free-text reply only.
    pub question: Option<Question>,
}

fn result(body: &Value) -> Option<&Value> {
    // API envelope: {"ok":true,"result":{...}}. Refuse anything else
    // rather than rendering a foreign service's JSON as a queue.
    if body.get("ok").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    body.get("result")
}

pub fn parse_summary(body: &Value) -> Vec<GroupWaiting> {
    let Some(groups) = result(body)
        .and_then(|result| result.get("groups"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    groups
        .iter()
        .filter_map(|group| {
            Some(GroupWaiting {
                group_id: group.get("group_id")?.as_str()?.to_owned(),
                pending: group.get("pending").and_then(Value::as_u64),
                oldest_ts: group
                    .get("oldest_ts")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                revision: group
                    .get("revision")
                    .and_then(Value::as_str)
                    .filter(|revision| !revision.is_empty())
                    .map(str::to_owned),
            })
        })
        .collect()
}

fn parse_question(data: &Value) -> Option<Question> {
    let question = data.get("question")?;
    if question.get("v").and_then(Value::as_u64) != Some(1) {
        return None;
    }
    let prompt = question.get("prompt")?.as_str()?.trim();
    if prompt.is_empty() {
        return None;
    }
    let mut options = Vec::new();
    if let Some(raw_options) = question.get("options").and_then(Value::as_array) {
        // The contract offers two to four options with ids A-D; anything
        // else is not a question we may present as tappable choices.
        if !(2..=4).contains(&raw_options.len()) {
            return None;
        }
        for (index, option) in raw_options.iter().enumerate() {
            let expected_id = ["A", "B", "C", "D"][index];
            if option.get("id").and_then(Value::as_str) != Some(expected_id) {
                return None;
            }
            let label = option.get("label")?.as_str()?.trim();
            if label.is_empty() {
                return None;
            }
            options.push(QuestionOption {
                id: expected_id.to_owned(),
                label: label.to_owned(),
                consequence: option
                    .get("consequence")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
            });
        }
    }
    Some(Question {
        context: question
            .get("context")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        prompt: prompt.to_owned(),
        options,
        recommended_option_id: question
            .get("recommended")
            .and_then(|recommended| recommended.get("option_id"))
            .and_then(Value::as_str)
            .map(str::to_owned),
    })
}

pub fn parse_pending(group_id: &str, body: &Value) -> Vec<WaitingItem> {
    let Some(events) = result(body)
        .and_then(|result| result.get("events"))
        .and_then(Value::as_array)
    else {
        return Vec::new();
    };
    events
        .iter()
        .filter_map(|event| {
            let data = event.get("data")?;
            Some(WaitingItem {
                group_id: group_id.to_owned(),
                event_id: event.get("id")?.as_str()?.to_owned(),
                ts: event
                    .get("ts")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                by: event
                    .get("by")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                text: data
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_owned(),
                question: parse_question(data),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn summary_parses_counts_and_unknown_groups() {
        let body = json!({"ok":true,"result":{"groups":[
            {"group_id":"g1","state":"fresh","pending":3,"oldest_ts":"2026-12-06T00:00:00Z","revision":"r7"},
            {"group_id":"g2","state":"unknown","pending":null}
        ]}});
        let groups = parse_summary(&body);
        assert_eq!(groups.len(), 2);
        assert_eq!(groups[0].pending, Some(3));
        assert_eq!(groups[1].pending, None);
        assert_eq!(groups[0].revision.as_deref(), Some("r7"));
        assert_eq!(groups[1].revision, None);
    }

    #[test]
    fn foreign_or_error_bodies_yield_no_queue() {
        assert!(parse_summary(&json!({"groups":[]})).is_empty());
        assert!(parse_pending("g1", &json!({"ok":false,"result":{"events":[]}})).is_empty());
    }

    #[test]
    fn pending_parses_structured_question() {
        let body = json!({"ok":true,"result":{"events":[{
            "id":"evt1","ts":"2026-12-06T00:00:00Z","by":"lead",
            "data":{"text":"Ship it?","question":{"v":1,"prompt":"Ship it?",
                "options":[{"id":"A","label":"Ship"},{"id":"B","label":"Hold","consequence":"waits"}],
                "recommended":{"option_id":"A","reason":"tests pass"}}}
        }]}});
        let items = parse_pending("g1", &body);
        assert_eq!(items.len(), 1);
        let question = items[0].question.as_ref().expect("question");
        assert_eq!(question.options.len(), 2);
        assert_eq!(question.recommended_option_id.as_deref(), Some("A"));
    }

    #[test]
    fn malformed_question_degrades_to_text_only() {
        for question in [
            json!({"v":2,"prompt":"Ship?","options":[{"id":"A","label":"x"},{"id":"B","label":"y"}]}),
            json!({"v":1,"prompt":"Ship?","options":[{"id":"X","label":"x"},{"id":"B","label":"y"}]}),
            json!({"v":1,"prompt":"Ship?","options":[{"id":"A","label":"only"}]}),
            json!({"v":1,"prompt":"  ","options":[]}),
        ] {
            let body = json!({"ok":true,"result":{"events":[
                {"id":"e","data":{"text":"hi","question":question}}]}});
            let items = parse_pending("g1", &body);
            assert_eq!(items.len(), 1);
            assert!(items[0].question.is_none());
        }
    }
}
