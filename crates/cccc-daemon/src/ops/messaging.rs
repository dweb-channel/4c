use super::operation::{
    Operation,
    Policy::{Read, Write},
};
use cccc_contracts::message_args::{self, MessageWrite};
use cccc_contracts::{DaemonRequest, Event};
use cccc_core::{GroupDoc, HomeLayout};
use serde_json::{Map, Value, json};

use crate::dispatch::{OpError, OpResult, object, required_arg, store, string_arg};
use crate::ops::{actor_delivery, messaging_inbox};

mod cancellation;
pub(crate) mod cross_group_attachments;
mod cross_group_preflight;
mod external_source;
pub(super) mod files;
pub(crate) mod install_command;
mod message_validation;
mod message_wake;
pub(crate) mod reply_questions;
mod slash_skill;
mod stream;
mod task_answered;
mod tracked_send;
mod voice_relay;

mod append;
mod cross_group;
mod delivery;
mod send;
mod upload_preflight;

pub(super) use append::{
    accept_arguments, append, find_event, load, reject_host_provenance, validate_shared_group_chat,
};
pub(crate) use cross_group::reply_crosses_groups;
pub(super) use cross_group::{
    map_own_relay_reply, reject_changed_parent, reject_other_destination,
};
pub(super) use delivery::{
    REQUESTER_REMOVED_REASON, append_local_reply_request_cancel, append_system_reply_request_cancel,
};
pub(super) use send::{InPlace, effective_message_author, send, send_answer};
pub(super) use upload_preflight::validate_upload_content;

use append::{
    accept_upload_arguments, append_in_scope, default_reply_recipients, follows_chet_answer,
    message_scope, recipient_tokens,
};
use cross_group::{
    apply_local_default, cross_group_reply_request, reject_remote_reply_route, reply_cross_group,
    reply_target_conflict, routed_reply_recipients, send_cross_group,
};
use delivery::{message_deliver, reply_request_cancel};
use send::{MessageOrigin, duplicate_send, reject_chet_cross_group, send_with_audience_policy};
use upload_preflight::{find_reply_retry, message_upload_preflight, upload_preflight_data};

pub(super) fn send_local_session(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    send(home, request, "chat.message")
}

pub(super) fn resolve_operation(request: &DaemonRequest) -> Option<Operation> {
    Some(match request.op.as_str() {
        "send" | "message_send" => Operation::new(Write, |home, request| {
            accept_arguments(request, MessageWrite::Send)?;
            let request = &external_source::normalized(request)?;
            if let Some(answered) = super::reply_requests::answer_from_im(home, request)? {
                return answered;
            }
            send(home, request, "chat.message")
        }),
        "send_files" => Operation::new(Write, |home, request| {
            accept_arguments(request, MessageWrite::SendFiles)?;
            let request = &external_source::normalized(request)?;
            send_files(home, request)
        }),
        "send_cross_group" => Operation::new(Write, |home, request| {
            accept_arguments(request, MessageWrite::SendCrossGroup)?;
            send_cross_group(home, request)
        }),
        "tracked_send" => Operation::new(Write, |home, request| {
            accept_arguments(request, MessageWrite::TrackedSend)?;
            tracked_send::handle(home, request)
        }),
        "slash_skill_dispatch" => Operation::new(Write, |home, request| {
            accept_arguments(request, MessageWrite::SlashSkillDispatch)?;
            slash_skill_dispatch(home, request)
        }),
        "reply" => Operation::new(Write, |home, request| {
            accept_arguments(request, MessageWrite::Reply)?;
            let request = &external_source::normalized(request)?;
            reply(home, request)
        }),
        "message_upload_preflight" => Operation::new(Read, |home, request| {
            accept_upload_arguments(request)?;
            message_upload_preflight(home, request)
        }),
        "reply_request_cancel" => Operation::new(Write, reply_request_cancel),
        "reply_request_answer" => Operation::new(Write, super::reply_requests::answer),
        "user_reply_requests" => Operation::new(Read, super::reply_requests::page),
        "user_reply_requests_summary" => Operation::new(Read, super::reply_requests::summary),
        "message_deliver" => Operation::new(Write, message_deliver),
        "stream_emit" => Operation::new(Write, stream::emit),
        "system_notify" => Operation::new(Write, |home, request| {
            accept_arguments(request, MessageWrite::SystemNotify)?;
            send(home, request, "system.notify")
        }),
        "ledger_tail" => Operation::new(Read, super::messaging_query::tail),
        "ledger_search" => Operation::new(Read, super::messaging_query::search),
        "ledger_window" => Operation::new(Read, super::messaging_query::window),
        "ledger_statuses" => Operation::new(Read, super::messaging_status::statuses),
        "message_read_status" => Operation::new(Read, super::messaging_status::read_status),
        "inbox_peek" => Operation::new(Write, messaging_inbox::peek),
        "inbox_read" => Operation::new(Write, messaging_inbox::read),
        "inbox_summary" => Operation::new(Read, messaging_inbox::summary),
        "message_history" => Operation::new(Read, messaging_inbox::history),
        "voice_relay_group" => Operation::new(Read, voice_relay::group),
        "voice_relay_targets" => Operation::new(Read, |home, _request| voice_relay::roster(home)),
        "voice_relay_record" => Operation::new(Write, voice_relay::record),
        _ => return None,
    })
}

fn send_files(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    reject_host_provenance(&request.args)?;
    let group = load(home, request)?;
    let paths = request
        .args
        .get("paths")
        .and_then(Value::as_array)
        .filter(|paths| !paths.is_empty())
        .ok_or_else(|| OpError::new("invalid_paths", "paths must be a non-empty array"))?;
    if request
        .args
        .get("attachments")
        .is_some_and(|attachments| !attachments.is_null())
    {
        return Err(OpError::new(
            "invalid_attachments",
            "send_files owns attachments; do not provide attachment records",
        ));
    }
    // A question is sent with `send`; refusing it here keeps this path's
    // promise that a retry or a failed check reads and stores no file.
    reply_questions::reject_fields(&request.args, "send_files")?;
    if string_arg(request, "dst_group_id").is_some_and(|value| !value.trim().is_empty()) {
        return cross_group_preflight::send_files(home, request, &group, paths);
    }
    let authority_by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    let by = effective_message_author(home, request, &authority_by)?;
    if let Some(event) =
        super::message_idempotency::find(home, &group.group_id, "chat.message", &by, &request.args)
            .map_err(super::message_idempotency::not_checked)?
    {
        return duplicate_send(event);
    }

    let mut preflight: Map<String, Value> = request
        .args
        .iter()
        .filter(|(key, _)| !matches!(key.as_str(), "group_id" | "by" | "paths"))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    message_validation::normalize_destination(&mut preflight)?;
    message_validation::check_reply_participants(home, &group, None, &preflight)?;
    apply_local_default(home, &group, &by, &mut preflight);
    super::messaging_recipients::normalize_chat_preflight(&group, &by, &mut preflight, false)?;
    validate_shared_group_chat(&group, &by, &preflight)?;

    let files = files::read(&group, &authority_by, paths, u64::MAX)?;
    let mut forwarded = request.clone();
    files.apply(home, &group, &mut forwarded.args)?;
    send(home, &forwarded, "chat.message")
}

fn slash_skill_dispatch(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    let dispatch = slash_skill::prepare(home, request)?;
    let response = send(home, &dispatch.request, "chat.message")?;
    slash_skill::response(&dispatch, &response)
}

fn reply(home: &HomeLayout, request: &DaemonRequest) -> OpResult {
    reject_host_provenance(&request.args)?;
    if ["priority", "reply_required", "requires_ack"]
        .iter()
        .any(|key| request.args.contains_key(*key))
    {
        return Err(OpError::new(
            "unsupported_message_fields",
            "reply accepts message_mode=send or mail; legacy delivery fields are not supported",
        ));
    }
    let message_mode = string_arg(request, "message_mode")
        .map(|mode| mode.trim().to_ascii_lowercase())
        .filter(|mode| !mode.is_empty())
        .unwrap_or_else(|| "send".into());
    if !matches!(message_mode.as_str(), "send" | "mail" | "request_reply") {
        return Err(OpError::new(
            "invalid_message_mode",
            "reply message_mode must be send, mail, or request_reply (request_reply is only for local replies to user)",
        ));
    }
    // Idempotency, routing and both ledgers compare and record full IDs only.
    let resolved = super::event_prefix::with_full_reply_target(home, request)?;
    let request = resolved.as_ref().unwrap_or(request);
    if request
        .args
        .get("answer")
        .is_some_and(|answer| !answer.is_null())
    {
        reply_questions::reject_question(&request.args, "an answer")?;
        if message_mode != "send" {
            return Err(OpError::new("invalid_message_mode", "an answer uses send"));
        }
        return super::reply_requests::answer_as_chet(home, request);
    }
    let reply_to = required_arg(request, "reply_to")?;
    let group = load(home, request)?;
    let authority_by = string_arg(request, "by").unwrap_or_else(|| "user".into());
    let by = effective_message_author(home, request, &authority_by)?;
    find_reply_retry(home, &group.group_id, &by, request, &reply_to)?;
    let target = find_event(home, &group.group_id, &reply_to)?;
    if target.data.contains_key("connect_message") {
        reply_questions::reject_question(&request.args, "a Connect reply")?;
        if message_mode == "request_reply" {
            return Err(OpError::new(
                "invalid_message_mode",
                "Connect reply message_mode must be send or mail",
            ));
        }
        reject_remote_reply_route(request)?;
        return super::connect_outbound::reply(
            home,
            request,
            &group,
            &target,
            &message_mode,
            false,
        );
    }
    reject_retired_reply(home, &target)?;
    let service_reply = is_default_service_reply(home, request, &group, &by, &target)?;
    let mut forwarded = request.clone();
    forwarded
        .args
        .insert("message_mode".into(), Value::String(message_mode.clone()));
    forwarded
        .args
        .insert("reply_to".into(), Value::String(reply_to));
    external_source::prepare_reply(&group, &by, &mut forwarded.args);
    super::message_metadata::add_reply_snapshot(&target, &mut forwarded.args);
    if recipient_tokens(&forwarded.args).is_empty() && !service_reply {
        forwarded.args.insert(
            "to".into(),
            json!(default_reply_recipients(&group, &by, &target)),
        );
    }
    // A reply aimed at a `src_group::actor` token (the default recipients of a
    // locally relayed cross-group message) routes back through
    // send_cross_group instead of failing recipient resolution.
    let routed = routed_reply_recipients(&forwarded.args);
    if !routed.is_empty() {
        reply_questions::reject_question(&request.args, "a cross-group reply")?;
        if message_mode == "request_reply" {
            return Err(OpError::new(
                "invalid_message_mode",
                "cross-group reply message_mode must be send or mail",
            ));
        }
        reject_remote_reply_route(request)?;
        return reply_cross_group(home, &forwarded, &target, &routed);
    }
    let asks_question = request
        .args
        .get("question")
        .is_some_and(|value| !value.is_null());
    // 回复路径上的 request_reply 仅对本组内发给 user 的回复放开，避免 agent 间产生循环回复义务。
    // 带 question 的非法调用交给 send_with_audience_policy 里的 require_user_request 统一返回 invalid_question。
    if message_mode == "request_reply" && !asks_question {
        let recipients = recipient_tokens(&forwarded.args);
        let user_only = recipients.len() == 1 && matches!(recipients[0].trim(), "user" | "@user");
        if service_reply || by == "user" || !user_only {
            return Err(OpError::new(
                "invalid_message_mode",
                "reply message_mode=request_reply is only allowed when replying to user alone",
            ));
        }
    }
    send_with_audience_policy(
        home,
        &forwarded,
        "chat.message",
        MessageOrigin::Group,
        None,
        service_reply,
    )
}

fn is_default_service_reply(
    home: &HomeLayout,
    request: &DaemonRequest,
    group: &GroupDoc,
    by: &str,
    target: &Event,
) -> Result<bool, OpError> {
    let recipients = recipient_tokens(&request.args);
    let im = request.args.get("transport").and_then(Value::as_str) == Some("im");
    if im && recipients.iter().any(|to| to.eq_ignore_ascii_case("@chet")) {
        return Err(OpError::new(
            "chet_im_unsupported",
            "Chet is not available through IM; use the Chet panel",
        ));
    }
    if !recipients.is_empty()
        || target.by != cccc_core::actors::CHET_SERVICE_PRINCIPAL
        || by == cccc_core::actors::CHET_SERVICE_PRINCIPAL
    {
        return Ok(false);
    }
    let uses_request_thread = follows_chet_answer(group, by, target);
    if im && !uses_request_thread {
        return Err(OpError::new(
            "chet_im_unsupported",
            "Chet is not available through IM; use the Chet panel",
        ));
    }
    if !cccc_core::actors::is_chet_message(home, group, target).map_err(OpError::io)? {
        return Err(OpError::new(
            "invalid_recipient",
            "Cannot verify this Chet message's origin in this Group; use @chet to start a new message",
        ));
    }
    Ok(!uses_request_thread)
}

pub(super) fn reject_retired_reply(home: &HomeLayout, target: &Event) -> Result<(), OpError> {
    use cccc_core::group_bridge_retirement::{is_retired_message, is_retired_receipt};
    let path = store(home)?
        .ledger_path(&target.group_id)
        .map_err(OpError::io)?;
    let retired = is_retired_message(target)
        || cccc_core::ledger::inspect(&path, |events, _| {
            events.iter().any(|event| {
                is_retired_receipt(event)
                    && event.data.get("source_event_id").and_then(Value::as_str) == Some(&target.id)
            })
        })
        .map_err(OpError::io)?;
    if retired {
        return Err(OpError::new(
            "group_bridge_retired",
            "This historical message used manual Group Bridge. Start a new conversation through CCCC Connect.",
        ));
    }
    Ok(())
}
