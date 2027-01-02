use std::collections::HashSet;

use cccc_client::DaemonClient;
use cccc_contracts::{DaemonRequest, Event};
use serde_json::{Map, Value, json};

const SCAN_PAGE: u64 = 200;

/// The user's open reply requests, read Group by Group and page by page, so
/// only one page of events is held at a time. It records which Groups were
/// read to the end.
pub(super) struct Scan {
    groups: Vec<String>,
    /// The Group being read and the cursor of its next page.
    reading: Option<(String, Option<String>)>,
    pub(super) complete: HashSet<String>,
}

impl Scan {
    /// Start reading `groups`, or every Group when `None`.
    pub(super) async fn start(client: &DaemonClient, groups: Option<&[String]>) -> Option<Self> {
        let mut args = Map::new();
        if let Some(groups) = groups {
            args.insert("group_ids".into(), json!(groups));
        }
        let summary = call(client, "user_reply_requests_summary", args).await?;
        let mut scan = Self {
            groups: Vec::new(),
            reading: None,
            complete: HashSet::new(),
        };
        for group in summary.get("groups")?.as_array()? {
            let Some(group_id) = group.get("group_id").and_then(Value::as_str) else {
                continue;
            };
            match group.get("pending").and_then(Value::as_u64) {
                Some(0) => {
                    scan.complete.insert(group_id.to_owned());
                }
                Some(_) => scan.groups.push(group_id.to_owned()),
                // A deleted Group has no request left to answer.
                None if group.get("error").and_then(Value::as_str) == Some("group_not_found") => {
                    scan.complete.insert(group_id.to_owned());
                }
                None => {}
            }
        }
        scan.groups.reverse();
        Some(scan)
    }

    /// The next page of open requests, or `None` when every Group is read.
    pub(super) async fn next(&mut self, client: &DaemonClient) -> Option<Vec<Event>> {
        loop {
            let (group_id, before) = match self.reading.take() {
                Some(reading) => reading,
                None => (self.groups.pop()?, None),
            };
            let mut args = Map::new();
            args.insert("group_id".into(), json!(group_id));
            args.insert("limit".into(), json!(SCAN_PAGE));
            if let Some(cursor) = &before {
                args.insert("before".into(), json!(cursor));
            }
            let page = call(client, "user_reply_requests", args)
                .await
                .and_then(|page| request_page(&page));
            let Some((events, more, next)) = page else {
                continue;
            };
            match (more, next) {
                (false, _) => {
                    self.complete.insert(group_id);
                }
                (true, Some(cursor)) if cursor_advances(before.as_deref(), &cursor) => {
                    self.reading = Some((group_id, Some(cursor)));
                }
                // More pages without an advancing cursor: not read to the end.
                (true, _) => {}
            }
            return Some(events);
        }
    }
}

/// A page of open requests: its events, whether more follow, and where. One
/// that does not say whether more follow is not read to the end.
fn request_page(page: &Map<String, Value>) -> Option<(Vec<Event>, bool, Option<String>)> {
    let events: Vec<Event> = serde_json::from_value(page.get("events")?.clone()).ok()?;
    let more = page.get("has_more")?.as_bool()?;
    let next = page
        .get("before")
        .and_then(Value::as_str)
        .map(str::to_owned);
    Some((events, more, next))
}

pub(super) fn cursor_advances(before: Option<&str>, next: &str) -> bool {
    let next = next.trim();
    !next.is_empty() && before.map(str::trim) != Some(next)
}

pub(super) async fn call(
    client: &DaemonClient,
    op: &str,
    args: Map<String, Value>,
) -> Option<Map<String, Value>> {
    let response = client
        .call(&DaemonRequest {
            v: 1,
            op: op.into(),
            args,
        })
        .await
        .ok()?;
    if !response.ok {
        return None;
    }
    Some(response.result)
}
