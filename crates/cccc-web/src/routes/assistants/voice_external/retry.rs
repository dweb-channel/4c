//! A provider that is briefly out of capacity, or a dropped provider socket,
//! should not end the user's recording. The session opens a new provider task
//! and replays the audio the old task had not finalized.
use super::{AsrError, Provider, config::Config, connection};
use std::time::Duration;

/// The provider accepted the credentials but has no capacity right now.
pub(super) const PROVIDER_BUSY: &str = "external_asr_provider_busy";
/// New provider tasks one recording may open after failures.
pub(super) const SESSION_RECONNECTS: u32 = 5;

#[cfg(not(test))]
const BACKOFF: [Duration; 3] = [
    Duration::from_millis(500),
    Duration::from_millis(1500),
    Duration::from_millis(3000),
];
#[cfg(test)]
const BACKOFF: [Duration; 3] = [Duration::from_millis(1); 3];

/// Failures that a new provider task can clear. Credentials, quota, balance,
/// protocol and local errors stay final.
pub(super) fn transient(error: &AsrError) -> bool {
    matches!(
        error.code,
        PROVIDER_BUSY
            | "external_asr_rate_limited"
            | "external_asr_connection_failed"
            | "external_asr_disconnected"
            | "external_asr_ended"
            | "external_asr_start_timeout"
    )
}

pub(super) struct Reconnect {
    pub provider: Provider,
    pub config: Config,
    pub endpoint: String,
    pub used: u32,
}

impl Reconnect {
    pub fn new(provider: Provider, config: Config) -> Self {
        let endpoint = config.endpoint(provider);
        Self {
            provider,
            config,
            endpoint,
            used: 0,
        }
    }

    pub async fn connect(&self, language: &str) -> Result<connection::Opened, AsrError> {
        connection::connect_at(self.provider, self.config.clone(), language, &self.endpoint).await
    }

    /// Opens a new task after a short backoff, a few times, for transient failures only.
    pub async fn open(&self, language: &str) -> Result<connection::Opened, AsrError> {
        let mut last = None;
        for delay in BACKOFF {
            tokio::time::sleep(delay).await;
            match self.connect(language).await {
                Ok(opened) => return Ok(opened),
                Err(error) if transient(&error) => last = Some(error),
                Err(error) => return Err(error),
            }
        }
        Err(last.expect("at least one attempt"))
    }
}
