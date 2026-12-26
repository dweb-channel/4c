//! One background task per Host keeps the cache current while the app is open.

use std::sync::{Arc, MutexGuard, PoisonError};
use std::time::Duration;

use serde::Deserialize;
use tokio::time::{Instant, sleep, sleep_until};

use crate::api::{EventStream, Via, unreached};
use crate::client::Live;
use crate::store::Host;
use crate::{ClientCore, ClientError, CoreEvent};

const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(60);
/// A connection that lasted this long was a good one; retry quickly again.
const STABLE: Duration = Duration::from_secs(30);
/// Busy Groups send many events; one refresh covers a burst.
const SETTLE: Duration = Duration::from_millis(750);
/// The Host reports only the first message of a burst to its relay, at most one every
/// two seconds. One more refresh after that finds the rest.
const RELAY_BURST: Duration = Duration::from_millis(2500);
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
                // Another way to the Host works now; use it for the stream too.
                Ok(()) => continue,
            }
            if started.elapsed() > STABLE {
                retry = FIRST_RETRY;
            }
            sleep(jittered(retry)).await;
            retry = (retry * 2).min(LAST_RETRY);
        }
    }

    async fn follow_once(&self, host_id: &str) -> Result<(), ClientError> {
        let (host, api) = self.connect(host_id)?;
        // The stream does not replay. Opening it before the refresh leaves no
        // gap; refreshing even when it fails covers proxies that block streams.
        let stream = api.events().await;
        self.sync_host(host_id).await?;
        let mut stream = self.settle_stream(&host, stream)?;
        let mut refresh_at = Instant::now() + IDLE_REFRESH;
        let mut woken = false;
        loop {
            tokio::select! {
                frames = stream.next() => {
                    if stream.via == Via::Relay {
                        // It says that something changed, but not in which Group.
                        if frames?.iter().any(|frame| frame.event != "connected") {
                            refresh_at = refresh_at.min(Instant::now() + SETTLE);
                            woken = true;
                        }
                        continue;
                    }
                    let frames = match frames {
                        // The next attempt finds out whether the relay still works.
                        Err(error) if api.link.relay.is_some() => return Err(error),
                        frames => self.settle(&host, frames)?,
                    };
                    for frame in frames {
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
                    if api.route.via() != stream.via {
                        return Ok(());
                    }
                    refresh_at = Instant::now() + if woken { RELAY_BURST } else { IDLE_REFRESH };
                    if std::mem::take(&mut woken) || stream.via == Via::Relay {
                        self.messages_may_have_changed(host_id)?;
                    }
                }
            }
        }
    }

    /// With a relay, a stream that failed or that only the relay opened says nothing
    /// about the Host itself.
    fn settle_stream(
        &self,
        host: &Host,
        stream: Result<EventStream, ClientError>,
    ) -> Result<EventStream, ClientError> {
        let about_host = match &stream {
            Ok(stream) => stream.via == Via::Direct,
            Err(error) => host.relay_url.is_none() || !unreached(error),
        };
        if about_host {
            self.settle(host, stream)
        } else {
            stream
        }
    }

    fn messages_may_have_changed(&self, host_id: &str) -> Result<(), ClientError> {
        let groups = self.store.inbox(host_id)?.map(|summary| summary.groups);
        for group in groups.unwrap_or_default() {
            self.emit(CoreEvent::MessagesChanged {
                host_id: host_id.to_owned(),
                group_id: group.group_id,
            });
        }
        Ok(())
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
