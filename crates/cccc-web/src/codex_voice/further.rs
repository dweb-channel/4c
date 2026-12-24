//! One manager for each of the user's further Chets. The first Chet's manager keeps them,
//! so a Web restart, update or shutdown that prepares it prepares every Chet.
use super::restart::VoiceGateError;
use super::*;
use crate::api::ApiError;
use anyhow::Result;
use std::collections::BTreeMap;

pub(super) type Further = Arc<StdMutex<BTreeMap<String, Arc<CodexVoiceSessions>>>>;

impl CodexVoiceSessions {
    fn further_chets(&self) -> Vec<Arc<CodexVoiceSessions>> {
        self.further
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .values()
            .cloned()
            .collect()
    }

    /// The manager of the Chet that `home` is scoped to.
    pub(crate) async fn further(
        &self,
        home: &HomeLayout,
    ) -> Result<Arc<CodexVoiceSessions>, VoiceGateError> {
        let id = home.chet().ok_or(VoiceGateError::Restarting)?;
        let (sessions, added) = {
            let mut further = self
                .further
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            // Checked under the lock: closing first and then listing misses none.
            if self.ensure_open().is_err() {
                return Err(VoiceGateError::Restarting);
            }
            match further.get(id) {
                Some(sessions) => (Arc::clone(sessions), false),
                None => {
                    // Also under the lock: deleting takes a Chet off the list before it
                    // drops the manager here, so a late request cannot bring one back.
                    if cccc_core::chets::get(home, id).is_err() {
                        return Err(VoiceGateError::ChetGone);
                    }
                    let sessions =
                        Arc::new(Self::with_process_recovery(self.process_recovery.clone()));
                    sessions.daemon_owned.store(true, Ordering::Release);
                    further.insert(id.to_owned(), Arc::clone(&sessions));
                    (sessions, true)
                }
            }
        };
        if added {
            sessions.attach_held_chet(home).await;
        }
        Ok(sessions)
    }

    /// Reconnect to every further Chet that kept running without this Web.
    pub(crate) async fn attach_further_chets(&self, home: &HomeLayout) {
        let chets = match cccc_core::chets::list(home) {
            Ok(chets) => chets,
            Err(error) => {
                tracing::warn!(%error, "the list of Chets could not be read");
                return;
            }
        };
        for chet in chets {
            let _ = self.further(&home.for_chet(&chet.id)).await;
        }
    }

    /// Stop a further Chet and take it off the list. Its folder and conversation stay.
    pub(crate) async fn remove_further(&self, home: &HomeLayout) -> Result<(), ApiError> {
        let sessions = self
            .further(home)
            .await
            .map_err(VoiceGateError::into_api_error)?;
        let id = home.chet().unwrap_or_default().to_owned();
        let removed = id.clone();
        sessions
            .stop_chet_then(home, move |home| {
                // Its secrets go first: a failure leaves it on the list to try again.
                cccc_daemon::experimental_codex_voice::remove_claude_chet_settings(home)
                    .and_then(|()| cccc_core::chets::remove(home, &removed))
                    .map_err(|error| {
                        tracing::warn!(%error, "a Chet could not be removed");
                        ApiError::unavailable(
                            "chet_remove_failed",
                            "The Chet could not be deleted.",
                        )
                    })
            })
            .await?;
        self.further
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&id);
        Ok(())
    }

    pub(super) async fn prepare_further_restart(&self) -> Result<(), VoiceGateError> {
        for sessions in self.further_chets() {
            // Each further Chet keeps none of its own, so this does not recurse further.
            if let Err(error) = Box::pin(sessions.prepare_web_restart()).await {
                self.cancel_further_restart();
                return Err(error);
            }
        }
        Ok(())
    }

    pub(super) fn cancel_further_restart(&self) {
        for sessions in self.further_chets() {
            sessions.cancel_prepared_restart();
        }
    }

    pub(super) async fn shutdown_further(&self) -> Result<()> {
        let mut result = Ok(());
        for sessions in self.further_chets() {
            if let Err(error) = Box::pin(sessions.shutdown()).await {
                result = Err(error);
            }
        }
        result
    }
}
