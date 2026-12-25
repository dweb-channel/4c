//! One background task per Host keeps the cache current while the app is open.

use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Deserialize;
use tokio::time::{Instant, sleep, sleep_until};

use crate::client::Live;
use crate::{ClientCore, ClientError, CoreEvent};

const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(60);
/// A connection that lasted this long was a good one; retry quickly again.
const STABLE: Duration = Duration::from_secs(30);
/// Busy Groups send many events; one refresh covers a burst.
const SETTLE: Duration = Duration::from_millis(750);
/// Some changes, such as a permission closing, do not always send an event.
const IDLE_REFRESH: Duration = Duration::from_secs(60);

/// What the global stream says about an event. It never carries content.
#[derive(Deserialize)]
struct Notice {
    kind: String,
    group_id: String,
}

#[cfg_attr(feature = "mobile", uniffi::export(async_runtime = "tokio"))]
impl ClientCore {
    /// Follows every Host until `stop`. Call it when the app comes to the front.
    pub async fn start(self: Arc<Self>) -> Result<(), ClientError> {
        self.live().running = true;
        for host in self.store.hosts()? {
            if !host.revoked {
                self.resume_host(&host.host_id);
            }
        }
        Ok(())
    }

    /// Disconnects from every Host. Waiting actions stay stored.
    pub fn stop(&self) {
        let mut live = self.live();
        live.running = false;
        for (_, task) in live.tasks.drain() {
            task.abort();
        }
    }
}

impl ClientCore {
    /// Follows one Host if the app is live and does not already do so.
    pub(crate) fn resume_host(self: &Arc<Self>, host_id: &str) {
        let mut live = self.live();
        let following = live
            .tasks
            .get(host_id)
            .is_some_and(|task| !task.is_finished());
        if !live.running || following {
            return;
        }
        let task = tokio::spawn(self.clone().follow(host_id.to_owned()));
        live.tasks.insert(host_id.to_owned(), task.abort_handle());
    }

    pub(crate) fn stop_host(&self, host_id: &str) {
        if let Some(task) = self.live().tasks.remove(host_id) {
            task.abort();
        }
    }

    async fn follow(self: Arc<Self>, host_id: String) {
        let mut retry = FIRST_RETRY;
        loop {
            let started = Instant::now();
            match self.follow_once(&host_id).await {
                Err(ClientError::Revoked | ClientError::NotPaired) => return,
                Err(error) => tracing::debug!(%error, "Host connection ended"),
                Ok(never) => match never {},
            }
            if started.elapsed() > STABLE {
                retry = FIRST_RETRY;
            }
            sleep(jittered(retry)).await;
            retry = (retry * 2).min(LAST_RETRY);
        }
    }

    async fn follow_once(&self, host_id: &str) -> Result<std::convert::Infallible, ClientError> {
        let (host, api) = self.connect(host_id)?;
        // The stream does not replay. Opening it before the refresh leaves no
        // gap; refreshing even when it fails covers proxies that block streams.
        let stream = api.events().await;
        self.sync_host(host_id).await?;
        let mut stream = self.settle(&host, stream)?;
        let mut refresh_at = Instant::now() + IDLE_REFRESH;
        loop {
            tokio::select! {
                frames = stream.next() => {
                    for frame in self.settle(&host, frames)? {
                        refresh_at = refresh_at.min(Instant::now() + SETTLE);
                        if frame.event == "event"
                            && let Ok(notice) = serde_json::from_str::<Notice>(&frame.data)
                            && notice.kind == "chat.message"
                        {
                            self.emit(CoreEvent::MessagesChanged {
                                host_id: host_id.to_owned(),
                                group_id: notice.group_id,
                            });
                        }
                    }
                }
                () = sleep_until(refresh_at) => {
                    self.sync_host(host_id).await?;
                    refresh_at = Instant::now() + IDLE_REFRESH;
                }
            }
        }
    }

    fn live(&self) -> MutexGuard<'_, Live> {
        self.live.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Between half and all of `delay`, so many clients do not return together.
fn jittered(delay: Duration) -> Duration {
    let random = uuid::Uuid::new_v4().as_bytes()[0];
    delay / 2 + (delay / 2).mul_f64(f64::from(random) / 255.0)
}
