use super::*;

fn chet_report_id(outcome: &chet_history::Outcome) -> String {
    let mut key = Sha256::new();
    key.update((outcome.generation.len() as u64).to_be_bytes());
    key.update(outcome.generation.as_bytes());
    key.update(outcome.turn_id.as_bytes());
    format!("chet-report:{:x}", key.finalize())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum ChetTerminalStatus {
    Failed,
    Cancelled,
    NotStarted,
    CompletedEmpty,
}

pub struct ChetHistoryReport<'a> {
    pub id: Uuid,
    pub key: String,
    pub input_ids: &'a [Uuid],
    pub terminal: Option<ChetTerminalStatus>,
    pub(super) text: &'a str,
}

/// Read a confirmed history fact without forwarding Runtime diagnostics or partial results.
pub fn chet_history_report(record: &chet_history::Record) -> Option<ChetHistoryReport<'_>> {
    use ChetTerminalStatus::{Cancelled, CompletedEmpty, Failed, NotStarted};
    let (id, key, input_ids, terminal, text) = match record {
        chet_history::Record::Result {
            id,
            input_ids,
            outcome,
            ..
        } => {
            let (terminal, text) = match outcome.status.as_str() {
                "completed" if !outcome.text.trim().is_empty() => (None, outcome.text.as_str()),
                "completed" | "result_too_large" => (
                    Some(CompletedEmpty),
                    "This request completed without a result to read out.",
                ),
                "failed" => (
                    Some(Failed),
                    "This request did not complete. Check the request in Chet for details.",
                ),
                "cancelled" | "canceled" | "interrupted" => {
                    (Some(Cancelled), "This request was cancelled.")
                }
                _ => return None,
            };
            (
                *id,
                chet_report_id(outcome),
                input_ids.as_slice(),
                terminal,
                text,
            )
        }
        chet_history::Record::NotStarted { id, input_id, .. } => (
            *id,
            format!("chet-not-started:{id}"),
            std::slice::from_ref(input_id),
            Some(NotStarted),
            "This request did not start. Check the request in Chet for details.",
        ),
        _ => return None,
    };
    Some(ChetHistoryReport {
        id,
        key,
        input_ids,
        terminal,
        text,
    })
}

fn is_direct_chet_input(record: &chet_history::Record, call_generation: Option<&str>) -> bool {
    match record {
        chet_history::Record::Input { .. } => call_generation.is_none(),
        // Embedded Voice already returns its delegated results on its own channel.
        chet_history::Record::VoiceDelegation { delegation, .. } => delegation
            .delegation_id
            .strip_prefix("realtime:")
            .and_then(|id| id.rsplit_once(':'))
            .is_some_and(|(call, digest)| {
                call == delegation.call_id
                    && call_generation.is_none_or(|expected| expected == call)
                    && digest.len() == 32
                    && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
            }),
        _ => false,
    }
}

pub(super) fn has_direct_chet_input(
    history: &chet_history::Store,
    report: &ChetHistoryReport<'_>,
    call_generation: &str,
) -> io::Result<bool> {
    let expected_call = report.terminal.map(|_| call_generation);
    for input_id in report.input_ids {
        let records = history.find_input(*input_id).map_err(io::Error::other)?;
        if records
            .iter()
            .flatten()
            .any(|record| is_direct_chet_input(record, expected_call))
        {
            return Ok(true);
        }
    }
    Ok(false)
}

fn scan_chet_reports(
    history: &chet_history::Store,
    state: &mut State,
    call_head: Option<u64>,
    call_generation: &str,
) -> io::Result<bool> {
    let Some(previous) = state.chet_cursor.filter(|_| state.preferences.chet_enabled) else {
        return Ok(false);
    };
    let minimum = call_head.unwrap_or_default();
    let cursor = previous.max(minimum);
    let page = history
        .after_at_least(previous, minimum, CHET_PAGE_SIZE)
        .map_err(io::Error::other)?;
    for record in &page.records {
        let Some(report) = chet_history_report(record) else {
            continue;
        };
        if state.results.contains_key(&report.key)
            || !has_direct_chet_input(history, &report, call_generation)?
        {
            continue;
        }
        let sequence = state.next_sequence;
        state.next_sequence = sequence
            .checked_add(1)
            .ok_or_else(|| invalid("Voice notification sequence overflow"))?;
        state.results.insert(
            report.key.clone(),
            direct_result(
                report.key,
                sequence,
                Vec::new(),
                VoiceDirectSource::Chet {
                    result_id: report.id,
                    history_after: cursor,
                },
            ),
        );
    }
    state.chet_cursor = Some(page.next);
    Ok(page.next != previous)
}

/// Explicit consumption operation, never invoked by a GET or while Voice is off.
pub fn scan(home: &HomeLayout) -> io::Result<()> {
    let store = GroupStore::new(home.clone())?;
    update(home, |state| scan_groups(&store, state, None).map(|_| ()))
}

/// Capture the formal call's source positions at media readiness. The caller
/// holds the recording lease while opening a window, scanning and reserving.
pub fn begin_direct_reports(home: &HomeLayout) -> io::Result<DirectReportWindow> {
    let store = GroupStore::new(home.clone())?;
    update_if_changed(home, |state| {
        let mut group_heads = BTreeMap::new();
        for group_id in state.groups.keys() {
            match tail_id(&store, group_id) {
                Ok(head) => {
                    group_heads.insert(group_id.clone(), head);
                }
                Err(error) if error.kind() == io::ErrorKind::NotFound => {}
                Err(error) => return Err(error),
            }
        }
        let chet_head = state
            .preferences
            .chet_enabled
            .then(|| chet_head(home))
            .transpose()?;
        let first_sequence = state.next_sequence;
        let mut changed = false;
        if let Some(head) = chet_head
            && state.chet_cursor.is_none()
        {
            state.chet_cursor = Some(head);
            changed = true;
        }
        let unsent = state
            .results
            .values()
            .filter(|result| {
                result.direct_source.is_some() && result_status(result) == VoiceOutputStatus::Ready
            })
            .map(|result| result.id.clone())
            .collect::<Vec<_>>();
        changed |= !unsent.is_empty();
        for id in unsent {
            suppress_output(state, &id, VoiceSuppressionReason::BeforeCall);
        }
        Ok((
            DirectReportWindow {
                group_heads,
                chet_head,
                first_sequence,
            },
            changed,
        ))
    })
}

/// Collect the sources of a formal call after media readiness. A Group
/// cursor advances in the same write that makes its direct output ready.
/// Leave `chet_call` empty while a Chet admission still awaits its receipt.
pub fn collect_direct_reports(
    home: &HomeLayout,
    window: &DirectReportWindow,
    chet_call: Option<&str>,
) -> io::Result<Option<u64>> {
    let store = GroupStore::new(home.clone())?;
    let history = chet_history::Store::new(home.root());
    update_if_changed(home, |state| {
        let revision = state.preferences.revision;
        let group_changed = scan_groups(&store, state, Some(&window.group_heads))?;
        let chet_changed = match chet_call {
            Some(generation) => scan_chet_reports(&history, state, window.chet_head, generation)?,
            None => false,
        };
        let new_revision =
            (state.preferences.revision != revision).then_some(state.preferences.revision);
        Ok((new_revision, group_changed || chet_changed))
    })
}

pub(super) fn group_event_candidate(event: &Event) -> bool {
    event.kind == "chat.message"
        && event.by != "user"
        && event.by != "system"
        && event.by != crate::actors::CHET_SERVICE_PRINCIPAL
        && !event.data.contains_key("dst_group_id")
        && !event.by.ends_with("::user")
        && (event
            .data
            .get("text")
            .and_then(Value::as_str)
            .is_some_and(|text| !text.trim().is_empty())
            || event
                .data
                .get("attachments")
                .and_then(Value::as_array)
                .is_some_and(|attachments| !attachments.is_empty()))
}

pub(super) fn group_report_id(source: &VoiceMessageRef) -> String {
    format!("group-message:{}", source.key())
}

fn scan_groups(
    store: &GroupStore,
    state: &mut State,
    call_heads: Option<&BTreeMap<String, String>>,
) -> io::Result<bool> {
    let direct = call_heads.is_some();
    let mut changed = false;
    let group_ids = state.groups.keys().cloned().collect::<Vec<_>>();
    for group_id in group_ids {
        let group = match store.load(&group_id) {
            Ok(group) => group,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    return Err(error);
                }
                state.groups.remove(&group_id);
                changed = true;
                if state.preferences.groups.remove(&group_id).is_some() {
                    state.preferences.revision = state
                        .preferences
                        .revision
                        .checked_add(1)
                        .ok_or_else(|| invalid("Voice preference revision overflow"))?;
                }
                state
                    .requests
                    .retain(|_, request| request.source.group_id != group_id);
                state.notifications.retain(|_, item| {
                    item.source.group_id != group_id
                        || state.results.contains_key(&group_report_id(&item.source))
                });
                state.viewed.retain(|source| source.group_id != group_id);
                // Do not speak a mixed summary containing a deleted Group's data.
                state.results.retain(|_, result| {
                    result.direct_source.is_some()
                        || !result
                            .sources
                            .iter()
                            .any(|source| source.group_id == group_id)
                });
                continue;
            }
        };
        let mut progress = state.groups.get(&group_id).cloned().expect("known group");
        let path = store.ledger_path(&group_id)?;
        let call_head = call_heads
            .and_then(|heads| heads.get(&group_id))
            .filter(|head| !head.is_empty());
        let mut skipped = false;
        let page = ledger::inspect(&path, |events, positions| {
            let mut start = if progress.cursor.is_empty() {
                0
            } else {
                positions.get(&progress.cursor).copied().ok_or_else(|| {
                    invalid("Voice ledger cursor is missing; refusing to skip unknown history")
                })? + 1
            };
            if let Some(head) = call_head {
                let end = positions.get(head).copied().ok_or_else(|| {
                    invalid(
                        "Voice call ledger boundary is missing; refusing to scan unknown history",
                    )
                })? + 1;
                if start < end {
                    let before_call = |id: &str| {
                        positions
                            .get(id)
                            .is_some_and(|index| (start..end).contains(index))
                    };
                    // Consume the old prefix as invisible, without inspecting its message bodies.
                    state.viewed.retain(|source| {
                        source.group_id != group_id
                            || !before_call(&source.event_id)
                            || state.notifications.contains_key(&source.key())
                    });
                    if progress
                        .to_user_boundary
                        .as_deref()
                        .is_some_and(before_call)
                    {
                        progress.to_user_boundary = None;
                    }
                    if progress.other_boundary.as_deref().is_some_and(before_call) {
                        progress.other_boundary = None;
                    }
                    progress.cursor.clone_from(head);
                    start = end;
                    skipped = true;
                }
            }
            Ok::<_, io::Error>(
                events
                    .iter()
                    .skip(start)
                    .take(PAGE_SIZE)
                    .cloned()
                    .collect::<Vec<_>>(),
            )
        })??;
        if page.is_empty() && !skipped {
            continue;
        }
        changed = true;
        for event in page {
            let source = VoiceMessageRef {
                group_id: group_id.clone(),
                event_id: event.id.clone(),
            };
            let to_chet = recipients(&event)
                .iter()
                .any(|to| to == crate::actors::CHET_SERVICE_PRINCIPAL);
            if group_event_candidate(&event) && (!direct || !to_chet) {
                let reply_to = event
                    .data
                    .get("reply_to")
                    .and_then(|v| v.as_str())
                    .unwrap_or_default();
                let request = state.requests.get(&format!("{group_id}:{reply_to}"));
                let related =
                    if let Some(request) = request.filter(|r| r.actor_ids.contains(&event.by)) {
                        ledger::find_event(&path, &request.source.event_id)?.is_some_and(|parent| {
                            !to_chet || crate::actors::has_current_chet_provenance(&group, &parent)
                        })
                    } else {
                        false
                    };
                let to_user = recipients(&event).iter().any(|id| id == "user");
                let past_boundary = if to_user {
                    progress.to_user_boundary.is_none()
                } else {
                    progress.other_boundary.is_none()
                };
                let item = VoiceNotification {
                    sequence: state.next_sequence,
                    source: source.clone(),
                    kind: if related {
                        VoiceMessageKind::RequestReply
                    } else {
                        VoiceMessageKind::Background
                    },
                    by: event.by.clone(),
                    to_user,
                    handoff: None,
                    processed: direct,
                    attempted: false,
                };
                let visible = if direct {
                    past_boundary
                        && scope_allows(&state.preferences, &item)
                        && !(state.preferences.suppress_viewed && state.viewed.contains(&source))
                } else {
                    (related || (!to_chet && past_boundary))
                        && eligible(&state.preferences, &state.viewed, &item)
                };
                if visible && !state.notifications.contains_key(&source.key()) {
                    if state.notifications.len() + state.requests.len() + state.viewed.len()
                        >= MAX_REFERENCES
                    {
                        return Err(capacity());
                    }
                    if direct {
                        let id = group_report_id(&source);
                        state.results.insert(
                            id.clone(),
                            direct_result(
                                id,
                                item.sequence,
                                vec![source.clone()],
                                VoiceDirectSource::Group {
                                    group_generation: crate::connect_groups::generation(&group),
                                },
                            ),
                        );
                    }
                    state.notifications.insert(source.key(), item);
                    state.next_sequence = state
                        .next_sequence
                        .checked_add(1)
                        .ok_or_else(|| invalid("Voice notification sequence overflow"))?;
                }
            }
            if !state.notifications.contains_key(&source.key()) {
                state.viewed.remove(&source);
            }
            if progress.to_user_boundary.as_deref() == Some(&event.id) {
                progress.to_user_boundary = None;
            }
            if progress.other_boundary.as_deref() == Some(&event.id) {
                progress.other_boundary = None;
            }
            progress.cursor = event.id;
        }
        state.groups.insert(group_id, progress);
    }
    Ok(changed)
}

fn direct_result(
    id: String,
    sequence: u64,
    sources: Vec<VoiceMessageRef>,
    direct_source: VoiceDirectSource,
) -> VoiceNotificationResult {
    VoiceNotificationResult {
        id,
        sequence,
        sources,
        analyst_generation: String::new(),
        text: String::new(),
        user_answer: false,
        output_call: None,
        output_submitted: false,
        output_suppressed: false,
        suppression_reason: None,
        direct_source: Some(direct_source),
        output_policy_revoked: false,
    }
}
