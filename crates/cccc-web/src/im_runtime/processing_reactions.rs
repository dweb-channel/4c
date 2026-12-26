use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use tokio::task::JoinHandle;

const PROCESSING_TIMEOUT: Duration = Duration::from_secs(30 * 60);
const PROCESSING_CLEANUP_INTERVAL: Duration = Duration::from_secs(60);
const REACTION_REQUEST_TIMEOUT: Duration = Duration::from_secs(5);

pub(super) fn spawn_processing_cleanup<F, Fut>(cleanup: F) -> JoinHandle<()>
where
    F: Fn() -> Fut + Send + Sync + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    tokio::spawn(async move {
        let mut interval = tokio::time::interval(PROCESSING_CLEANUP_INTERVAL);
        interval.tick().await;
        loop {
            interval.tick().await;
            cleanup().await;
        }
    })
}

pub(super) async fn reaction_request<T, E>(
    request: impl Future<Output = Result<T, E>>,
) -> Result<T, String>
where
    E: std::fmt::Display,
{
    tokio::time::timeout(REACTION_REQUEST_TIMEOUT, request)
        .await
        .map_err(|_| "processing reaction request timed out after 5 seconds".to_owned())?
        .map_err(|error| error.to_string())
}

#[derive(Clone)]
pub(super) struct Active<T>(Arc<Mutex<HashMap<String, VecDeque<Timed<T>>>>>);

struct Timed<T> {
    value: T,
    expires_at: Instant,
}

impl<T> Default for Active<T> {
    fn default() -> Self {
        Self(Arc::new(Mutex::new(HashMap::new())))
    }
}

impl<T> Active<T> {
    pub(super) fn push(&self, key: String, value: T) {
        self.0
            .lock()
            .expect("processing state poisoned")
            .entry(key)
            .or_default()
            .push_back(Timed {
                value,
                expires_at: Instant::now() + PROCESSING_TIMEOUT,
            });
    }

    pub(super) fn take_next(&self, key: &str) -> Option<T> {
        self.take_where(key, |_| true)
    }

    pub(super) fn take_where(&self, key: &str, predicate: impl Fn(&T) -> bool) -> Option<T> {
        let mut active = self.0.lock().expect("processing state poisoned");
        let queue = active.get_mut(key)?;
        let index = queue.iter().position(|item| predicate(&item.value))?;
        let value = queue.remove(index).map(|item| item.value);
        if queue.is_empty() {
            active.remove(key);
        }
        value
    }

    pub(super) fn update_where(
        &self,
        key: &str,
        predicate: impl Fn(&T) -> bool,
        update: impl FnOnce(&mut T),
    ) -> bool {
        let mut active = self.0.lock().expect("processing state poisoned");
        let Some(item) = active
            .get_mut(key)
            .and_then(|queue| queue.iter_mut().find(|item| predicate(&item.value)))
        else {
            return false;
        };
        update(&mut item.value);
        true
    }

    pub(super) fn len(&self, key: &str) -> usize {
        self.0
            .lock()
            .expect("processing state poisoned")
            .get(key)
            .map_or(0, VecDeque::len)
    }

    pub(super) fn take_expired(&self) -> Vec<T> {
        self.take_expired_at(Instant::now())
    }

    fn take_expired_at(&self, now: Instant) -> Vec<T> {
        let mut active = self.0.lock().expect("processing state poisoned");
        let mut expired = Vec::new();
        for queue in active.values_mut() {
            while queue.front().is_some_and(|item| item.expires_at <= now) {
                if let Some(item) = queue.pop_front() {
                    expired.push(item.value);
                }
            }
        }
        active.retain(|_, queue| !queue.is_empty());
        expired
    }
}

pub(super) fn take_for_reply<T>(
    active: &Active<T>,
    key: &str,
    reply_to: Option<&str>,
    source_event_id: impl for<'a> Fn(&'a T) -> Option<&'a str>,
) -> Option<T> {
    match reply_to.map(str::trim).filter(|value| !value.is_empty()) {
        Some(reply_to) => active.take_where(key, |item| source_event_id(item) == Some(reply_to)),
        None if active.len(key) == 1 => active.take_next(key),
        None => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn active_processing_is_queued_and_can_remove_a_specific_item() {
        let active = Active::default();
        active.push("chat".into(), "first");
        active.push("chat".into(), "second");
        active.push("chat".into(), "third");
        assert_eq!(
            active.take_where("chat", |item| *item == "second"),
            Some("second")
        );
        assert_eq!(active.take_next("chat"), Some("first"));
        assert_eq!(active.take_next("chat"), Some("third"));
        assert_eq!(active.take_next("chat"), None);
    }

    #[test]
    fn processing_completion_is_correlated_and_not_fifo_guessed() {
        #[derive(Debug, PartialEq)]
        struct Pending {
            message: &'static str,
            source_event_id: Option<&'static str>,
        }

        let active = Active::default();
        active.push(
            "chat".into(),
            Pending {
                message: "first",
                source_event_id: Some("event-1"),
            },
        );
        active.push(
            "chat".into(),
            Pending {
                message: "second",
                source_event_id: Some("event-2"),
            },
        );

        assert_eq!(
            take_for_reply(&active, "chat", Some("event-1"), |item| item
                .source_event_id),
            Some(Pending {
                message: "first",
                source_event_id: Some("event-1"),
            })
        );
        assert_eq!(
            take_for_reply(&active, "chat", Some("event-1"), |item| item
                .source_event_id),
            None
        );
        assert_eq!(
            take_for_reply(&active, "chat", Some("event-2"), |item| item
                .source_event_id),
            Some(Pending {
                message: "second",
                source_event_id: Some("event-2"),
            })
        );
    }

    #[test]
    fn expired_processing_state_is_removed_from_the_registry() {
        let active = Active::default();
        active.push("chat".into(), "pending");

        assert_eq!(
            active.take_expired_at(Instant::now() + PROCESSING_TIMEOUT + Duration::from_secs(1)),
            vec!["pending"]
        );
        assert_eq!(active.len("chat"), 0);
    }
}
