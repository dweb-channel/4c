//! The short notice a Chet-routed private chat receives while its message
//! waits because Chet cannot start. It is not an IM delivery: the message
//! keeps waiting and is answered once Chet starts.

use std::collections::HashMap;
use std::time::{Duration, Instant};

/// A chat hears about the same problem at most once in this period.
pub(crate) const NOTICE_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// The chat-facing text for a Chet `start_problem` code. Unknown codes get
/// the generic start failure.
pub(crate) fn notice_text(code: &str) -> String {
    let signed_out = |name: &str| {
        format!("Chet 暂未就绪：{name} 尚未登录，请在电脑端完成登录后重试，消息已保留。")
    };
    match code {
        "claude_workspace_untrusted" => {
            "Chet 暂未就绪：需要在电脑上的 CCCC → Chet 面板里同意 Claude 的信任提示，消息已保留。"
                .into()
        }
        "hermes_setup_required" => {
            "Chet 暂未就绪：Hermes 尚未完成初始化配置，请在电脑端打开 CCCC → Chet 设置完成配置，消息已保留。"
                .into()
        }
        "antigravity_login_required" => signed_out("Antigravity"),
        "qoder_login_required" => signed_out("Qoder"),
        "copilot_login_required" => signed_out("GitHub Copilot"),
        "kimi_login_required" => signed_out("Kimi Code"),
        "kiro_login_required" => signed_out("Kiro"),
        "grok_login_required" => signed_out("Grok"),
        "vibe_credentials_required" => {
            "Chet 暂未就绪：Mistral Vibe 尚未配置凭据，请在电脑端配置完成后重试，消息已保留。".into()
        }
        "droid_login_required" => {
            "Chet 暂未就绪：Droid 尚未完成认证配置，请在电脑端完成配置后重试，消息已保留。".into()
        }
        "start_timeout" => {
            "Chet 启动超时，暂无法回复；请稍后在电脑端检查 Chet 的 Runtime 状态，消息已保留。".into()
        }
        cccc_contracts::RetiredRuntime::CODE => {
            "Chet 暂未就绪：当前配置的 Runtime 已停用，请在电脑端打开 CCCC → Chet 设置更换 Runtime，消息已保留。"
                .into()
        }
        _ => "Chet 启动失败，暂无法回复；请在电脑端打开 CCCC 查看 Chet 状态并处理，消息已保留。".into(),
    }
}

/// Which notices were sent, kept in memory: a Web restart may send one more.
#[derive(Default)]
pub(crate) struct NoticeLimiter {
    sent: HashMap<(String, String, String), Instant>,
}

impl NoticeLimiter {
    /// Whether this chat should be told about `code` now; records it if so.
    pub(crate) fn should_send(
        &mut self,
        bridge_group_id: &str,
        chat_id: &str,
        code: &str,
        now: Instant,
    ) -> bool {
        let key = (
            bridge_group_id.to_owned(),
            chat_id.to_owned(),
            code.to_owned(),
        );
        if self
            .sent
            .get(&key)
            .is_some_and(|at| now.saturating_duration_since(*at) < NOTICE_INTERVAL)
        {
            return false;
        }
        self.sent.insert(key, now);
        true
    }

    /// Chet started: a later failure is news again.
    pub(crate) fn reset(&mut self) {
        self.sent.clear();
    }
}

/// The current start problem's code from Chet's status, if Chet cannot start.
/// A running Chet (a generation) has none, whatever is stored.
pub(crate) fn start_problem_code(status: &serde_json::Value) -> Option<String> {
    if !status
        .get("generation")
        .is_none_or(serde_json::Value::is_null)
    {
        return None;
    }
    status
        .get("start_problem")?
        .get("code")?
        .as_str()
        .filter(|code| !code.is_empty())
        .map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_same_problem_is_sent_once_an_hour_per_chat() {
        let mut limiter = NoticeLimiter::default();
        let start = Instant::now();
        assert!(limiter.should_send("g", "chat", "start_timeout", start));
        assert!(!limiter.should_send(
            "g",
            "chat",
            "start_timeout",
            start + Duration::from_secs(60)
        ));
        // Another chat, or another bridge, hears about it separately.
        assert!(limiter.should_send("g", "other", "start_timeout", start));
        assert!(limiter.should_send("g2", "chat", "start_timeout", start));
        assert!(limiter.should_send("g", "chat", "start_timeout", start + NOTICE_INTERVAL));
    }

    #[test]
    fn a_different_problem_is_sent_and_a_start_resets_the_limit() {
        let mut limiter = NoticeLimiter::default();
        let start = Instant::now();
        assert!(limiter.should_send("g", "chat", "start_timeout", start));
        assert!(limiter.should_send("g", "chat", "claude_workspace_untrusted", start));
        assert!(!limiter.should_send("g", "chat", "claude_workspace_untrusted", start));
        limiter.reset();
        assert!(limiter.should_send("g", "chat", "claude_workspace_untrusted", start));
    }

    #[test]
    fn every_known_code_has_its_own_wording() {
        assert!(notice_text("claude_workspace_untrusted").contains("Chet 面板"));
        assert!(notice_text("hermes_setup_required").contains("Hermes"));
        assert!(notice_text("copilot_login_required").contains("GitHub Copilot 尚未登录"));
        assert!(notice_text("kimi_login_required").contains("Kimi Code"));
        assert!(notice_text("vibe_credentials_required").contains("Mistral Vibe"));
        assert!(notice_text("droid_login_required").contains("Droid"));
        assert!(notice_text("start_timeout").contains("启动超时"));
        assert!(notice_text(cccc_contracts::RetiredRuntime::CODE).contains("已停用"));
        assert_eq!(notice_text("start_failed"), notice_text("something_new"));
        assert!(notice_text("start_failed").contains("启动失败"));
        for code in [
            "antigravity_login_required",
            "start_failed",
            "start_timeout",
        ] {
            assert!(notice_text(code).ends_with("消息已保留。"), "{code}");
        }
    }

    #[test]
    fn only_a_stopped_chet_has_a_start_problem() {
        let problem = json!({"generation": null, "start_problem": {"code": "start_timeout"}});
        assert_eq!(
            start_problem_code(&problem).as_deref(),
            Some("start_timeout")
        );
        let running = json!({"generation": "g1", "start_problem": {"code": "start_timeout"}});
        assert_eq!(start_problem_code(&running), None);
        assert_eq!(
            start_problem_code(&json!({"generation": null, "start_problem": null})),
            None
        );
    }
}
