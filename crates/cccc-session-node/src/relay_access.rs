use cccc_core::{HomeLayout, session_nodes};
use iroh::EndpointId;
use iroh_relay::server::{Access, AccessControl, ClientRequest, ConnectionId, RelayService};
use std::{
    collections::HashMap,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

pub(crate) const AUTH_PREFIX: &str = "cccc-session-node:";
/// How long a joiner admitted by its shared Group join key keeps the relay
/// before it must be in a roster (CCCC_SHARED_GROUP_V1 §12).
const JOIN_GRACE: std::time::Duration = std::time::Duration::from_secs(120);

pub(crate) struct RelayAccess {
    home: HomeLayout,
    gateway: String,
    hub_id: EndpointId,
    admitted: Mutex<HashMap<ConnectionId, EndpointId>>,
    joiners: Mutex<HashMap<EndpointId, std::time::Instant>>,
    checks: tokio::sync::Semaphore,
    pub stopped: AtomicBool,
}

impl std::fmt::Debug for RelayAccess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SessionNodeRelayAccess")
            .field("hub_id", &self.hub_id)
            .finish_non_exhaustive()
    }
}

impl RelayAccess {
    pub fn new(home: HomeLayout, gateway: String, hub_id: EndpointId) -> Self {
        Self {
            home,
            gateway,
            hub_id,
            admitted: Mutex::default(),
            joiners: Mutex::default(),
            checks: tokio::sync::Semaphore::new(2),
            stopped: AtomicBool::new(false),
        }
    }

    pub async fn reap(&self, service: &RelayService) {
        let connections = self
            .admitted
            .lock()
            .map(|map| {
                map.iter()
                    .filter(|(_, node)| **node != self.hub_id)
                    .map(|(id, node)| (*id, *node))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        if connections.is_empty() {
            return;
        }
        let home = self.home.clone();
        let gateway = self.gateway.clone();
        let (allowed, members) = tokio::task::spawn_blocking(move || {
            (
                session_nodes::relay_authorities(&home, &gateway).unwrap_or_default(),
                cccc_core::shared_group::relay_members(&home),
            )
        })
        .await
        .unwrap_or_default();
        let joining = |node: &EndpointId| {
            self.joiners.lock().is_ok_and(|mut joiners| {
                joiners.retain(|_, since| since.elapsed() < JOIN_GRACE);
                joiners.contains_key(node)
            })
        };
        for (connection, node) in connections {
            if joining(&node) {
                continue;
            }
            // A member removed from every shared Group this instance shares loses
            // the relay at the next reap (CCCC_SHARED_GROUP_V1 §12).
            if !allowed.contains(&node.to_string()) && !members.contains(node.as_bytes()) {
                service.clients().disconnect(node, Some(connection));
            }
        }
    }
}

fn denied() -> Access {
    Access::Deny {
        reason: Some("Session-node relay authority is unavailable".into()),
    }
}

impl AccessControl for RelayAccess {
    async fn on_connect(&self, request: &ClientRequest) -> Access {
        if self.stopped.load(Ordering::Acquire) {
            return denied();
        }
        let node = request.endpoint_id();
        if node != self.hub_id {
            let Ok(_check) = self.checks.acquire().await else {
                return denied();
            };
            if self.stopped.load(Ordering::Acquire) {
                return denied();
            }
            let raw = request.auth_token();
            let token = raw
                .as_deref()
                .and_then(|value| value.strip_prefix(AUTH_PREFIX).map(str::to_owned));
            let home = self.home.clone();
            let gateway = self.gateway.clone();
            let id = node.to_string();
            let key = *node.as_bytes();
            let result = tokio::task::spawn_blocking(move || {
                let invite = token.as_deref().and_then(|value| value.split_once(':'));
                if session_nodes::authorize_relay(&home, &gateway, &id, invite).is_ok()
                    // Shared Group members relay through each other (§12).
                    || cccc_core::shared_group::relay_members(&home).contains(&key)
                {
                    Some(false)
                } else if raw.as_deref().is_some_and(|raw| {
                    // A joiner is in no roster yet: it shows its join key (§12).
                    cccc_core::shared_group::relay_join_admits(&home, raw, &key)
                }) {
                    Some(true)
                } else {
                    None
                }
            })
            .await;
            match result {
                Ok(Some(true)) => {
                    if let Ok(mut joiners) = self.joiners.lock() {
                        joiners.insert(node, std::time::Instant::now());
                    }
                }
                Ok(Some(false)) => {}
                _ => return denied(),
            }
        }
        let Ok(mut admitted) = self.admitted.lock() else {
            return denied();
        };
        if self.stopped.load(Ordering::Acquire)
            || admitted.len() >= 65
            || admitted
                .values()
                .filter(|current| **current == node)
                .count()
                >= 2
        {
            return denied();
        }
        admitted.insert(request.connection_id(), node);
        Access::Allow
    }

    fn on_disconnect(&self, _: EndpointId, connection: ConnectionId) {
        if let Ok(mut admitted) = self.admitted.lock() {
            admitted.remove(&connection);
        }
    }
}
