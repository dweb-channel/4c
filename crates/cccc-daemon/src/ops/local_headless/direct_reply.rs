//! Automatic delivery of a structured session's final text to CCCC group chat.
//!
//! Direct-reply contract:
//! - Only bridges the post-tool final assistant segment (never concatenating
//!   pre-tool commentary scatter into the formal reply bubble).
//! - Guardrail 1: Never auto-bridges `system.notify` (e.g. Stand-up), `mail`
//!   silent deliveries, cross-group Connect relays, or Chet proxy events.
//! - Guardrail 2: Only auto-bridges turns triggered by `user` (agent-to-agent
//!   turns keep explicit MCP routing so peers never fall into ping-pong loops).
//! - A turn that answers no known message (typed in a terminal, resumed in the
//!   background) is shown in the live stream only, never sent.
//! - A turn that read more messages while it ran answers the latest one the user
//!   sent, whatever opened it: a user message must not lose its reply because a
//!   notice or a teammate's message came first.
//! - Guardrail 3: Steps aside if the actor output `[NO_REPLY]` / housekeeping
//!   text, or already posted a `chat.message` to `user` (or replying to the
//!   triggering event) via MCP during the turn. Forwarding a delegation to
//!   `@peer` alone does NOT suppress bridging the final progress summary back
//!   to `user`.

use cccc_contracts::{DaemonRequest, Event};
use cccc_core::{GroupDoc, GroupStore, HomeLayout};
use serde_json::{Map, Value, json};
use std::borrow::Cow;
use std::ops::ControlFlow;
use std::path::Path;

const MAX_ACCUMULATED_BYTES: usize = 256 * 1024;
const MAX_REVERSE_SCAN_EVENTS: usize = 10_000;
/// Minimum UTF-8 byte length (~20 CJK chars or ~60 ASCII chars) for pre-tool
/// text to count as a substantive answer rather than a brief conversational lead-in.
const SUBSTANTIVE_PRE_TOOL_MIN_BYTES: usize = 60;
const SHORT_TRAILING_ACK_MAX_CHARS: usize = 80;

#[derive(Debug, Default, Clone)]
pub(super) struct TurnTextSegments {
    pub current_segment: String,
    pub last_pre_tool_segment: String,
    pub pre_memory_tool_body: String,
    pub had_non_memory_tool: bool,
    pub trailing_tool_is_memory_only: bool,
}

pub(super) fn append_text(buffer: &mut String, delta: &str) {
    if delta.is_empty() || buffer.len() >= MAX_ACCUMULATED_BYTES {
        return;
    }
    let remaining = MAX_ACCUMULATED_BYTES.saturating_sub(buffer.len());
    if delta.len() <= remaining {
        buffer.push_str(delta);
    } else {
        let mut end = remaining;
        while end > 0 && !delta.is_char_boundary(end) {
            end -= 1;
        }
        buffer.push_str(&delta[..end]);
    }
}

fn first_tool_word(tool_title: &str) -> &str {
    let mut name = tool_title.trim();
    if let Some(rest) = name
        .strip_prefix("Failed:")
        .or_else(|| name.strip_prefix("failed:"))
    {
        name = rest.trim();
    }
    if let Some(rest) = name
        .strip_prefix("Run ")
        .or_else(|| name.strip_prefix("run "))
    {
        name = rest.trim();
    }
    name.split_whitespace().next().unwrap_or_default()
}

pub(super) fn is_long_wait_schedule_tool(tool_title: &str) -> bool {
    first_tool_word(tool_title).eq_ignore_ascii_case("schedule")
}

/// Identifies internal working-memory and coordination tools (`cccc_agent_state`,
/// `cccc_actor_notes`, `cccc_task`, `cccc_backlog`, `cccc_coordination`, etc.)
/// that agents routinely invoke *after* writing their substantive user answer.
#[must_use]
pub(super) fn is_housekeeping_memory_tool(tool_title: &str) -> bool {
    let token = first_tool_word(tool_title);
    let lower = token.to_ascii_lowercase();
    let base = lower
        .strip_prefix("mcp__cccc__")
        .or_else(|| lower.strip_prefix("mcp_cccc_"))
        .unwrap_or(&lower);
    matches!(
        base,
        "cccc_agent_state"
            | "cccc_actor_notes"
            | "cccc_task"
            | "cccc_backlog"
            | "cccc_coordination"
            | "cccc_context_sync"
            | "cccc_presentation"
            | "cccc_tracker"
    )
}

/// Detects short single-line pre-tool transitional preambles (e.g. "我先查一下代码，稍等..."
/// or "Let me check the file:") that must never be published as a final conclusion
/// when a turn ends silently after a tool call.
#[must_use]
pub(super) fn is_pre_tool_transitional_preamble(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }
    // Multiline or long substantive answers must never be discarded as a short preamble
    // merely because they end with a colon or ellipsis.
    if trimmed.contains('\n') || trimmed.chars().count() > 160 {
        return false;
    }
    if trimmed.ends_with(':')
        || trimmed.ends_with('：')
        || trimmed.ends_with("...")
        || trimmed.ends_with('…')
    {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    trimmed.starts_with("我先")
        || trimmed.starts_with("让我")
        || trimmed.starts_with("先查")
        || trimmed.starts_with("先看")
        || trimmed.starts_with("先读")
        || trimmed.starts_with("正在查")
        || trimmed.starts_with("正在读")
        || trimmed.starts_with("稍等")
        || trimmed.contains("稍等")
        || lower.starts_with("let me ")
        || lower.starts_with("i'll check")
        || lower.starts_with("i'll read")
        || lower.starts_with("i'll inspect")
        || lower.starts_with("i will check")
        || lower.starts_with("checking ")
        || lower.starts_with("reading ")
        || lower.starts_with("inspecting ")
}

/// Returns true when text written before a trailing memory/coordination tool is
/// substantive enough (>= 60 UTF-8 bytes, i.e. ~20 CJK or ~60 ASCII chars, and
/// not a transitional preamble) that a brief post-tool acknowledgement must never
/// overwrite or discard it.
#[must_use]
fn is_substantive_pre_tool_body(text: &str) -> bool {
    let trimmed = text.trim();
    !trimmed.is_empty()
        && !is_pre_tool_transitional_preamble(trimmed)
        && trimmed.len() >= SUBSTANTIVE_PRE_TOOL_MIN_BYTES
}

/// Returns true when text emitted after a trailing memory/coordination tool is
/// only a brief single-line closing acknowledgement rather than a full
/// replacement answer.
#[must_use]
fn is_short_trailing_acknowledgement(pre_body: &str, post_text: &str) -> bool {
    let pre = pre_body.trim();
    let post = post_text.trim();
    if post.is_empty() || post.contains('\n') || !is_substantive_pre_tool_body(pre) {
        return false;
    }
    if post.chars().count() > SHORT_TRAILING_ACK_MAX_CHARS {
        return false;
    }
    post.len().saturating_mul(2) <= pre.len() || (pre.contains('\n') && post.len() < pre.len())
}

/// Combines a substantive pre-tool body with a brief post-tool acknowledgement
/// without duplicating text or appending pure housekeeping/silent tokens.
fn merge_pre_body_and_short_tail<'a>(pre_body: &'a str, short_tail: &str) -> Cow<'a, str> {
    let pre = pre_body.trim();
    let tail = short_tail.trim();
    if tail.is_empty() || is_silent_or_housekeeping(tail) || pre.contains(tail) {
        return Cow::Borrowed(pre);
    }
    Cow::Owned(format!("{pre}\n\n{tail}"))
}

/// Rolls text segments when a tool call begins:
/// - External/work tools archive pre-tool scatter so only post-tool conclusions win.
/// - Trailing internal memory/coordination tools (`cccc_agent_state`, `cccc_task`,
///   `cccc_backlog`, etc.) preserve an already-written substantive body so a closing
///   tool call (or consecutive closing tool calls with short acknowledgements) never
///   swallows it.
pub(super) fn on_tool_started(segments: &mut TurnTextSegments, tool_title: &str) {
    if is_housekeeping_memory_tool(tool_title) {
        let current = std::mem::take(&mut segments.current_segment);
        let current_trimmed = current.trim();
        if !current_trimmed.is_empty() && !is_pre_tool_transitional_preamble(current_trimmed) {
            if segments.trailing_tool_is_memory_only
                && is_substantive_pre_tool_body(&segments.pre_memory_tool_body)
                && (is_silent_or_housekeeping(current_trimmed)
                    || is_short_trailing_acknowledgement(
                        &segments.pre_memory_tool_body,
                        current_trimmed,
                    ))
            {
                let merged =
                    merge_pre_body_and_short_tail(&segments.pre_memory_tool_body, current_trimmed);
                if let Cow::Owned(combined) = merged {
                    segments.pre_memory_tool_body = combined;
                }
            } else {
                segments.pre_memory_tool_body = current;
            }
        }
        segments.trailing_tool_is_memory_only = true;
    } else {
        if !segments.current_segment.trim().is_empty() {
            segments.last_pre_tool_segment = std::mem::take(&mut segments.current_segment);
        } else {
            segments.current_segment.clear();
        }
        segments.pre_memory_tool_body.clear();
        segments.had_non_memory_tool = true;
        segments.trailing_tool_is_memory_only = false;
    }
}

/// Picks the post-tool final segment while protecting against three failure modes:
/// 1. A trailing memory/coordination tool followed by silence or housekeeping must
///    not swallow the substantive answer written right before it.
/// 2. A trailing memory/coordination tool followed by an arbitrary short single-line
///    acknowledgement (e.g. "已登记任务", "Logged task T001.") must keep the
///    substantive pre-tool body instead of publishing only the short closing note.
/// 3. A work tool followed by silence must not publish a half-sentence transitional
///    preamble ("我先查一下...") as if it were the final reply.
#[must_use]
pub(super) fn select_final_reply_text(segments: &TurnTextSegments) -> Cow<'_, str> {
    let current = strip_silent_tokens(&segments.current_segment);
    // An explicit silent finish must not resurrect an internal pre-tool note.
    if current.is_empty() && !segments.current_segment.trim().is_empty() {
        return Cow::Borrowed("");
    }
    let pre_body = strip_silent_tokens(&segments.pre_memory_tool_body);
    if segments.trailing_tool_is_memory_only && !pre_body.is_empty() {
        if current.is_empty() || is_silent_or_housekeeping(&current) {
            return pre_body;
        }
        if is_short_trailing_acknowledgement(&pre_body, &current) {
            return Cow::Owned(merge_pre_body_and_short_tail(&pre_body, &current).into_owned());
        }
        return current;
    }
    if !current.is_empty() {
        return current;
    }
    let pre = strip_silent_tokens(&segments.last_pre_tool_segment);
    if pre.is_empty() || is_pre_tool_transitional_preamble(&pre) {
        Cow::Borrowed("")
    } else {
        pre
    }
}

/// An outstanding tool says nothing about whether the text is finished. Keep
/// recovery local to a single unresolved user input, never a peer relay,
/// shared user or a turn with multiple possible addressees.
pub(super) fn cancelled_wait_draft(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    sources: &[String],
    segments: &TurnTextSegments,
) -> Option<(String, String)> {
    let [source] = sources else { return None };
    let draft = select_cancelled_wait_reply_text(segments)?;
    let store = GroupStore::new(home.clone()).ok()?;
    let group = store.load(group_id).ok()?;
    let path = store.ledger_path(group_id).ok()?;
    match resolve_route(&group, &path, actor_id, source)? {
        ReplyRoute::Human(recipient, parent) if recipient == "user" => Some((parent, draft)),
        _ => None,
    }
}

fn select_cancelled_wait_reply_text(segments: &TurnTextSegments) -> Option<String> {
    let selected = select_final_reply_text(segments);
    let draft = selected.trim();
    (!is_silent_or_housekeeping(draft) && is_substantive_pre_tool_body(draft))
        .then(|| draft.to_owned())
}

fn is_silent_token(token: &str) -> bool {
    let unquoted = token.trim().trim_matches('`').trim();
    unquoted.eq_ignore_ascii_case("[no_reply]")
        || unquoted.eq_ignore_ascii_case("<no_reply>")
        || unquoted.eq_ignore_ascii_case("no_reply")
}

/// 剥离多子回合拼接后残留在首尾的显式静默标记（如 `[NO_REPLY]\n[NO_REPLY]\n正文`
/// 或无换行拼接的 `[NO_REPLY][NO_REPLY]正文`），同时不误删正文中间提及该词的句子。
pub(super) fn strip_silent_tokens(text: &str) -> Cow<'_, str> {
    let mut s = text.trim();
    loop {
        // 1. 剥离首行单独成行的静默标记
        if let Some((first_line, rest)) = s.split_once('\n') {
            if is_silent_token(first_line) {
                s = rest.trim_start();
                continue;
            }
        } else if is_silent_token(s) {
            return Cow::Borrowed("");
        }
        // 2. 剥离无换行直接粘连在开头的 `[NO_REPLY]` / `<NO_REPLY>`
        let lowered = s.to_ascii_lowercase();
        if lowered.starts_with("[no_reply]") {
            s = s["[no_reply]".len()..].trim_start();
            continue;
        }
        if lowered.starts_with("<no_reply>") {
            s = s["<no_reply>".len()..].trim_start();
            continue;
        }
        // 3. 剥离尾行单独成行的静默标记
        if let Some((rest, last_line)) = s.rsplit_once('\n')
            && is_silent_token(last_line)
        {
            s = rest.trim_end();
            continue;
        }
        break;
    }
    Cow::Borrowed(s)
}

/// Filters out explicit silent tokens (`[NO_REPLY]`) and short internal
/// housekeeping lines emitted after MCP replies or state updates.
pub(super) fn is_silent_or_housekeeping(text: &str) -> bool {
    let stripped = strip_silent_tokens(text);
    let trimmed = stripped.trim();
    if trimmed.is_empty() {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    if trimmed.starts_with("已回复用户消息")
        || trimmed.starts_with("已回复消息")
        || trimmed.starts_with("已向用户回复")
        || trimmed.starts_with("已完成回复")
        || trimmed.starts_with("已发送回复")
        || trimmed.starts_with("已通过 cccc_message_reply")
        || trimmed.starts_with("已通过 `cccc_message_reply`")
        || (trimmed.chars().count() <= 48
            && (trimmed.starts_with("状态已更新")
                || trimmed.starts_with("已更新状态")
                || trimmed.starts_with("已同步状态")
                || trimmed.starts_with("任务已更新")
                || trimmed.starts_with("已更新任务")
                || trimmed.starts_with("任务已关闭")
                || trimmed.starts_with("已关闭任务")
                || trimmed.starts_with("已记入 backlog")
                || lower.starts_with("updated agent state")
                || lower.starts_with("agent state updated")
                || lower.starts_with("updated task")
                || lower.starts_with("task updated")
                || lower.starts_with("closed task")
                || lower.starts_with("task closed")))
        || lower.starts_with("replied to user")
        || lower.starts_with("replied to the user")
        || lower.starts_with("sent the reply via cccc_message_reply")
        || lower.starts_with("sent the reply via `cccc_message_reply`")
    {
        return true;
    }
    false
}

fn is_special_non_direct_user_event(group: &GroupDoc, ev: &Event) -> bool {
    if ev.data.get("message_mode").and_then(Value::as_str) == Some("mail") {
        return true;
    }
    if cccc_core::actors::has_current_chet_provenance(group, ev) {
        return true;
    }
    if ev
        .data
        .get("src_group_id")
        .and_then(Value::as_str)
        .is_some_and(|s| !s.trim().is_empty())
    {
        return true;
    }
    false
}

pub(crate) fn direct_reply_human_sender(group: &GroupDoc, ev: &Event) -> Option<String> {
    if ev.kind != "chat.message" {
        return None;
    }
    if ev.data.get("group_chat") == Some(&Value::Bool(true))
        || cccc_core::shared_group::store::revoked_in(group, ev)
        || is_special_non_direct_user_event(group, ev)
    {
        return None;
    }
    let sender = ev.by.trim();
    if sender == "user" {
        return Some("user".into());
    }
    if sender.starts_with("user:") {
        return cccc_core::actors::resolve_recipients(group, &[sender.to_owned()])
            .ok()
            .and_then(|mut recipients| (recipients.len() == 1).then(|| recipients.remove(0)));
    }
    None
}

fn event_addresses_user_or_replies_to(
    ev: &Event,
    source_id: &str,
    reply_recipient: Option<&str>,
) -> bool {
    if let Some(parent) = ev.data.get("reply_to").and_then(Value::as_str) {
        if !source_id.is_empty() && parent == source_id {
            return true;
        }
        // An earlier bridge can have replied to a later, prioritized message.
        // It does not settle the older message that has only now reached its turn.
        if ev
            .data
            .get("client_id")
            .and_then(Value::as_str)
            .is_some_and(|id| id.starts_with("acp-bridge:"))
        {
            return false;
        }
    }
    let Some(to) = ev.data.get("to").and_then(Value::as_array) else {
        // Broadcast / unspecified `to` reaches user in group chat.
        return true;
    };
    if to.is_empty() {
        return true;
    }
    to.iter().any(|item| {
        let Some(token) = item.as_str().map(str::trim) else {
            return false;
        };
        matches!(token, "user" | "@user" | "@all")
            || reply_recipient.is_some_and(|target| token == target)
    })
}

fn event_addresses_any_human(ev: &Event) -> bool {
    let Some(to) = ev.data.get("to").and_then(Value::as_array) else {
        return true;
    };
    if to.is_empty() {
        return true;
    }
    to.iter().any(|item| {
        let Some(token) = item.as_str().map(str::trim) else {
            return false;
        };
        matches!(token, "user" | "@user" | "@all") || token.starts_with("user:")
    })
}

fn event_addresses_peer(ev: &Event, peer_id: &str, source_id: &str) -> bool {
    if !source_id.is_empty() && ev.data.get("reply_to").and_then(Value::as_str) == Some(source_id) {
        return true;
    }
    let Some(to) = ev.data.get("to").and_then(Value::as_array) else {
        return false;
    };
    to.iter().any(|item| {
        let Some(token) = item.as_str().map(str::trim) else {
            return false;
        };
        token == peer_id || token == "@peers"
    })
}

fn event_addressed_to_actor(group: &GroupDoc, ev: &Event, actor_id: &str) -> bool {
    let Some(to) = ev.data.get("to").and_then(Value::as_array) else {
        return true;
    };
    if to.is_empty() {
        return true;
    }
    let is_foreman = cccc_core::actors::effective_role(group, actor_id)
        == Some(cccc_contracts::ActorRole::Foreman);
    to.iter().any(|item| {
        let Some(token) = item.as_str().map(str::trim) else {
            return false;
        };
        token == actor_id
            || token == "@all"
            || (is_foreman && token == "@foreman")
            || (!is_foreman && token == "@peers")
    })
}

fn local_peer_sender<'a>(group: &GroupDoc, ev: &'a Event, actor_id: &str) -> Option<&'a str> {
    if ev.kind != "chat.message" {
        return None;
    }
    if ev.data.get("group_chat") == Some(&Value::Bool(true))
        || cccc_core::shared_group::store::revoked_in(group, ev)
        || is_special_non_direct_user_event(group, ev)
    {
        return None;
    }
    let sender = ev.by.trim();
    if sender.is_empty()
        || sender == actor_id
        || sender == "user"
        || sender.starts_with("user:")
        || sender == "system"
    {
        return None;
    }
    Some(sender)
}

/// Narrow relay-closure fallback for peer-triggered turns: when an actor
/// delegated a human request to a peer, receives the peer's completion, replies
/// to the peer via MCP, and then writes a substantive final report directly as
/// assistant output instead of calling `cccc_message_send(to=["user"])`, route
/// that report back to the still-unanswered human request rather than silently
/// dropping it.
fn resolve_peer_relay_target(
    group: &GroupDoc,
    ledger_path: &Path,
    actor_id: &str,
    source_event_id: &str,
) -> Option<(Vec<String>, Option<String>)> {
    let mut found_source: Option<Event> = None;
    let mut actor_replies_after = Vec::new();
    let mut dispatched_to_peer = false;
    let mut delegated_root_ids: Vec<String> = Vec::new();
    let mut resolved: Option<(Vec<String>, Option<String>)> = None;
    let mut scanned = 0usize;

    let _ = cccc_core::ledger::visit_newest_first(ledger_path, |ev| {
        scanned += 1;
        if scanned > MAX_REVERSE_SCAN_EVENTS {
            return ControlFlow::Break(());
        }
        if found_source.is_none() {
            if ev.id == source_event_id {
                let Some(peer_id) = local_peer_sender(group, &ev, actor_id) else {
                    return ControlFlow::Break(());
                };
                // Must have already answered the peer via MCP in this turn and not yet
                // addressed any human user.
                let replied_to_peer = actor_replies_after
                    .iter()
                    .any(|reply| event_addresses_peer(reply, peer_id, source_event_id));
                let already_addressed_user =
                    actor_replies_after.iter().any(event_addresses_any_human);
                if !replied_to_peer || already_addressed_user {
                    return ControlFlow::Break(());
                }
                found_source = Some(ev);
                return ControlFlow::Continue(());
            }
            if ev.kind == "chat.message" && ev.by == actor_id {
                actor_replies_after.push(ev);
            }
            return ControlFlow::Continue(());
        }

        let peer_id = found_source
            .as_ref()
            .map(|src| src.by.trim())
            .unwrap_or_default();

        if ev.kind == "chat.message" && ev.by == actor_id {
            if event_addresses_any_human(&ev) {
                // Earlier human requests have already been answered by this actor.
                return ControlFlow::Break(());
            }
            if event_addresses_peer(&ev, peer_id, "") {
                dispatched_to_peer = true;
                if let Some(parent) = ev
                    .data
                    .get("reply_to")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    delegated_root_ids.push(parent.to_owned());
                }
            }
            return ControlFlow::Continue(());
        }

        if let Some(recipient) = direct_reply_human_sender(group, &ev) {
            let linked_by_reply = delegated_root_ids.iter().any(|id| id == &ev.id);
            let directed_to_actor = event_addressed_to_actor(group, &ev, actor_id);
            if dispatched_to_peer && (linked_by_reply || directed_to_actor) {
                let already_replied_recipient = actor_replies_after.iter().any(|reply| {
                    event_addresses_user_or_replies_to(reply, &ev.id, Some(&recipient))
                });
                if !already_replied_recipient {
                    resolved = Some((vec![recipient], Some(ev.id)));
                }
                return ControlFlow::Break(());
            }
            if directed_to_actor {
                return ControlFlow::Break(());
            }
        }

        ControlFlow::Continue(())
    });

    resolved
}

enum ReplyRoute {
    Human(String, String),
    // A prompt to request a report, never permission to publish its contents.
    Peer(String),
}

/// Scans newest-first across rotated ledger segments to resolve a known
/// `source_event_id` even when hundreds of intervening system/delivery events
/// were appended during a multi-minute turn.
fn resolve_route(
    group: &GroupDoc,
    ledger_path: &Path,
    actor_id: &str,
    source_event_id: &str,
) -> Option<ReplyRoute> {
    let mut found_source: Option<Event> = None;
    let mut actor_replies_after = Vec::new();
    let mut scanned = 0usize;
    let _ = cccc_core::ledger::visit_newest_first(ledger_path, |ev| {
        scanned += 1;
        if ev.id == source_event_id {
            found_source = Some(ev);
            return ControlFlow::Break(());
        }
        if ev.kind == "chat.message" && ev.by == actor_id {
            actor_replies_after.push(ev);
        }
        if scanned >= MAX_REVERSE_SCAN_EVENTS {
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    });
    let source_ev = found_source?;
    let Some(recipient) = direct_reply_human_sender(group, &source_ev) else {
        // A handoff can include an explicit reply *to a teammate*. That does
        // not establish delivery to a human. Only consider local direct sends.
        let peer = &source_ev;
        if peer.kind != "chat.message"
            || peer.by == actor_id
            || cccc_core::actors::find(group, &peer.by).is_none()
            || peer.data.get("group_chat") == Some(&Value::Bool(true))
            || is_special_non_direct_user_event(group, peer)
            || cccc_core::shared_group::store::revoked_in(group, peer)
            || [
                "dst_group_id",
                "src_instance_id",
                "dst_instance_id",
                "connect_message",
            ]
            .iter()
            .any(|key| peer.data.contains_key(*key))
            || !cccc_core::inbox::is_for_actor(group, peer, actor_id)
            || actor_replies_after.iter().any(|ev| {
                event_addresses_user_or_replies_to(ev, "", None)
                    || ev
                        .data
                        .get("to")
                        .and_then(Value::as_array)
                        .is_some_and(|to| {
                            to.iter()
                                .any(|id| id.as_str().is_some_and(|s| s.starts_with("user:")))
                        })
            })
        {
            return None;
        }
        return Some(ReplyRoute::Peer(peer.id.clone()));
    };
    if actor_replies_after
        .iter()
        .any(|ev| event_addresses_user_or_replies_to(ev, source_event_id, Some(&recipient)))
    {
        return None;
    }
    Some(ReplyRoute::Human(recipient, source_ev.id))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn maybe_publish_reply(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    generation: &str,
    turn_id: &str,
    source_event_ids: &[String],
    final_text: &str,
) -> Option<String> {
    let text = strip_silent_tokens(final_text);
    let text = text.trim();
    if is_silent_or_housekeeping(text) {
        return None;
    }
    let Ok(store) = GroupStore::new(home.clone()) else {
        return None;
    };
    let Ok(group) = store.load(group_id) else {
        return None;
    };
    let Ok(ledger_path) = store.ledger_path(&group.group_id) else {
        return None;
    };
    // A later teammate input must never make an internal answer fall
    // through to an older user simply because the peer has no target.
    let source = source_event_ids
        .iter()
        .rev()
        .map(|id| id.trim())
        .find(|id| !id.is_empty())?;
    let (recipient, parent) = match resolve_route(&group, &ledger_path, actor_id, source)? {
        ReplyRoute::Human(recipient, parent) => (recipient, parent),
        ReplyRoute::Peer(source) => {
            if !is_substantive_pre_tool_body(text) {
                return None;
            }
            match resolve_peer_relay_target(&group, &ledger_path, actor_id, &source) {
                Some((mut to, Some(parent))) if to.len() == 1 => (to.remove(0), parent),
                _ => return Some(source),
            }
        }
    };

    // Keep this prefix: it is how a reply already in the ledger is recognised.
    let client_id = format!("acp-bridge:{generation}:{turn_id}");
    let mut args = Map::from_iter([
        ("group_id".into(), json!(group.group_id)),
        ("by".into(), json!(actor_id)),
        ("text".into(), json!(text)),
        ("to".into(), json!([recipient])),
        ("message_mode".into(), json!("send")),
        ("client_id".into(), json!(client_id)),
        ("format".into(), json!("plain")),
    ]);
    args.insert("reply_to".into(), json!(parent));
    let request = DaemonRequest {
        v: 1,
        op: "send".into(),
        args,
    };
    if let Err(error) = super::super::messaging::send_local_session(home, &request) {
        tracing::warn!(
            %group_id,
            %actor_id,
            %turn_id,
            code = %error.code,
            error = %error.message,
            "direct reply delivery failed"
        );
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_contracts::ActorRuntime;

    fn empty_group() -> GroupDoc {
        serde_json::from_value(json!({
            "v": 1,
            "group_id": "g_test",
            "generation": "gen-1",
            "title": "test",
            "created_at": "2026-12-24T00:00:00Z",
            "updated_at": "2026-12-24T00:00:00Z"
        }))
        .expect("group doc")
    }

    fn chat_to(id: &str, by: &str, to: &[&str], ts: &str, text: &str) -> Event {
        let mut ev = Event::new("chat.message", "g_test");
        ev.id = id.into();
        ev.by = by.into();
        ev.ts = ts.into();
        ev.data.insert("text".into(), json!(text));
        ev.data.insert("to".into(), json!(to));
        ev
    }

    fn target(
        group: &GroupDoc,
        events: &[Event],
        source: &str,
    ) -> Option<(Vec<String>, Option<String>)> {
        let temp = tempfile::tempdir().expect("tempdir");
        let ledger = temp.path().join("ledger.jsonl");
        for event in events {
            cccc_core::ledger::append(&ledger, event).expect("append");
        }
        match resolve_route(group, &ledger, "antigravity-1", source)? {
            ReplyRoute::Human(recipient, source) => Some((vec![recipient], Some(source))),
            ReplyRoute::Peer(_) => None,
        }
    }

    #[test]
    fn teammate_report_requests_review_without_publishing_internal_text() {
        let dir = tempfile::tempdir().unwrap();
        let home = HomeLayout::from_path(dir.path()).unwrap();
        let store = GroupStore::new(home.clone()).unwrap();
        let mut group = store.create("handoff", "").unwrap();
        for id in ["lead", "peer"] {
            cccc_core::actors::add(&mut group, cccc_contracts::Actor::new(id)).unwrap();
        }
        store.save(&group).unwrap();
        let path = store.ledger_path(&group.group_id).unwrap();
        let append = |from: &str, to: &str, mode: &str| {
            let mut e = Event::new("chat.message", &group.group_id);
            e.by = from.to_owned();
            e.data.insert("message_mode".into(), json!(mode));
            e.data.insert("to".into(), json!([to]));
            cccc_core::ledger::append(&path, &e).unwrap();
            e.id
        };
        let user = append("user", "lead", "send");
        let peer = append("peer", "lead", "send");
        append("lead", "peer", "send");
        let report = "Private work summary. ".repeat(8);
        let publish = |ids: &[String], text| {
            maybe_publish_reply(&home, &group.group_id, "lead", "gen", "turn", ids, text)
        };
        let interrupted = TurnTextSegments {
            current_segment: report.clone(),
            ..Default::default()
        };
        let draft = |ids: &[String]| {
            cancelled_wait_draft(&home, &group.group_id, "lead", ids, &interrupted)
        };
        assert!(draft(std::slice::from_ref(&peer)).is_none());
        assert!(draft(&[user.clone(), peer.clone()]).is_none());
        assert_eq!(publish(&[user, peer.clone()], &report), Some(peer.clone()));
        let sources = std::slice::from_ref(&peer);
        assert_eq!(publish(sources, &report), Some(peer.clone()));
        assert_eq!(publish(sources, "[NO_REPLY]"), None);
        assert_eq!(publish(sources, "OK"), None);
        assert_eq!(
            publish(
                sources,
                "I will check the handoff records before writing the final report..."
            ),
            None
        );
        assert_eq!(publish(&[append("peer", "lead", "mail")], &report), None);
        append("lead", "user", "send");
        assert!(draft(sources).is_none());
        assert_eq!(publish(sources, &report), None);
        assert_eq!(cccc_core::ledger::read_all(&path).unwrap().len(), 5);
    }

    #[test]
    fn separates_pre_tool_commentary_from_final_conclusion() {
        let mut segs = TurnTextSegments::default();

        append_text(&mut segs.current_segment, "我先读一下 supervisor.rs 看看。");
        on_tool_started(&mut segs, "read_file");
        append_text(&mut segs.current_segment, "找到问题了，再跑一次单测。");
        on_tool_started(&mut segs, "run_command");
        append_text(
            &mut segs.current_segment,
            "已修复完成，共改动 2 个文件，单测全部通过。",
        );

        assert_eq!(
            select_final_reply_text(&segs),
            "已修复完成，共改动 2 个文件，单测全部通过。"
        );

        // If a closing non-transitional answer was followed by a closing tool
        // with no trailing text, keep the substantive conclusion.
        on_tool_started(&mut segs, "run_command");
        assert_eq!(
            select_final_reply_text(&segs),
            "已修复完成，共改动 2 个文件，单测全部通过。"
        );
    }

    #[test]
    fn preserves_long_answer_when_trailing_agent_state_tool_emits_housekeeping_or_silence() {
        let mut segs = TurnTextSegments::default();
        append_text(&mut segs.current_segment, "我先检查一下日志...");
        on_tool_started(&mut segs, "read_file");
        let full_answer = "根因已定位并修复完成：\n1. 修复了账本倒序扫描窗口限制；\n2. 补齐了 ACP 插件在 Fallback 态下的字段锁定与回归单测。";
        append_text(&mut segs.current_segment, full_answer);
        on_tool_started(&mut segs, "Run mcp_cccc_cccc_agent_state");
        append_text(&mut segs.current_segment, "状态已更新。");

        assert_eq!(select_final_reply_text(&segs), full_answer);
    }

    #[test]
    fn preserves_substantive_answer_when_trailing_coordination_tools_like_task_or_backlog_run() {
        let mut segs = TurnTextSegments::default();
        append_text(&mut segs.current_segment, "我先查一下代码...");
        on_tool_started(&mut segs, "read_file");
        let full_answer = "已完成全部重构，主要改动包括：\n- 恢复 18 个内置 Runtime\n- 修复事件队列错位\n- 补齐回归单测";
        append_text(&mut segs.current_segment, full_answer);
        on_tool_started(&mut segs, "Run mcp_cccc_cccc_task");
        append_text(&mut segs.current_segment, "任务已更新。");

        assert_eq!(select_final_reply_text(&segs), full_answer);

        let mut backlog_segs = TurnTextSegments::default();
        append_text(&mut backlog_segs.current_segment, full_answer);
        on_tool_started(&mut backlog_segs, "mcp__cccc__cccc_backlog");
        assert_eq!(select_final_reply_text(&backlog_segs), full_answer);
    }

    #[test]
    fn does_not_treat_multiline_or_long_answer_ending_with_colon_as_transitional_preamble() {
        let multiline = "排查结果汇总：\n1. 服务端口正常监听\n2. 仍有以下待确认项：";
        assert!(!is_pre_tool_transitional_preamble(multiline));

        let mut segs = TurnTextSegments::default();
        append_text(&mut segs.current_segment, multiline);
        on_tool_started(&mut segs, "cccc_task");
        assert_eq!(select_final_reply_text(&segs), multiline);
    }

    #[test]
    fn retains_substantive_conclusion_when_trailing_task_tool_emits_arbitrary_short_ack() {
        let full_conclusion = "本次排查已完成，根因在本地 ACP 桥接的分段策略：\n1. 模型在输出完 150+ 字完整技术结论后调用了 cccc_task 创建任务 T001；\n2. 工具返回后模型仅自然输出一句简短收尾确认；\n3. 桥接层不能仅靠静态词表判断，否则任意未列举的短尾句都会吞掉前段完整结论。";

        for short_ack in [
            "已登记任务",
            "任务已创建",
            "好的，已记录",
            "Logged task T001.",
        ] {
            let mut segs = TurnTextSegments::default();
            append_text(&mut segs.current_segment, full_conclusion);
            on_tool_started(&mut segs, "Run mcp_cccc_cccc_task");
            append_text(&mut segs.current_segment, short_ack);

            let selected = select_final_reply_text(&segs);
            assert!(
                selected.contains(full_conclusion),
                "must retain full conclusion for trailing ack `{short_ack}`, got: {selected}"
            );
            assert!(
                selected.ends_with(short_ack),
                "should keep brief trailing ack `{short_ack}` cleanly appended, got: {selected}"
            );
        }

        // Consecutive trailing housekeeping calls (e.g. cccc_task -> "已登记任务" -> cccc_agent_state -> "状态已更新。")
        // must also retain the substantive body without letting the short ack overwrite it.
        let mut chained = TurnTextSegments::default();
        append_text(&mut chained.current_segment, full_conclusion);
        on_tool_started(&mut chained, "Run mcp_cccc_cccc_task");
        append_text(&mut chained.current_segment, "已登记任务");
        on_tool_started(&mut chained, "Run mcp_cccc_cccc_agent_state");
        append_text(&mut chained.current_segment, "状态已更新。");
        let chained_selected = select_final_reply_text(&chained);
        assert!(chained_selected.contains(full_conclusion));
        assert!(!chained_selected.contains("状态已更新"));
    }

    #[test]
    fn does_not_duplicate_when_post_tool_text_is_full_answer_or_pre_text_was_transitional() {
        // Case 1: Brief transitional preamble before cccc_task -> returns only the post-tool answer.
        let mut transitional = TurnTextSegments::default();
        append_text(&mut transitional.current_segment, "我先查一下任务列表");
        on_tool_started(&mut transitional, "Run mcp_cccc_cccc_task");
        let post_answer = "当前有 2 个进行中任务：T1224 与 T1225，均在正常推进。";
        append_text(&mut transitional.current_segment, post_answer);
        assert_eq!(select_final_reply_text(&transitional), post_answer);

        // Case 2: Brief non-prefix lead-in (<40 chars) before cccc_task -> returns post-tool answer.
        let mut brief_lead = TurnTextSegments::default();
        append_text(&mut brief_lead.current_segment, "好的，马上登记。");
        on_tool_started(&mut brief_lead, "Run mcp_cccc_cccc_task");
        append_text(&mut brief_lead.current_segment, post_answer);
        assert_eq!(select_final_reply_text(&brief_lead), post_answer);

        // Case 3: Substantive replacement answer after cccc_task (multiline / full summary)
        // must NOT concatenate the earlier draft with the full replacement.
        let mut replacement = TurnTextSegments::default();
        let draft = "初步排查看到两处配置偏差，准备登记任务并整理最终修复清单以供团队确认，同时核对测试覆盖范围。";
        let full_replacement = "任务 T001 已创建，完整结论汇总如下：\n1. 已修正配置偏差并补齐回归单测；\n2. 全量验证通过，可以直接合入主线。";
        append_text(&mut replacement.current_segment, draft);
        on_tool_started(&mut replacement, "Run mcp_cccc_cccc_task");
        append_text(&mut replacement.current_segment, full_replacement);
        assert_eq!(select_final_reply_text(&replacement), full_replacement);

        // Case 4: Trailing short sentence already present in pre-tool body is not duplicated.
        let mut dup = TurnTextSegments::default();
        let with_tail = "排查完毕，根因已确认并完成修复，相关改动与单测均已落盘。已登记任务 T001。";
        append_text(&mut dup.current_segment, with_tail);
        on_tool_started(&mut dup, "Run mcp_cccc_cccc_task");
        append_text(&mut dup.current_segment, "已登记任务 T001。");
        assert_eq!(select_final_reply_text(&dup), with_tail);
    }

    #[test]
    fn explicit_silence_does_not_resurrect_an_internal_summary() {
        for tool in ["mcp__cccc__cccc_task", "read_file"] {
            let mut segs = TurnTextSegments::default();
            append_text(
                &mut segs.current_segment,
                &"Internal coordination. ".repeat(5),
            );
            on_tool_started(&mut segs, tool);
            append_text(&mut segs.current_segment, "[NO_REPLY]");
            assert!(select_final_reply_text(&segs).is_empty());
        }
    }

    #[test]
    fn drops_transitional_preamble_when_turn_ends_silently_after_tool() {
        let mut segs = TurnTextSegments::default();
        append_text(
            &mut segs.current_segment,
            "我先调用 cccc_task 更新一下任务板，稍等...",
        );
        on_tool_started(&mut segs, "Run mcp_cccc_cccc_task");
        assert_eq!(select_final_reply_text(&segs), "");

        let mut en_segs = TurnTextSegments::default();
        append_text(&mut en_segs.current_segment, "Let me check supervisor.rs:");
        on_tool_started(&mut en_segs, "read_file");
        assert_eq!(select_final_reply_text(&en_segs), "");
    }

    #[test]
    fn finds_source_user_message_beyond_80_intervening_system_events() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("acp-deep-scan", "").expect("group");
        let mut actor = cccc_contracts::Actor::new("antigravity-1");
        actor.runtime = ActorRuntime::Antigravity;
        actor.runtime_mode = cccc_contracts::RuntimeMode::Acp;
        cccc_core::actors::add(&mut group, actor).expect("add actor");
        store.save(&group).expect("save group");

        let ledger_path = store.ledger_path(&group.group_id).expect("ledger");
        let mut user_msg = Event::new("chat.message", &group.group_id);
        user_msg.by = "user".into();
        user_msg
            .data
            .insert("text".into(), json!("执行一个长耗时排查任务"));
        user_msg.data.insert("to".into(), json!(["@foreman"]));
        cccc_core::ledger::append(&ledger_path, &user_msg).expect("append user");

        // Append 160 intervening delivery/system events (> old 80-event tail limit).
        for i in 0..160 {
            let mut sys = Event::new("runtime.delivery", &group.group_id);
            sys.by = "system".into();
            sys.data.insert("seq".into(), json!(i));
            cccc_core::ledger::append(&ledger_path, &sys).expect("append sys");
        }

        maybe_publish_reply(
            &home,
            &group.group_id,
            "antigravity-1",
            "gen-deep",
            "turn-deep",
            std::slice::from_ref(&user_msg.id),
            "长耗时任务排查完毕，所有检查均已通过。",
        );

        let tail = cccc_core::ledger::tail(&ledger_path, 5).expect("tail");
        let reply = tail
            .iter()
            .find(|ev| ev.kind == "chat.message" && ev.by == "antigravity-1")
            .expect("bridged reply must not be dropped past 80 intervening events");
        assert_eq!(reply.data["reply_to"].as_str(), Some(user_msg.id.as_str()));
    }

    #[test]
    fn bridges_reply_for_builtin_acp_actor_when_mcp_was_not_called() {
        let group = empty_group();
        let events = vec![chat_to(
            "u1",
            "user",
            &["@foreman"],
            "2026-12-24T10:00:00Z",
            "hello",
        )];
        let target = target(&group, &events, "u1");
        assert_eq!(target, Some((vec!["user".into()], Some("u1".into()))));
    }

    #[test]
    fn priority_reply_does_not_suppress_the_other_queued_answer() {
        let group = empty_group();
        let first = chat_to(
            "first",
            "user",
            &["@foreman"],
            "2026-12-24T10:00:00Z",
            "first",
        );
        let next = chat_to(
            "next",
            "user",
            &["@foreman"],
            "2026-12-24T10:00:01Z",
            "priority",
        );
        let mut reply = chat_to(
            "reply",
            "antigravity-1",
            &["user"],
            "2026-12-24T10:00:02Z",
            "answer",
        );
        reply.data.insert("reply_to".into(), json!("next"));
        reply
            .data
            .insert("client_id".into(), json!("acp-bridge:test:2"));
        let events = [first, next, reply];
        assert!(target(&group, &events, "first").is_some());
        assert!(target(&group, &events, "next").is_none());
    }

    #[test]
    fn skips_bridge_when_actor_already_replied_to_user_via_mcp() {
        let group = empty_group();
        let events = vec![
            chat_to("u1", "user", &["@foreman"], "2026-12-24T10:00:00Z", "hello"),
            chat_to(
                "r1",
                "antigravity-1",
                &["user"],
                "2026-12-24T10:00:02Z",
                "hi via mcp",
            ),
        ];
        let target = target(&group, &events, "u1");
        assert_eq!(target, None);
    }

    #[test]
    fn allows_bridge_to_user_after_foreman_dispatches_peer_via_mcp() {
        let group = empty_group();
        let events = vec![
            chat_to(
                "u1",
                "user",
                &["@foreman"],
                "2026-12-24T10:00:00Z",
                "协调一下前端",
            ),
            chat_to(
                "d1",
                "antigravity-1",
                &["peer-1"],
                "2026-12-24T10:00:02Z",
                "请检查前端样式",
            ),
        ];
        let target = target(&group, &events, "u1");
        assert_eq!(target, Some((vec!["user".into()], Some("u1".into()))));
    }

    #[test]
    fn never_auto_bridges_agent_to_agent_or_system_or_connect_events() {
        let group = empty_group();
        let peer_msg = chat_to(
            "p1",
            "peer-1",
            &["antigravity-1"],
            "2026-12-24T10:00:00Z",
            "done",
        );
        assert_eq!(target(&group, &[peer_msg], "p1"), None);

        let mut notify = Event::new("system.notify", "g_test");
        notify.id = "sys1".into();
        notify.by = "system".into();
        assert_eq!(target(&group, &[notify], "sys1"), None);

        let mut connect_ev = chat_to(
            "c1",
            "user",
            &["@foreman"],
            "2026-12-24T10:00:00Z",
            "remote",
        );
        connect_ev
            .data
            .insert("src_group_id".into(), json!("g_remote"));
        assert_eq!(target(&group, &[connect_ev], "c1"), None);
    }

    #[test]
    fn filters_no_reply_and_internal_mcp_housekeeping_lines() {
        assert!(is_silent_or_housekeeping("[NO_REPLY]"));
        assert!(is_silent_or_housekeeping("`[no_reply]`"));
        assert!(is_silent_or_housekeeping("<no_reply>"));
        assert!(is_silent_or_housekeeping("[NO_REPLY]\n[NO_REPLY]"));
        assert!(is_silent_or_housekeeping("[NO_REPLY][NO_REPLY]"));
        assert_eq!(
            strip_silent_tokens("[NO_REPLY]\n[NO_REPLY]\n确认是 Bug，已修好。"),
            "确认是 Bug，已修好。"
        );
        assert_eq!(
            strip_silent_tokens("[NO_REPLY][NO_REPLY]确认是 Bug"),
            "确认是 Bug"
        );
        assert_eq!(
            strip_silent_tokens("正文里提到 [NO_REPLY] 不应被删掉"),
            "正文里提到 [NO_REPLY] 不应被删掉"
        );
        assert!(is_silent_or_housekeeping("已回复用户消息 `abc123`"));
        assert!(is_silent_or_housekeeping("Replied to user via MCP"));
        assert!(!is_silent_or_housekeeping(
            "已完成代码修改，共改动 2 个文件。"
        ));
    }

    #[test]
    fn publishes_bridged_reply_into_real_group_ledger_and_dedupes() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("acp-bridge-test", "").expect("group");
        let mut actor = cccc_contracts::Actor::new("antigravity-1");
        actor.runtime = ActorRuntime::Antigravity;
        actor.runtime_mode = cccc_contracts::RuntimeMode::Acp;
        cccc_core::actors::add(&mut group, actor).expect("add actor");
        store.save(&group).expect("save group");

        let ledger_path = store.ledger_path(&group.group_id).expect("ledger");
        let mut user_msg = Event::new("chat.message", &group.group_id);
        user_msg.by = "user".into();
        user_msg.data.insert("text".into(), json!("hello agy"));
        user_msg.data.insert("to".into(), json!(["@foreman"]));
        cccc_core::ledger::append(&ledger_path, &user_msg).expect("append user");

        // A turn that answers no known message is never sent, even right after
        // an unanswered one.
        for source in [vec![], vec![" ".to_owned()], vec!["missing".to_owned()]] {
            maybe_publish_reply(
                &home,
                &group.group_id,
                "antigravity-1",
                "gen-1",
                "turn-0",
                &source,
                "后台任务的输出",
            );
        }
        let events = cccc_core::ledger::tail(&ledger_path, 20).expect("tail");
        assert!(events.iter().all(|ev| ev.by != "antigravity-1"));

        maybe_publish_reply(
            &home,
            &group.group_id,
            "antigravity-1",
            "gen-1",
            "turn-1",
            std::slice::from_ref(&user_msg.id),
            "你好，这是统一 ACP 直出落盘回复。",
        );

        let events = cccc_core::ledger::tail(&ledger_path, 20).expect("tail");
        let replies: Vec<_> = events
            .iter()
            .filter(|ev| ev.kind == "chat.message" && ev.by == "antigravity-1")
            .collect();
        assert_eq!(
            replies.len(),
            1,
            "expected 1 bridged reply, got: {events:?}"
        );
        assert_eq!(
            replies[0].data["text"].as_str(),
            Some("你好，这是统一 ACP 直出落盘回复。")
        );
        assert_eq!(
            replies[0].data["reply_to"].as_str(),
            Some(user_msg.id.as_str())
        );

        // Calling a second time must be idempotent / skipped.
        maybe_publish_reply(
            &home,
            &group.group_id,
            "antigravity-1",
            "gen-1",
            "turn-1",
            std::slice::from_ref(&user_msg.id),
            "你好，这是统一 ACP 直出落盘回复。",
        );
        let events_after = cccc_core::ledger::tail(&ledger_path, 20).expect("tail");
        let replies_after: Vec<_> = events_after
            .iter()
            .filter(|ev| ev.kind == "chat.message" && ev.by == "antigravity-1")
            .collect();
        assert_eq!(replies_after.len(), 1);
    }

    #[test]
    fn bridges_shared_group_remote_human_and_rejects_group_chat_or_removed_member() {
        let mut group = empty_group();
        group.extra.insert(
            "shared_group".into(),
            json!({
                "handle": "ethanai",
                "people": [
                    {"handle": "ethanai", "owner": false},
                    {"handle": "waterbang", "owner": true},
                    {"handle": "oldmate", "removed": true}
                ]
            }),
        );

        let remote_msg = chat_to(
            "ev-remote",
            "user:waterbang",
            &["ethanai-dev"],
            "2026-12-29T08:40:00Z",
            "在吗",
        );
        assert_eq!(
            target(&group, std::slice::from_ref(&remote_msg), "ev-remote"),
            Some((vec!["user:waterbang".into()], Some("ev-remote".into())))
        );

        // 若已通过 MCP 显式发给 user:waterbang，则跳过直出桥接防双发。
        let explicit_mcp_reply = chat_to(
            "ev-mcp",
            "antigravity-1",
            &["user:waterbang"],
            "2026-12-29T08:40:05Z",
            "在线的",
        );
        assert_eq!(
            target(
                &group,
                &[remote_msg.clone(), explicit_mcp_reply],
                "ev-remote"
            ),
            None
        );

        // 共享群公开闲聊 (group_chat=true) 不自动桥接。
        let mut group_chat = remote_msg.clone();
        group_chat.id = "ev-chat".into();
        group_chat.data.insert("group_chat".into(), json!(true));
        assert_eq!(target(&group, &[group_chat], "ev-chat"), None);

        // 已移除成员或非共享群成员不得自动桥接。
        let removed_msg = chat_to(
            "ev-removed",
            "user:oldmate",
            &["ethanai-dev"],
            "2026-12-29T08:40:02Z",
            "hi",
        );
        assert_eq!(target(&group, &[removed_msg], "ev-removed"), None);
    }
    #[test]
    fn bridges_substantive_user_report_when_peer_relay_closes_unanswered_user_request() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path()).expect("home");
        let store = GroupStore::new(home.clone()).expect("store");
        let mut group = store.create("relay-closure", "").expect("group");
        let mut actor_a = cccc_contracts::Actor::new("secretary-a");
        actor_a.runtime = ActorRuntime::Claude;
        actor_a.runtime_mode = cccc_contracts::RuntimeMode::Structured;
        cccc_core::actors::add(&mut group, actor_a).expect("add actor_a");
        let mut actor_b = cccc_contracts::Actor::new("worker-b");
        actor_b.runtime = ActorRuntime::Antigravity;
        actor_b.runtime_mode = cccc_contracts::RuntimeMode::Acp;
        cccc_core::actors::add(&mut group, actor_b).expect("add actor_b");
        store.save(&group).expect("save group");

        let ledger_path = store.ledger_path(&group.group_id).expect("ledger");
        let u1 = chat_to("u1", "user", &["secretary-a"], "2026-12-30T01:56:49Z", "做");
        let mut d1 = chat_to(
            "d1",
            "secretary-a",
            &["worker-b"],
            "2026-12-30T01:57:04Z",
            "请按规则跑盲测第二轮",
        );
        d1.data.insert("reply_to".into(), json!("u1"));
        let p1 = chat_to(
            "p1",
            "worker-b",
            &["secretary-a"],
            "2026-12-30T02:20:50Z",
            "1020 次盲考全部跑完交卷",
        );
        let mut d2 = chat_to(
            "d2",
            "secretary-a",
            &["worker-b"],
            "2026-12-30T02:21:12Z",
            "评卷完成，我现在直接向用户汇报，你不用重复报。",
        );
        d2.data.insert("reply_to".into(), json!("p1"));

        for ev in [&u1, &d1, &p1, &d2] {
            cccc_core::ledger::append(&ledger_path, ev).expect("append");
        }

        // Short ack or [NO_REPLY] in a peer-triggered turn must still be dropped.
        for short_or_silent in ["[NO_REPLY]", "好的，已归档。", "Done."] {
            maybe_publish_reply(
                &home,
                &group.group_id,
                "secretary-a",
                "gen-relay",
                "turn-short",
                std::slice::from_ref(&p1.id),
                short_or_silent,
            );
        }
        let after_short = cccc_core::ledger::tail(&ledger_path, 20).expect("tail");
        assert!(
            after_short
                .iter()
                .all(|ev| !(ev.by == "secretary-a" && event_addresses_any_human(ev))),
            "short/silent output on peer turn must never bridge to user"
        );

        // Substantive final report after replying to peer via MCP must bridge back to user.
        let report = "补考第二轮评卷结果：主测带原声准确率 65.6%（95% 区间 52.5%–77.5%），未达到 75% 过线标准，按约定结束本次实验、不再投入建工具。";
        let pending = maybe_publish_reply(
            &home,
            &group.group_id,
            "secretary-a",
            "gen-relay",
            "turn-report",
            std::slice::from_ref(&p1.id),
            report,
        );
        assert!(
            pending.is_none(),
            "a bridged report must not also prompt the user"
        );

        let tail = cccc_core::ledger::tail(&ledger_path, 20).expect("tail");
        let bridged: Vec<_> = tail
            .iter()
            .filter(|ev| ev.by == "secretary-a" && event_addresses_any_human(ev))
            .collect();
        assert_eq!(
            bridged.len(),
            1,
            "expected 1 bridged relay report: {tail:?}"
        );
        assert_eq!(bridged[0].data["reply_to"].as_str(), Some("u1"));
        assert_eq!(bridged[0].data["text"].as_str(), Some(report));

        // Second invocation must not duplicate once user has been answered.
        maybe_publish_reply(
            &home,
            &group.group_id,
            "secretary-a",
            "gen-relay",
            "turn-report-2",
            std::slice::from_ref(&p1.id),
            report,
        );
        let tail_after = cccc_core::ledger::tail(&ledger_path, 20).expect("tail");
        let bridged_after: Vec<_> = tail_after
            .iter()
            .filter(|ev| ev.by == "secretary-a" && event_addresses_any_human(ev))
            .collect();
        assert_eq!(bridged_after.len(), 1);
    }

    #[test]
    fn peer_relay_fallback_does_not_leak_when_user_already_answered_or_peer_not_replied() {
        let mut group = empty_group();
        let mut a = cccc_contracts::Actor::new("secretary-a");
        a.runtime = ActorRuntime::Claude;
        cccc_core::actors::add(&mut group, a).expect("add a");

        // Case 1: Actor already answered user before peer ping-pong -> must NOT bridge.
        let u1 = chat_to("u1", "user", &["secretary-a"], "2026-12-30T01:00:00Z", "做");
        let r_user = chat_to(
            "ru1",
            "secretary-a",
            &["user"],
            "2026-12-30T01:00:05Z",
            "收到，我让队友跑一下。",
        );
        let d1 = chat_to(
            "d1",
            "secretary-a",
            &["worker-b"],
            "2026-12-30T01:00:06Z",
            "去跑吧",
        );
        let p1 = chat_to(
            "p1",
            "worker-b",
            &["secretary-a"],
            "2026-12-30T01:10:00Z",
            "跑完了",
        );
        let d2 = chat_to(
            "d2",
            "secretary-a",
            &["worker-b"],
            "2026-12-30T01:10:05Z",
            "收到",
        );
        let temp1 = tempfile::tempdir().expect("tempdir");
        let ledger1 = temp1.path().join("ledger.jsonl");
        for ev in [&u1, &r_user, &d1, &p1, &d2] {
            cccc_core::ledger::append(&ledger1, ev).expect("append");
        }
        assert_eq!(
            resolve_peer_relay_target(&group, &ledger1, "secretary-a", "p1"),
            None
        );

        // Case 2: Actor did NOT reply to peer in this turn -> must NOT bridge to user.
        let temp2 = tempfile::tempdir().expect("tempdir");
        let ledger2 = temp2.path().join("ledger.jsonl");
        for ev in [&u1, &d1, &p1] {
            cccc_core::ledger::append(&ledger2, ev).expect("append");
        }
        assert_eq!(
            resolve_peer_relay_target(&group, &ledger2, "secretary-a", "p1"),
            None
        );

        // Case 3: Pure peer chatter with no prior user request -> must NOT bridge.
        let temp3 = tempfile::tempdir().expect("tempdir");
        let ledger3 = temp3.path().join("ledger.jsonl");
        for ev in [&d1, &p1, &d2] {
            cccc_core::ledger::append(&ledger3, ev).expect("append");
        }
        assert_eq!(
            resolve_peer_relay_target(&group, &ledger3, "secretary-a", "p1"),
            None
        );
    }

    #[test]
    fn schedule_tool_detection_and_cancelled_reply_selection_protect_substantive_reports() {
        assert!(is_long_wait_schedule_tool("schedule"));
        assert!(is_long_wait_schedule_tool("Run schedule"));
        assert!(is_long_wait_schedule_tool("Failed: Run schedule"));
        assert!(!is_long_wait_schedule_tool("cccc_task"));
        assert!(!is_long_wait_schedule_tool("Run bash"));

        // Substantive answer streamed after starting a long-wait schedule timer is preserved.
        let mut after_schedule = TurnTextSegments::default();
        on_tool_started(&mut after_schedule, "Run schedule");
        append_text(
            &mut after_schedule.current_segment,
            "半场复盘已完成：前 10 分钟转化稳定，发现 2 处口误需要立刻在提词器中修正。",
        );
        assert!(select_cancelled_wait_reply_text(&after_schedule).is_some());

        // Substantive answer written right before starting a trailing schedule timer is preserved.
        let mut before_schedule = TurnTextSegments::default();
        append_text(
            &mut before_schedule.current_segment,
            "已完成初验报告并核对全部重点指标，后续将按既定计划继续跟进复盘结果。",
        );
        on_tool_started(&mut before_schedule, "Run schedule");
        assert!(select_cancelled_wait_reply_text(&before_schedule).is_some());

        // Transitional preambles, short fragments, and silent markers are never published on cancel.
        let mut preamble = TurnTextSegments::default();
        append_text(&mut preamble.current_segment, "我先查一下实时数据，稍等...");
        on_tool_started(&mut preamble, "Run schedule");
        assert_eq!(select_cancelled_wait_reply_text(&preamble), None);

        let mut silent = TurnTextSegments::default();
        on_tool_started(&mut silent, "Run schedule");
        append_text(&mut silent.current_segment, "[NO_REPLY]");
        assert_eq!(select_cancelled_wait_reply_text(&silent), None);
    }
}
