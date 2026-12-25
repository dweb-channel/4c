//! Automatic outbound bridge from structured ACP final text to CCCC group chat.
//!
//! Unified ACP direct-reply contract:
//! - Only bridges the post-tool final assistant segment (never concatenating
//!   pre-tool commentary scatter into the formal reply bubble).
//! - Guardrail 1: Never auto-bridges `system.notify` (e.g. Stand-up), `mail`
//!   silent deliveries, cross-group Connect relays, or Chet proxy events.
//! - Guardrail 2: Only auto-bridges turns triggered by `user` (agent-to-agent
//!   turns keep explicit MCP routing so peers never fall into ping-pong loops).
//! - Guardrail 3: Steps aside if the actor output `[NO_REPLY]` / housekeeping
//!   text, or already posted a `chat.message` to `user` (or replying to the
//!   triggering event) via MCP during the turn. Forwarding a delegation to
//!   `@peer` alone does NOT suppress bridging the final progress summary back
//!   to `user`.

use cccc_contracts::{ActorRuntime, DaemonRequest, Event};
use cccc_core::{GroupDoc, GroupStore, HomeLayout};
use serde_json::{Map, Value, json};
use std::borrow::Cow;
use std::ops::ControlFlow;
use std::path::Path;

const MAX_ACCUMULATED_BYTES: usize = 256 * 1024;
const LEDGER_TAIL_SCAN: usize = 500;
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

/// Identifies internal working-memory and coordination tools (`cccc_agent_state`,
/// `cccc_actor_notes`, `cccc_task`, `cccc_backlog`, `cccc_coordination`, etc.)
/// that agents routinely invoke *after* writing their substantive user answer.
#[must_use]
pub(super) fn is_housekeeping_memory_tool(tool_title: &str) -> bool {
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
    // Strip trailing arguments if a tool title includes parameters (e.g. `cccc_task update`).
    let token = name.split_whitespace().next().unwrap_or(name);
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
    let current = segments.current_segment.trim();
    let pre_body = segments.pre_memory_tool_body.trim();
    if segments.trailing_tool_is_memory_only && !pre_body.is_empty() {
        if current.is_empty() || is_silent_or_housekeeping(current) {
            return Cow::Borrowed(pre_body);
        }
        if is_short_trailing_acknowledgement(pre_body, current) {
            return merge_pre_body_and_short_tail(pre_body, current);
        }
        return Cow::Borrowed(current);
    }
    if !current.is_empty() {
        return Cow::Borrowed(current);
    }
    let pre = segments.last_pre_tool_segment.trim();
    if pre.is_empty() || is_pre_tool_transitional_preamble(pre) {
        Cow::Borrowed("")
    } else {
        Cow::Borrowed(pre)
    }
}

/// Filters out explicit silent tokens (`[NO_REPLY]`) and short internal
/// housekeeping lines emitted after MCP replies or state updates.
pub(super) fn is_silent_or_housekeeping(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return true;
    }
    let unquoted = trimmed.trim_matches('`').trim();
    if unquoted.eq_ignore_ascii_case("[no_reply]")
        || unquoted.eq_ignore_ascii_case("<no_reply>")
        || unquoted.eq_ignore_ascii_case("no_reply")
    {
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

fn event_addresses_user_or_replies_to(ev: &Event, source_id: &str) -> bool {
    if !source_id.is_empty() && ev.data.get("reply_to").and_then(Value::as_str) == Some(source_id) {
        return true;
    }
    let Some(to) = ev.data.get("to").and_then(Value::as_array) else {
        // Broadcast / unspecified `to` reaches user in group chat.
        return true;
    };
    if to.is_empty() {
        return true;
    }
    to.iter().any(|item| {
        matches!(
            item.as_str().map(str::trim),
            Some("user" | "@user" | "@all")
        )
    })
}

/// Resolves whether and where the completed ACP turn should be bridged.
fn resolve_bridge_target(
    group: &GroupDoc,
    events: &[Event],
    actor_id: &str,
    source_event_id: Option<&str>,
    started_at: &str,
    runtime: ActorRuntime,
) -> Option<(Vec<String>, Option<String>)> {
    let tracked_id = source_event_id.map(str::trim).filter(|id| !id.is_empty());
    if let Some(id) = tracked_id {
        let idx = events.iter().rposition(|ev| ev.id == id)?;
        let source_ev = &events[idx];
        // Guardrail 1 & 2: Only bridge plain `chat.message` events sent by `user`.
        if source_ev.kind != "chat.message" || source_ev.by.trim() != "user" {
            return None;
        }
        if is_special_non_direct_user_event(group, source_ev) {
            return None;
        }
        // Guardrail 3: Skip if `actor_id` already replied to `source_ev` or
        // addressed `user` via MCP after `source_ev`. (Peer-only delegations
        // `to: ["peer-1"]` do NOT block reporting back to `user`.)
        if events[idx + 1..].iter().any(|ev| {
            ev.kind == "chat.message"
                && ev.by == actor_id
                && event_addresses_user_or_replies_to(ev, &source_ev.id)
        }) {
            return None;
        }
        return Some((vec!["user".into()], Some(source_ev.id.clone())));
    }

    // Fallback when no `source_event_id` was recorded (e.g. external ACP turn
    // or standalone plugin test): only bridge if the latest non-actor trigger
    // in the ledger is a plain `user` chat message and no reply to `user`
    // followed it.
    if !runtime.supports_acp_mode() {
        return None;
    }
    let last_trigger_idx = events.iter().rposition(|ev| {
        ev.by.trim() != actor_id && matches!(ev.kind.as_str(), "chat.message" | "system.notify")
    })?;
    let trigger = &events[last_trigger_idx];
    if trigger.kind != "chat.message"
        || trigger.by.trim() != "user"
        || is_special_non_direct_user_event(group, trigger)
    {
        return None;
    }
    if events[last_trigger_idx + 1..].iter().any(|ev| {
        ev.kind == "chat.message"
            && ev.by == actor_id
            && (ev.ts.as_str() >= started_at || event_addresses_user_or_replies_to(ev, &trigger.id))
    }) {
        return None;
    }
    Some((vec!["user".into()], Some(trigger.id.clone())))
}

/// Scans newest-first across rotated ledger segments to resolve a known
/// `source_event_id` even when hundreds of intervening system/delivery events
/// were appended during a multi-minute turn.
fn resolve_tracked_target_from_ledger(
    group: &GroupDoc,
    ledger_path: &Path,
    actor_id: &str,
    tracked_id: &str,
) -> Option<(Vec<String>, Option<String>)> {
    let mut found_source: Option<Event> = None;
    let mut already_replied_to_user = false;
    let mut scanned = 0usize;
    let _ = cccc_core::ledger::visit_newest_first(ledger_path, |ev| {
        scanned += 1;
        if ev.id == tracked_id {
            found_source = Some(ev);
            return ControlFlow::Break(());
        }
        if ev.kind == "chat.message"
            && ev.by == actor_id
            && event_addresses_user_or_replies_to(&ev, tracked_id)
        {
            already_replied_to_user = true;
        }
        if scanned >= MAX_REVERSE_SCAN_EVENTS {
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    });
    let source_ev = found_source?;
    if source_ev.kind != "chat.message" || source_ev.by.trim() != "user" {
        return None;
    }
    if is_special_non_direct_user_event(group, &source_ev) || already_replied_to_user {
        return None;
    }
    Some((vec!["user".into()], Some(source_ev.id)))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn maybe_publish_reply(
    home: &HomeLayout,
    group_id: &str,
    actor_id: &str,
    runtime: ActorRuntime,
    generation: &str,
    turn_id: &str,
    source_event_id: Option<&str>,
    started_at: &str,
    final_text: &str,
) {
    let text = final_text.trim();
    if is_silent_or_housekeeping(text) {
        return;
    }
    let Ok(store) = GroupStore::new(home.clone()) else {
        return;
    };
    let Ok(group) = store.load(group_id) else {
        return;
    };
    let Ok(ledger_path) = store.ledger_path(&group.group_id) else {
        return;
    };
    let tracked_id = source_event_id.map(str::trim).filter(|id| !id.is_empty());
    let resolved = if let Some(id) = tracked_id {
        resolve_tracked_target_from_ledger(&group, &ledger_path, actor_id, id)
    } else {
        let events = cccc_core::ledger::tail(&ledger_path, LEDGER_TAIL_SCAN).unwrap_or_default();
        resolve_bridge_target(&group, &events, actor_id, None, started_at, runtime)
    };
    let Some((to, reply_to)) = resolved else {
        return;
    };

    let client_id = format!("acp-bridge:{generation}:{turn_id}");
    let mut args = Map::from_iter([
        ("group_id".into(), json!(group.group_id)),
        ("by".into(), json!(actor_id)),
        ("text".into(), json!(text)),
        ("to".into(), json!(to)),
        ("message_mode".into(), json!("send")),
        ("client_id".into(), json!(client_id)),
        ("format".into(), json!("plain")),
    ]);
    if let Some(parent) = reply_to {
        args.insert("reply_to".into(), json!(parent));
    }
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
            "ACP outbound auto-bridge failed"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            ActorRuntime::Antigravity,
            "gen-deep",
            "turn-deep",
            Some(&user_msg.id),
            &user_msg.ts,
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
        let target = resolve_bridge_target(
            &group,
            &events,
            "antigravity-1",
            Some("u1"),
            "2026-12-24T10:00:01Z",
            ActorRuntime::Antigravity,
        );
        assert_eq!(target, Some((vec!["user".into()], Some("u1".into()))));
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
        let target = resolve_bridge_target(
            &group,
            &events,
            "antigravity-1",
            Some("u1"),
            "2026-12-24T10:00:01Z",
            ActorRuntime::Antigravity,
        );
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
        let target = resolve_bridge_target(
            &group,
            &events,
            "antigravity-1",
            Some("u1"),
            "2026-12-24T10:00:01Z",
            ActorRuntime::Antigravity,
        );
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
        assert_eq!(
            resolve_bridge_target(
                &group,
                &[peer_msg],
                "antigravity-1",
                Some("p1"),
                "2026-12-24T10:00:01Z",
                ActorRuntime::Antigravity,
            ),
            None
        );

        let mut notify = Event::new("system.notify", "g_test");
        notify.id = "sys1".into();
        notify.by = "system".into();
        assert_eq!(
            resolve_bridge_target(
                &group,
                &[notify],
                "antigravity-1",
                Some("sys1"),
                "2026-12-24T10:00:01Z",
                ActorRuntime::Antigravity,
            ),
            None
        );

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
        assert_eq!(
            resolve_bridge_target(
                &group,
                &[connect_ev],
                "antigravity-1",
                Some("c1"),
                "2026-12-24T10:00:01Z",
                ActorRuntime::Antigravity,
            ),
            None
        );
    }

    #[test]
    fn filters_no_reply_and_internal_mcp_housekeeping_lines() {
        assert!(is_silent_or_housekeeping("[NO_REPLY]"));
        assert!(is_silent_or_housekeeping("`[no_reply]`"));
        assert!(is_silent_or_housekeeping("<no_reply>"));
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

        maybe_publish_reply(
            &home,
            &group.group_id,
            "antigravity-1",
            ActorRuntime::Antigravity,
            "gen-1",
            "turn-1",
            Some(&user_msg.id),
            &user_msg.ts,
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
            ActorRuntime::Antigravity,
            "gen-1",
            "turn-1",
            Some(&user_msg.id),
            &user_msg.ts,
            "你好，这是统一 ACP 直出落盘回复。",
        );
        let events_after = cccc_core::ledger::tail(&ledger_path, 20).expect("tail");
        let replies_after: Vec<_> = events_after
            .iter()
            .filter(|ev| ev.kind == "chat.message" && ev.by == "antigravity-1")
            .collect();
        assert_eq!(replies_after.len(), 1);
    }
}
