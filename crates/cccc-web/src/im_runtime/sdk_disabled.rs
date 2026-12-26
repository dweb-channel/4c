//! Stands in for `sdk.rs` in a build without the `im-channels` feature. Every
//! request for one of its channels gets one clear error.
use super::*;

const DISABLED: &str = "feature_disabled: this build of CCCC has no Telegram, Discord, Feishu, DingTalk or Weixin support";

#[derive(Default)]
pub(super) struct SdkState {
    pub(super) weixin_logins: LoginRegistry,
}

pub(super) async fn start(
    _: &ImWorkerRegistry,
    _: &str,
    _: HomeLayout,
    _: DaemonClient,
    _: &str,
    _: &Map<String, Value>,
) -> Result<(Vec<JoinHandle<()>>, Stopper), String> {
    Err(DISABLED.into())
}

pub(super) fn forget_weixin_login(_: &HomeLayout, _: &str) -> Result<(), String> {
    Err(DISABLED.into())
}

#[derive(Default)]
pub(super) struct LoginRegistry;

impl LoginRegistry {
    pub(super) async fn start(&self, _: &HomeLayout, _: &str) -> Result<Value, String> {
        Err(DISABLED.into())
    }

    pub(super) async fn status(&self, _: &HomeLayout, _: &str) -> Result<Value, String> {
        Err(DISABLED.into())
    }

    pub(super) async fn verify(&self, _: &HomeLayout, _: &str, _: &str) -> Result<Value, String> {
        Err(DISABLED.into())
    }

    pub(super) fn clear(&self, _: &str) -> bool {
        false
    }

    pub(super) fn clear_all(&self) {}

    pub(super) fn group_ids(&self) -> Vec<String> {
        Vec::new()
    }
}
