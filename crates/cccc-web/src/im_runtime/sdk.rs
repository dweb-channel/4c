//! The channels built on a platform SDK. `sdk_disabled.rs` replaces this module
//! when the `im-channels` feature is off.
use super::*;

pub(crate) mod dingtalk;
mod dingtalk_inbound;
mod dingtalk_outbound;
mod dingtalk_outbound_attachment;
mod dingtalk_outbound_media;
mod dingtalk_outbound_report;
mod dingtalk_streaming;
mod discord;
mod discord_dedup;
mod discord_gateway_proxy;
mod discord_inbound;
mod discord_outbound;
mod discord_reactions;
mod feishu;
mod feishu_inbound;
mod feishu_outbound;
mod reactions;
mod telegram;
mod telegram_inbound;
mod telegram_outbound;
mod weixin;
mod weixin_authorization;
mod weixin_context_tokens;
mod weixin_inbound;
mod weixin_login;
mod weixin_outbound;

#[derive(Default)]
pub(super) struct SdkState {
    pub(super) weixin_logins: weixin_login::LoginRegistry,
    discord_deduper: Arc<discord_dedup::DiscordMessageDeduper>,
}

pub(super) async fn start(
    registry: &ImWorkerRegistry,
    platform: &str,
    home: HomeLayout,
    client: DaemonClient,
    group_id: &str,
    config: &Map<String, Value>,
) -> Result<(Vec<JoinHandle<()>>, Stopper), String> {
    let ledger_events = registry.ledger_events.clone();
    match platform {
        "telegram" => telegram::start(home, client, group_id, config, ledger_events).await,
        "discord" => {
            let deduper = Arc::clone(&registry.sdk.discord_deduper);
            discord::start(home, client, group_id, config, ledger_events, deduper).await
        }
        "feishu" => feishu::start(home, client, group_id, config, ledger_events)
            .await
            .map(|tasks| (tasks, no_op_stopper())),
        "weixin" => {
            let (tasks, sdk) = weixin::start(home, client, group_id, ledger_events).await?;
            Ok((tasks, Arc::new(move || sdk.shutdown())))
        }
        "dingtalk" => {
            let chet = registry.chet.get().cloned();
            dingtalk::start(home, client, group_id, config, ledger_events, chet)
                .await
                .map(|tasks| (tasks, no_op_stopper()))
        }
        _ => Err(format!("Unsupported IM platform {platform}")),
    }
}

/// Revoke what the stored Weixin login was authorized for, then drop the login.
pub(super) fn forget_weixin_login(home: &HomeLayout, group_id: &str) -> Result<(), String> {
    if let Some(user_id) = weixin_login::stored_user_id(home, group_id) {
        weixin_authorization::revoke_login_authorization(home, group_id, &user_id)
            .map_err(|error| format!("failed to revoke Weixin login authorization: {error}"))?;
    }
    weixin_login::remove_credentials(home, group_id)
        .map_err(|error| format!("failed to remove Weixin credentials: {error}"))
}
