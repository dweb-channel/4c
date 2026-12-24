use super::chet_card::{CardAction, CardDelivery, ChetCards, turn_of};
use super::dingtalk_inbound::{DingTalkAttachmentDownloader, has_attachments, inbound_text};
use super::dingtalk_outbound::{DingTalkOutboundSender, DingTalkTarget};
use super::dingtalk_streaming::DingTalkCardStreamer;
use super::outbound_chunks::fits_message;
use super::processing_reactions::DingTalkReactions;
use super::{
    AuthorizedChat, InboundDecision, InboundMetadata, completes_processing, dispatch_inbound_with,
    inbound_decision, is_outbound_or_stream, outbound_text, processing_reply_to,
    resolve_config_credential, spawn_outbound_matching, string,
};
use async_trait::async_trait;
use cccc_client::DaemonClient;
use cccc_contracts::Event;
use cccc_core::HomeLayout;
use dingtalk_stream::{
    AckMessage, CallbackHandler, ChatbotMessage, Credential, DingTalkStreamClient,
};
use serde_json::{Map, Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};
use tokio::task::JoinHandle;

pub(super) const PLATFORM: &str = "dingtalk";
const STOP_FAILED: &str = "暂时无法停止，请稍后再试。";

pub(super) async fn start(
    home: HomeLayout,
    daemon: DaemonClient,
    group_id: &str,
    config: &Map<String, Value>,
    ledger_events: crate::ledger_event_hub::LedgerEventHub,
    chet: Option<crate::codex_voice::CodexVoiceSessions>,
) -> Result<Vec<JoinHandle<()>>, String> {
    let app_key = resolve_config_credential(config, "dingtalk_app_key", "dingtalk_app_key_env")?;
    let app_secret =
        resolve_config_credential(config, "dingtalk_app_secret", "dingtalk_app_secret_env")?;
    let robot_code = if string(config, "dingtalk_robot_code").is_empty()
        && string(config, "dingtalk_robot_code_env").is_empty()
    {
        app_key.clone()
    } else {
        resolve_config_credential(config, "dingtalk_robot_code", "dingtalk_robot_code_env")?
    };
    let sessions = Arc::new(Mutex::new(load_sessions(&home, group_id)));
    let credential = Credential::new(app_key, app_secret);
    let inbound_media = Arc::new(DingTalkStreamClient::builder(credential.clone()).build());
    let reactions = DingTalkReactions::new(Arc::clone(&inbound_media), robot_code.clone());
    let handler = Handler {
        daemon: daemon.clone(),
        home: home.clone(),
        group_id: group_id.to_owned(),
        sessions: Arc::clone(&sessions),
        attachments: DingTalkAttachmentDownloader::new(
            Arc::clone(&inbound_media),
            robot_code.clone(),
        ),
        reactions: reactions.clone(),
        chet: chet.clone(),
    };
    let mut stream = DingTalkStreamClient::builder(credential)
        .register_callback_handler(ChatbotMessage::TOPIC, handler)
        .build();
    stream
        .get_access_token()
        .await
        .map_err(|error| format!("DingTalk credential verification failed: {error}"))?;

    let connection = tokio::spawn(async move {
        if let Err(error) = stream.start().await {
            tracing::error!(%error, "DingTalk IM stream stopped");
        }
    });
    let reaction_cleanup = reactions.cleanup_task();
    let chet_replies = spawn_chet_replies(
        daemon.clone(),
        group_id.to_owned(),
        robot_code.clone(),
        chet,
        DingTalkOutboundSender::new(
            home.clone(),
            group_id,
            Arc::clone(&inbound_media),
            robot_code.clone(),
        ),
        DingTalkCardStreamer::new(Arc::clone(&inbound_media), robot_code.clone()),
    );
    let outbound = spawn_outbound_matching(
        home.clone(),
        group_id.to_owned(),
        PLATFORM,
        ledger_events,
        OutboundSender {
            outbound: DingTalkOutboundSender::new(
                home,
                group_id,
                Arc::clone(&inbound_media),
                robot_code.clone(),
            ),
            cards: DingTalkCardStreamer::new(Arc::clone(&inbound_media), robot_code),
            sessions,
            reactions,
        },
        is_outbound_or_stream,
        |sender, authorized, event| async move {
            send_outbound(&sender, authorized, event).await;
        },
    );
    Ok(vec![connection, outbound, reaction_cleanup, chet_replies])
}

#[derive(Clone)]
struct Handler {
    daemon: DaemonClient,
    home: HomeLayout,
    group_id: String,
    sessions: Arc<Mutex<HashMap<String, SessionWebhook>>>,
    attachments: DingTalkAttachmentDownloader,
    reactions: DingTalkReactions,
    chet: Option<crate::codex_voice::CodexVoiceSessions>,
}

#[async_trait]
impl CallbackHandler for Handler {
    async fn process(
        &self,
        callback: &dingtalk_stream::messages::frames::MessageBody,
    ) -> (u16, String) {
        let raw: Value = match serde_json::from_str(&callback.data) {
            Ok(value) => value,
            Err(error) => return (AckMessage::STATUS_BAD_REQUEST, error.to_string()),
        };
        let message = match ChatbotMessage::from_value(&raw) {
            Ok(message) => message,
            Err(error) => return (AckMessage::STATUS_BAD_REQUEST, error.to_string()),
        };
        let chat_id = message.conversation_id.clone().unwrap_or_default();
        let text = inbound_text(&message);
        if chat_id.is_empty() || (text.is_empty() && !has_attachments(&message)) {
            return (AckMessage::STATUS_OK, "ignored empty message".into());
        }
        if let Some(url) = message
            .session_webhook
            .clone()
            .filter(|url| !url.is_empty())
        {
            let expires_at = message
                .session_webhook_expired_time
                .map_or(i64::MAX, normalize_epoch_seconds);
            let robot_code = message.robot_code.clone().unwrap_or_default();
            let conversation_type = message.conversation_type.clone().unwrap_or_default();
            let user_id = message
                .sender_staff_id
                .clone()
                .or_else(|| message.sender_id.clone())
                .unwrap_or_default();
            let user_name = message.sender_nick.clone().unwrap_or_default();
            let session = SessionWebhook {
                url,
                expires_at,
                robot_code,
                conversation_type,
                user_id,
                user_name,
            };
            if let Err(error) = save_session(&self.home, &self.group_id, &chat_id, &session) {
                tracing::warn!(%error, %chat_id, "failed to persist DingTalk session webhook");
            }
            self.sessions
                .lock()
                .expect("DingTalk session registry poisoned")
                .insert(chat_id.clone(), session);
        }
        if super::chet_route::is_stop_command(&text) {
            let sender_id = message
                .sender_staff_id
                .clone()
                .or_else(|| message.sender_id.clone())
                .unwrap_or_default();
            let (route, owner) =
                super::chet_route::chat_route(&self.home, &self.group_id, &chat_id);
            match super::chet_route::inbound_route(&super::chet_route::RouteContext {
                chat_type: super::chet_route::chat_type_from_dingtalk(
                    message.conversation_type.as_deref().unwrap_or_default(),
                ),
                route,
                owner_user_id: &owner,
                sender_id: &sender_id,
            }) {
                // A Group-routed chat keeps the command's existing meaning.
                super::chet_route::InboundRoute::Group => {}
                super::chet_route::InboundRoute::NotOwner => {
                    if super::chet_route::should_notify_not_owner(&self.group_id, &sender_id) {
                        let _ = self
                            .send_command_reply(&chat_id, super::chet_route::NOT_OWNER_NOTICE)
                            .await;
                    }
                    return (AckMessage::STATUS_OK, "not the Chet channel owner".into());
                }
                super::chet_route::InboundRoute::Chet => {
                    self.stop_chet(chat_id);
                    return (AckMessage::STATUS_OK, "stop accepted".into());
                }
            }
        }
        match inbound_decision(&self.home, &self.group_id, PLATFORM, &chat_id, &text).await {
            InboundDecision::Forward => {}
            InboundDecision::Reply(body) => {
                return match self.send_command_reply(&chat_id, &body).await {
                    Ok(()) => (AckMessage::STATUS_OK, "command reply sent".into()),
                    Err(error) => {
                        tracing::warn!(%error, %chat_id, "failed to send DingTalk command reply");
                        (AckMessage::STATUS_SYSTEM_EXCEPTION, error)
                    }
                };
            }
        }
        if !is_group_send_command(&text) {
            let sender_id = message
                .sender_staff_id
                .clone()
                .or_else(|| message.sender_id.clone())
                .unwrap_or_default();
            let (route, owner) =
                super::chet_route::chat_route(&self.home, &self.group_id, &chat_id);
            let decision = super::chet_route::inbound_route(&super::chet_route::RouteContext {
                chat_type: super::chet_route::chat_type_from_dingtalk(
                    message.conversation_type.as_deref().unwrap_or_default(),
                ),
                route,
                owner_user_id: &owner,
                sender_id: &sender_id,
            });
            match decision {
                super::chet_route::InboundRoute::Group => {}
                super::chet_route::InboundRoute::NotOwner => {
                    if super::chet_route::should_notify_not_owner(&self.group_id, &sender_id) {
                        let _ = self
                            .send_command_reply(&chat_id, super::chet_route::NOT_OWNER_NOTICE)
                            .await;
                    }
                    return (AckMessage::STATUS_OK, "not the Chet channel owner".into());
                }
                super::chet_route::InboundRoute::Chet => {
                    return self
                        .forward_to_chet(&message, &chat_id, &text, &sender_id)
                        .await;
                }
            }
        }
        let message_id = message.message_id.clone().unwrap_or_default();
        let attachments = self
            .attachments
            .materialize(&self.home, &self.group_id, &message)
            .await
            .stored;
        if text.is_empty() && attachments.is_empty() {
            return (AckMessage::STATUS_OK, "attachment download failed".into());
        }
        let sender = message
            .sender_staff_id
            .or(message.sender_id)
            .unwrap_or_else(|| "user".into());
        // Register processing feedback before dispatching the message. The daemon can produce an
        // outbound reply before `dispatch_inbound_with` returns; starting the reaction afterwards
        // lets the completion event win the race and leaves a stale Thinking reaction behind.
        self.reactions.start(&chat_id, &chat_id, &message_id).await;
        match dispatch_inbound_with(
            &self.daemon,
            &self.group_id,
            PLATFORM,
            &chat_id,
            &sender,
            &text,
            InboundMetadata {
                message_id: message_id.clone(),
                thread_id: String::new(),
                attachments,
            },
        )
        .await
        {
            Ok(source_event_id) => {
                self.reactions
                    .bind_message(&chat_id, &message_id, source_event_id);
                (AckMessage::STATUS_OK, "OK".into())
            }
            Err(error) => {
                self.reactions.fail_message(&chat_id, &message_id).await;
                (AckMessage::STATUS_SYSTEM_EXCEPTION, error)
            }
        }
    }
}

/// Return Chet's answers to the private chats this bridge received them from.
/// Each input's delivery is recorded once; one answer to several messages of
/// the same chat is sent there once. While Chet writes an answer, the chat
/// sees it in a streaming card; finalizing that card is the delivery.
fn spawn_chet_replies(
    daemon: DaemonClient,
    group_id: String,
    robot_code: String,
    chet: Option<crate::codex_voice::CodexVoiceSessions>,
    sender: DingTalkOutboundSender,
    card_streamer: DingTalkCardStreamer,
) -> JoinHandle<()> {
    let stops = chet.as_ref().map(|sessions| sessions.chet_im_stops());
    tokio::spawn(async move {
        let mut notices = crate::chet_im_notice::NoticeLimiter::default();
        let mut cards = ChetCards::default();
        let mut lifecycle: Option<
            tokio::sync::broadcast::Receiver<
                cccc_daemon::experimental_codex_voice::AnalystLifecycleEvent,
            >,
        > = None;
        let mut tick = tokio::time::interval(std::time::Duration::from_secs(2));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        tick.tick().await;
        loop {
            tokio::select! {
                _ = tick.tick() => {}
                next = next_lifecycle_event(&mut lifecycle) => {
                    match next {
                        Some(event) => {
                            let actions = cards.observe(&event, |id| {
                                stops
                                    .as_ref()
                                    .and_then(|stops| stops.submitted_input(id))
                                    .filter(|input| {
                                        input.platform == PLATFORM
                                            && input.group_id == group_id
                                            && input.robot_code == robot_code
                                    })
                            });
                            run_card_actions(actions, &mut cards, &card_streamer).await;
                        }
                        None => lifecycle = None,
                    }
                    continue;
                }
            }
            if let Some(sessions) = &chet {
                follow_chet(sessions, &mut cards, &mut lifecycle, &card_streamer).await;
            }
            let work =
                match daemon_call(&daemon, "chet_history_im_work", json!({"by":"user"})).await {
                    Ok(work) => work,
                    Err(error) => {
                        tracing::debug!(%error, "Chet IM work is unavailable");
                        continue;
                    }
                };
            if let Some(sessions) = &chet {
                send_not_ready_notices(
                    &sessions.chet_status().await,
                    &mut notices,
                    &work,
                    &group_id,
                    &robot_code,
                    &sender,
                )
                .await;
            }
            let mut sent: HashMap<(String, String), bool> = HashMap::new();
            for item in work["undelivered"].as_array().into_iter().flatten() {
                let Ok(input) =
                    serde_json::from_value::<cccc_contracts::chet::ImInput>(item["input"].clone())
                else {
                    continue;
                };
                if input.platform != PLATFORM
                    || input.group_id != group_id
                    || input.robot_code != robot_code
                {
                    continue;
                }
                // A `/stop` in progress reports this chat's outcomes itself.
                if stops
                    .as_ref()
                    .is_some_and(|stops| stops.is_quiet(&input.group_id, &input.chat_id))
                {
                    continue;
                }
                let outcome = &item["outcome"];
                let answer_key = (
                    outcome["result_id"]
                        .as_str()
                        .map(str::to_owned)
                        .unwrap_or_else(|| item["id"].as_str().unwrap_or_default().to_owned()),
                    input.chat_id.clone(),
                );
                let delivered = match sent.get(&answer_key) {
                    Some(delivered) => *delivered,
                    None => {
                        let text = super::chet_route::reply_text(outcome);
                        let card = item["id"]
                            .as_str()
                            .and_then(|id| uuid::Uuid::parse_str(id).ok())
                            .map_or(CardDelivery::Text, |id| cards.delivery(id, &input.chat_id));
                        let delivered = match card {
                            CardDelivery::Shown => true,
                            CardDelivery::Open { stream_id, chat_id }
                                if card_streamer
                                    .finish_chet_card(&stream_id, &chat_id, &text)
                                    .await =>
                            {
                                true
                            }
                            CardDelivery::Open { .. } | CardDelivery::Text => {
                                let target = super::dingtalk_outbound::chet_reply_target(&input);
                                sender
                                    .send_text(std::slice::from_ref(&target), &text)
                                    .await
                                    .contains(&input.chat_id)
                            }
                        };
                        sent.insert(answer_key, delivered);
                        delivered
                    }
                };
                let status = if delivered { "sent" } else { "failed" };
                let error = if delivered {
                    ""
                } else {
                    "DingTalk did not accept the message"
                };
                if let Err(error) = daemon_call(
                    &daemon,
                    "chet_history_im_delivery",
                    json!({"by":"user","input_id":item["id"],"status":status,"error":error}),
                )
                .await
                {
                    tracing::warn!(%error, "Could not record a Chet IM delivery");
                }
            }
        }
    })
}

/// The Group's Chet reply worker against a fake DingTalk OpenAPI, for end to
/// end tests of cards and text replies.
#[cfg(test)]
pub(crate) fn spawn_chet_replies_for_test(
    daemon: DaemonClient,
    group_id: &str,
    robot_code: &str,
    chet: crate::codex_voice::CodexVoiceSessions,
    home: HomeLayout,
    openapi_base: String,
) -> JoinHandle<()> {
    struct FixedToken;
    #[async_trait]
    impl super::dingtalk_outbound_media::AttachmentMedia for FixedToken {
        async fn upload(&self, _: &[u8], _: &str, _: &str, _: &str) -> Result<String, String> {
            Err("Chet replies carry no files".into())
        }

        async fn access_token(&self) -> Result<String, String> {
            Ok("test-token".into())
        }
    }
    spawn_chet_replies(
        daemon,
        group_id.into(),
        robot_code.into(),
        Some(chet),
        DingTalkOutboundSender::for_test(
            home,
            group_id,
            Arc::new(FixedToken),
            openapi_base.clone(),
            robot_code.into(),
        ),
        DingTalkCardStreamer::for_test(openapi_base, robot_code.into()),
    )
}

type LifecycleEvent = cccc_daemon::experimental_codex_voice::AnalystLifecycleEvent;

/// The next event of the followed Chet. `None` when its stream ended; a
/// receiver that fell behind skips what it missed, which only thins a card.
async fn next_lifecycle_event(
    lifecycle: &mut Option<tokio::sync::broadcast::Receiver<LifecycleEvent>>,
) -> Option<LifecycleEvent> {
    let Some(receiver) = lifecycle.as_mut() else {
        return std::future::pending().await;
    };
    loop {
        match receiver.recv().await {
            Ok(event) => return Some(event),
            Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
            Err(tokio::sync::broadcast::error::RecvError::Closed) => return None,
        }
    }
}

/// Follow whichever Chet runs now. A replaced Chet's unfinished cards are
/// abandoned; their answers go as text.
async fn follow_chet(
    sessions: &crate::codex_voice::CodexVoiceSessions,
    cards: &mut ChetCards,
    lifecycle: &mut Option<tokio::sync::broadcast::Receiver<LifecycleEvent>>,
    card_streamer: &DingTalkCardStreamer,
) {
    let Ok(current) = sessions.chet_generation_now() else {
        return;
    };
    if current.as_deref() != cards.generation() {
        *lifecycle = None;
        let actions = cards.follow(current.clone());
        run_card_actions(actions, cards, card_streamer).await;
    }
    if lifecycle.is_none()
        && current.is_some()
        && let Some((generation, receiver)) = sessions.subscribe_chet_lifecycle()
        && Some(generation) == current
    {
        *lifecycle = Some(receiver);
    }
}

async fn run_card_actions(
    actions: Vec<CardAction>,
    cards: &mut ChetCards,
    card_streamer: &DingTalkCardStreamer,
) {
    for action in actions {
        match action {
            CardAction::Open {
                stream_id,
                input,
                snapshot,
            } => {
                let target = super::dingtalk_outbound::chet_reply_target(&input);
                let accepted = card_streamer
                    .open_chet_card(&stream_id, &target, &snapshot)
                    .await;
                cards.opened(turn_of(&stream_id), accepted);
            }
            CardAction::Update {
                stream_id,
                chat_id,
                snapshot,
            } => {
                card_streamer
                    .update_chet_card(&stream_id, &chat_id, &snapshot)
                    .await;
            }
            CardAction::Finish {
                stream_id,
                chat_id,
                text,
            } => {
                let shown_all = card_streamer
                    .finish_chet_card(&stream_id, &chat_id, &text)
                    .await;
                cards.finished(turn_of(&stream_id), shown_all);
            }
            CardAction::Drop { stream_id, chat_id } => {
                card_streamer.drop_chet_card(&stream_id, &chat_id);
            }
        }
    }
}

/// While Chet cannot start, tell each of this bridge's chats with a waiting
/// input why, at most once per chat and problem an hour. The notice is not an
/// IM delivery: the input keeps waiting and is answered once Chet starts.
async fn send_not_ready_notices(
    status: &Value,
    notices: &mut crate::chet_im_notice::NoticeLimiter,
    work: &Value,
    group_id: &str,
    robot_code: &str,
    sender: &DingTalkOutboundSender,
) {
    let Some(code) = crate::chet_im_notice::start_problem_code(status) else {
        if !status.get("generation").is_none_or(Value::is_null) {
            notices.reset();
        }
        return;
    };
    let mut chats: Vec<cccc_contracts::chet::ImInput> = Vec::new();
    for item in work["waiting"].as_array().into_iter().flatten() {
        let Ok(input) =
            serde_json::from_value::<cccc_contracts::chet::ImInput>(item["input"].clone())
        else {
            continue;
        };
        if input.platform == PLATFORM
            && input.group_id == group_id
            && input.robot_code == robot_code
            && !chats.iter().any(|chat| chat.chat_id == input.chat_id)
        {
            chats.push(input);
        }
    }
    let text = crate::chet_im_notice::notice_text(&code);
    for input in chats {
        if !notices.should_send(group_id, &input.chat_id, &code, std::time::Instant::now()) {
            continue;
        }
        let target = super::dingtalk_outbound::chet_reply_target(&input);
        if !sender
            .send_text(std::slice::from_ref(&target), &text)
            .await
            .contains(&input.chat_id)
        {
            tracing::warn!(chat_id = %input.chat_id, "Could not send the Chet not-ready notice");
        }
    }
}

async fn daemon_call(daemon: &DaemonClient, op: &str, args: Value) -> Result<Value, String> {
    let response = daemon
        .call(&cccc_contracts::DaemonRequest {
            v: 1,
            op: op.into(),
            args: args.as_object().cloned().unwrap_or_default(),
        })
        .await
        .map_err(|error| error.to_string())?;
    if !response.ok {
        return Err(response
            .error
            .map(|error| error.code)
            .unwrap_or_else(|| "daemon_error".into()));
    }
    Ok(Value::Object(response.result))
}

/// `/send` in a Chet-routed private chat still reaches the Group.
fn is_group_send_command(text: &str) -> bool {
    let first = text.split_whitespace().next().unwrap_or_default();
    first.eq_ignore_ascii_case("/send") || first.to_ascii_lowercase().starts_with("/send@")
}

impl Handler {
    /// Record the message in Chet history before acknowledging DingTalk, so a
    /// failed write is redelivered rather than lost. The Web's Chet IM owner
    /// hands it to Chet; this Group's worker returns the answer.
    async fn forward_to_chet(
        &self,
        message: &ChatbotMessage,
        chat_id: &str,
        text: &str,
        sender_id: &str,
    ) -> (u16, String) {
        // Download before recording, so the input lists what Chet can read; a
        // redelivery keeps the first record whatever its own downloads gave.
        let downloads = if has_attachments(message) {
            self.attachments
                .materialize(&self.home, &self.group_id, message)
                .await
        } else {
            super::dingtalk_inbound::Materialized::default()
        };
        let input = cccc_contracts::chet::ImInput {
            platform: PLATFORM.into(),
            robot_code: message.robot_code.clone().unwrap_or_default(),
            chat_id: chat_id.to_owned(),
            message_id: message.message_id.clone().unwrap_or_default(),
            sender_id: sender_id.to_owned(),
            sender_name: message.sender_nick.clone().unwrap_or_default(),
            group_id: self.group_id.clone(),
            text: text.to_owned(),
            has_attachments: has_attachments(message),
            attachments: downloads
                .stored
                .iter()
                .filter_map(super::chet_route::im_attachment)
                .collect(),
            attachments_failed: u32::try_from(downloads.failed).unwrap_or(u32::MAX),
        };
        let request = cccc_contracts::DaemonRequest {
            v: 1,
            op: "chet_history_im_input".into(),
            args: serde_json::json!({"by":"user","input":input})
                .as_object()
                .expect("fixed object")
                .clone(),
        };
        match self.daemon.call(&request).await {
            Ok(response) if response.ok => (AckMessage::STATUS_OK, "OK".into()),
            Ok(response) => {
                let code = response.error.map(|error| error.code).unwrap_or_default();
                tracing::warn!(%code, %chat_id, "Chet refused a private DingTalk message");
                if code == "invalid_args" {
                    // Retrying cannot help a message Chet history will never accept.
                    (AckMessage::STATUS_OK, "not accepted by Chet".into())
                } else {
                    (AckMessage::STATUS_SYSTEM_EXCEPTION, code)
                }
            }
            Err(error) => (AckMessage::STATUS_SYSTEM_EXCEPTION, error.to_string()),
        }
    }

    /// Stop this Chet-routed chat's work in the background, so DingTalk is
    /// acknowledged at once, then send the one reply that says what stopped.
    fn stop_chet(&self, chat_id: String) {
        let handler = self.clone();
        tokio::spawn(async move {
            let reply = match &handler.chet {
                Some(sessions) => match crate::chet_im_stop::stop_chat(
                    &handler.daemon,
                    sessions,
                    &handler.group_id,
                    &chat_id,
                )
                .await
                {
                    Ok(summary) => summary.reply(),
                    Err(error) => {
                        tracing::warn!(%error, %chat_id, "Could not stop Chet for a private chat");
                        STOP_FAILED.to_owned()
                    }
                },
                None => STOP_FAILED.to_owned(),
            };
            if let Err(error) = handler.send_command_reply(&chat_id, &reply).await {
                tracing::warn!(%error, %chat_id, "Could not send the /stop reply");
            }
        });
    }

    async fn send_command_reply(&self, chat_id: &str, body: &str) -> Result<(), String> {
        let now = chrono::Utc::now().timestamp();
        let url = self
            .sessions
            .lock()
            .expect("DingTalk session registry poisoned")
            .get(chat_id)
            .filter(|session| session.expires_at > now)
            .map(|session| session.url.clone())
            .ok_or_else(|| "DingTalk session webhook is unavailable or expired".to_owned())?;
        let payload = json!({
            "msgtype":"markdown",
            "markdown":{"title":"CCCC","text":body}
        });
        post_webhook(&reqwest::Client::new(), &url, &payload).await
    }
}

#[derive(Clone)]
struct SessionWebhook {
    url: String,
    expires_at: i64,
    robot_code: String,
    conversation_type: String,
    user_id: String,
    user_name: String,
}

struct OutboundSender {
    outbound: DingTalkOutboundSender,
    cards: DingTalkCardStreamer,
    sessions: Arc<Mutex<HashMap<String, SessionWebhook>>>,
    reactions: DingTalkReactions,
}

async fn send_outbound(sender: &OutboundSender, authorized: Vec<AuthorizedChat>, event: Event) {
    let completes_processing = completes_processing(&event);
    let reply_to = processing_reply_to(&event).map(str::to_owned);
    let authorized: HashSet<String> = authorized
        .into_iter()
        .map(|target| target.chat_id)
        .collect();
    if event.kind == "chat.stream" {
        let targets = known_authorized_chats(&sender.sessions, &authorized);
        sender.cards.send(&targets, &event).await;
        return;
    }

    let body = outbound_text(&event, true);
    let attachments = event
        .data
        .get("attachments")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let stream_id = event
        .data
        .get("stream_id")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim();
    let streamed_targets = sender.cards.take_completed_targets(stream_id);
    if body.is_none() && attachments.is_empty() {
        return;
    }
    let targets = known_authorized_chats(&sender.sessions, &authorized);
    let attachment_report = sender
        .outbound
        .send_attachments(&targets, &attachments)
        .await;
    let mut text_delivered_targets = streamed_targets;
    let has_body = body.is_some();

    if let Some(body) = body {
        let payload = json!({
            "msgtype":"markdown",
            "markdown":{"title":"CCCC","text":body}
        });
        let http = reqwest::Client::new();
        for (chat_id, url) in live_webhooks(&sender.sessions, &authorized) {
            if text_delivered_targets.contains(&chat_id) {
                continue;
            }
            if !fits_message(&body, 4_096, Some(64)) {
                continue;
            }
            match post_webhook(&http, &url, &payload).await {
                Ok(()) => {
                    text_delivered_targets.insert(chat_id);
                }
                Err(error) => {
                    tracing::warn!(%error, %chat_id, "failed to send DingTalk IM webhook; falling back to OpenAPI");
                }
            }
        }
        let fallback_targets = pending_text_targets(targets, &text_delivered_targets);
        text_delivered_targets.extend(sender.outbound.send_text(&fallback_targets, &body).await);
    }
    if completes_processing {
        for chat_id in authorized {
            if delivery_succeeded(
                &chat_id,
                has_body,
                &text_delivered_targets,
                !attachments.is_empty(),
                &attachment_report,
            ) {
                sender
                    .reactions
                    .complete(&chat_id, reply_to.as_deref())
                    .await;
            } else {
                sender.reactions.fail(&chat_id, reply_to.as_deref()).await;
            }
        }
    }
}

fn delivery_succeeded(
    chat_id: &str,
    has_body: bool,
    text_delivered: &HashSet<String>,
    has_attachments: bool,
    attachments: &super::dingtalk_outbound_report::AttachmentDeliveryReport,
) -> bool {
    (!has_body || text_delivered.contains(chat_id))
        && (!has_attachments
            || (attachments.delivered_chat_ids.contains(chat_id)
                && !attachments.failed_chat_ids.contains(chat_id)))
}

async fn post_webhook(http: &reqwest::Client, url: &str, payload: &Value) -> Result<(), String> {
    let response = http
        .post(url)
        .json(payload)
        .send()
        .await
        .map_err(|error| error.to_string())?;
    let status = response.status();
    let value: Value = response.json().await.map_err(|error| error.to_string())?;
    if status.is_success() && value.get("errcode").and_then(Value::as_i64).unwrap_or(0) == 0 {
        Ok(())
    } else {
        Err(value
            .get("errmsg")
            .and_then(Value::as_str)
            .unwrap_or("DingTalk webhook rejected message")
            .to_owned())
    }
}

fn live_webhooks(
    sessions: &Mutex<HashMap<String, SessionWebhook>>,
    authorized: &HashSet<String>,
) -> Vec<(String, String)> {
    let now = chrono::Utc::now().timestamp();
    let sessions = sessions.lock().expect("DingTalk session registry poisoned");
    sessions
        .iter()
        .filter(|(chat_id, session)| authorized.contains(*chat_id) && session.expires_at > now)
        .map(|(chat_id, session)| (chat_id.clone(), session.url.clone()))
        .collect()
}

fn known_authorized_chats(
    sessions: &Mutex<HashMap<String, SessionWebhook>>,
    authorized: &HashSet<String>,
) -> Vec<DingTalkTarget> {
    sessions
        .lock()
        .expect("DingTalk session registry poisoned")
        .iter()
        .filter(|(chat_id, _)| authorized.contains(*chat_id))
        .map(|(chat_id, session)| DingTalkTarget {
            chat_id: chat_id.clone(),
            robot_code: session.robot_code.clone(),
            conversation_type: session.conversation_type.clone(),
            user_id: session.user_id.clone(),
        })
        .collect()
}

fn pending_text_targets(
    targets: Vec<DingTalkTarget>,
    delivered: &HashSet<String>,
) -> Vec<DingTalkTarget> {
    targets
        .into_iter()
        .filter(|target| !delivered.contains(&target.chat_id))
        .collect()
}

/// What the last message of each chat told about it: its conversation type,
/// and for a private chat the one person in it.
pub(super) struct ChatMeta {
    pub(super) conversation_type: String,
    pub(super) user_id: String,
    pub(super) user_name: String,
}

pub(super) fn chat_meta(home: &HomeLayout, group_id: &str) -> HashMap<String, ChatMeta> {
    load_sessions(home, group_id)
        .into_iter()
        .map(|(chat_id, session)| {
            (
                chat_id,
                ChatMeta {
                    conversation_type: session.conversation_type,
                    user_id: session.user_id,
                    user_name: session.user_name,
                },
            )
        })
        .collect()
}

fn load_sessions(home: &HomeLayout, group_id: &str) -> HashMap<String, SessionWebhook> {
    let path = home
        .groups_dir()
        .join(group_id)
        .join("state/im_dingtalk_sessions.json");
    let Ok(raw) = std::fs::read_to_string(path) else {
        return HashMap::new();
    };
    let Ok(value) = serde_json::from_str::<Value>(&raw) else {
        return HashMap::new();
    };
    value
        .get("conversations")
        .and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter_map(|(chat_id, entry)| {
            Some((
                chat_id.clone(),
                SessionWebhook {
                    url: entry.get("session_webhook")?.as_str()?.to_owned(),
                    expires_at: entry.get("session_webhook_expires_at")?.as_i64().or_else(
                        || {
                            entry
                                .get("session_webhook_expires_at")?
                                .as_f64()
                                .map(|value| value as i64)
                        },
                    )?,
                    robot_code: entry
                        .get("robot_code")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    conversation_type: entry
                        .get("conversation_type")
                        .and_then(Value::as_str)
                        .filter(|value| !value.trim().is_empty())
                        .map(str::to_owned)
                        .or_else(|| match entry.get("chat_type").and_then(Value::as_str) {
                            Some("p2p") => Some("1".to_owned()),
                            Some("group") => Some("2".to_owned()),
                            _ => None,
                        })
                        .unwrap_or_default(),
                    user_id: entry
                        .get("user_id")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                    user_name: entry
                        .get("user_name")
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_owned(),
                },
            ))
        })
        .collect()
}

fn save_session(
    home: &HomeLayout,
    group_id: &str,
    chat_id: &str,
    session: &SessionWebhook,
) -> Result<(), String> {
    let path = home
        .groups_dir()
        .join(group_id)
        .join("state/im_dingtalk_sessions.json");
    let mut value = std::fs::read_to_string(&path)
        .ok()
        .and_then(|raw| serde_json::from_str::<Value>(&raw).ok())
        .unwrap_or_else(|| json!({"conversations":{}}));
    if !value["conversations"].is_object() {
        value["conversations"] = json!({});
    }
    let mut entry = json!({
        "session_webhook":session.url,
        "session_webhook_expires_at":session.expires_at,
    });
    if !session.robot_code.is_empty() {
        entry["robot_code"] = json!(session.robot_code);
    }
    if !session.conversation_type.is_empty() {
        entry["conversation_type"] = json!(session.conversation_type);
    }
    if !session.user_id.is_empty() {
        entry["user_id"] = json!(session.user_id);
    }
    if !session.user_name.is_empty() {
        entry["user_name"] = json!(session.user_name);
    }
    value["conversations"][chat_id] = entry;
    cccc_core::fs::write_json(&path, &value).map_err(|error| error.to_string())
}

fn normalize_epoch_seconds(value: i64) -> i64 {
    if value > 10_000_000_000 {
        value / 1000
    } else {
        value
    }
}

#[cfg(test)]
#[path = "dingtalk_notice_tests.rs"]
mod notice_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn epoch_milliseconds_are_normalized() {
        assert_eq!(normalize_epoch_seconds(1_800_000_000_000), 1_800_000_000);
        assert_eq!(normalize_epoch_seconds(1_800_000_000), 1_800_000_000);
    }

    #[test]
    fn mixed_delivery_requires_both_text_and_all_attachments() {
        let chat_id = "chat-1";
        let text_delivered = HashSet::from([chat_id.to_owned()]);
        let mut attachments =
            super::super::dingtalk_outbound_report::AttachmentDeliveryReport::default();
        attachments.delivered_chat_ids.insert(chat_id.to_owned());
        assert!(delivery_succeeded(
            chat_id,
            true,
            &text_delivered,
            true,
            &attachments
        ));

        attachments.failed_chat_ids.insert(chat_id.to_owned());
        assert!(!delivery_succeeded(
            chat_id,
            true,
            &text_delivered,
            true,
            &attachments
        ));
        assert!(!delivery_succeeded(
            chat_id,
            true,
            &HashSet::new(),
            true,
            &attachments
        ));
    }

    #[test]
    fn session_webhook_is_persisted_before_authorization() {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        let store = cccc_core::GroupStore::new(home.clone()).expect("store");
        let group = store.create("dingtalk", "").expect("group");
        let session = SessionWebhook {
            url: "https://example.test/hook".into(),
            expires_at: 1_800_000_000,
            robot_code: "callback-robot".into(),
            conversation_type: "1".into(),
            user_id: "staff-1".into(),
            user_name: "Staff One".into(),
        };
        save_session(&home, &group.group_id, "chat-1", &session).expect("save");
        let sessions = load_sessions(&home, &group.group_id);
        assert_eq!(sessions["chat-1"].url, "https://example.test/hook");
        assert_eq!(sessions["chat-1"].robot_code, "callback-robot");
        assert_eq!(sessions["chat-1"].conversation_type, "1");
        assert_eq!(sessions["chat-1"].user_id, "staff-1");
        assert_eq!(sessions["chat-1"].user_name, "Staff One");
    }

    #[test]
    fn outbound_delivery_falls_back_for_expired_authorized_sessions() {
        let future = chrono::Utc::now().timestamp() + 60;
        let past = chrono::Utc::now().timestamp() - 60;
        let sessions = Mutex::new(HashMap::from([
            (
                "allowed".to_owned(),
                SessionWebhook {
                    url: "https://example.test/allowed".into(),
                    expires_at: future,
                    robot_code: "allowed-robot".into(),
                    conversation_type: "2".into(),
                    user_id: String::new(),
                    user_name: String::new(),
                },
            ),
            (
                "unauthorized".to_owned(),
                SessionWebhook {
                    url: "https://example.test/unauthorized".into(),
                    expires_at: future,
                    robot_code: "unauthorized-robot".into(),
                    conversation_type: "2".into(),
                    user_id: String::new(),
                    user_name: String::new(),
                },
            ),
            (
                "expired".to_owned(),
                SessionWebhook {
                    url: "https://example.test/expired".into(),
                    expires_at: past,
                    robot_code: "expired-robot".into(),
                    conversation_type: "2".into(),
                    user_id: String::new(),
                    user_name: String::new(),
                },
            ),
        ]));
        let urls = live_webhooks(
            &sessions,
            &HashSet::from(["allowed".to_owned(), "expired".to_owned()]),
        );
        assert_eq!(
            urls,
            vec![(
                "allowed".to_owned(),
                "https://example.test/allowed".to_owned()
            )]
        );
        let mut targets = known_authorized_chats(
            &sessions,
            &HashSet::from(["allowed".to_owned(), "expired".to_owned()]),
        );
        targets.sort_by(|left, right| left.chat_id.cmp(&right.chat_id));
        assert_eq!(
            targets,
            vec![
                DingTalkTarget {
                    chat_id: "allowed".into(),
                    robot_code: "allowed-robot".into(),
                    conversation_type: "2".into(),
                    user_id: String::new(),
                },
                DingTalkTarget {
                    chat_id: "expired".into(),
                    robot_code: "expired-robot".into(),
                    conversation_type: "2".into(),
                    user_id: String::new(),
                },
            ]
        );
        let webhook_delivered = urls
            .into_iter()
            .map(|(chat_id, _)| chat_id)
            .collect::<HashSet<_>>();
        let mut card_or_webhook_delivered = webhook_delivered.clone();
        card_or_webhook_delivered.insert("expired".into());
        assert!(pending_text_targets(targets.clone(), &card_or_webhook_delivered).is_empty());
        assert_eq!(
            pending_text_targets(targets, &webhook_delivered),
            vec![DingTalkTarget {
                chat_id: "expired".into(),
                robot_code: "expired-robot".into(),
                conversation_type: "2".into(),
                user_id: String::new(),
            }]
        );
    }

    #[test]
    fn fallback_auto_notices_forward_to_dingtalk_as_cccc() {
        use super::super::{RelayMode, delivery_targets, event_visible_to_im};
        use cccc_core::fallback_auto::build_user_notice_event;

        let authorized = vec![
            AuthorizedChat {
                chat_id: "chat-all".into(),
                thread_id: String::new(),
                verbose: false,
                relay: RelayMode::All,
            },
            AuthorizedChat {
                chat_id: "chat-mentions".into(),
                thread_id: String::new(),
                verbose: false,
                relay: RelayMode::Mentions,
            },
            AuthorizedChat {
                chat_id: "chat-user-only".into(),
                thread_id: String::new(),
                verbose: false,
                relay: RelayMode::ToUserOnly,
            },
        ];

        let cases = [
            (
                "switched",
                "Claude 额度用完了，dev 已换成 AGY 继续。预计 15:40 恢复。",
                json!({"kind": "fallback_auto_switched", "actor_id": "dev"}),
            ),
            (
                "recovered",
                "Claude 额度已恢复，可以随时将 dev 切回主配置。",
                json!({"kind": "fallback_primary_recovered", "actor_id": "dev"}),
            ),
            (
                "failed",
                "Claude 额度用完了，但 dev 自动切到备用配置失败：fallback profile not found。",
                json!({"kind": "fallback_auto_switch_failed", "actor_id": "dev"}),
            ),
            (
                "ambiguous",
                "Claude 遇到限流报错，但目前无法确认是否已用完额度，dev 未自动切换。如果已停在报错上，可以手动切换到备用配置。",
                json!({"kind": "fallback_ambiguous_rate_limit", "actor_id": "dev"}),
            ),
            (
                "waiting_confirmation",
                "dev 已切到 AGY，但仍在等待确认（如工作目录信任提示），请前往终端确认后继续。",
                json!({"kind": "fallback_waiting_confirmation", "actor_id": "dev"}),
            ),
        ];

        for (kind, text, meta) in cases {
            let event = build_user_notice_event("g_dingtalk", format!("ev-{kind}"), text, meta);
            assert!(
                is_outbound_or_stream(&event),
                "kind={kind} must pass DingTalk outbound predicate"
            );
            assert!(
                event_visible_to_im(&event),
                "kind={kind} must be visible to IM bridges"
            );
            let targets = delivery_targets(authorized.clone(), &event);
            assert_eq!(
                targets.len(),
                3,
                "kind={kind} must forward under All, Mentions, and ToUserOnly relay modes"
            );
            let rendered = outbound_text(&event, true).expect("rendered DingTalk markdown");
            assert!(
                rendered.starts_with("**CCCC**\n\n"),
                "kind={kind} must display sender as CCCC, got: {rendered}"
            );
            assert!(
                !rendered.starts_with("**system**"),
                "kind={kind} must not display sender as system"
            );
            assert!(rendered.contains(text));
        }
    }
}
