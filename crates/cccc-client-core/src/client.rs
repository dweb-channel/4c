use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use cccc_contracts::Event;
use cccc_contracts::companion::{
    DeviceScope, PairingExchangeResponse, PushDeviceRegisterRequest, PushDeviceView, PushPlatform,
};
use cccc_contracts::needs_you::{NeedsYouItem, NeedsYouKind, NeedsYouSummary};
use cccc_contracts::relay_crypto::{decode_key_b64, e2ee_key_fingerprint};
use futures_util::future::join_all;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::broadcast;
use tokio::task::AbortHandle;
use tokio::time::Instant;

use crate::actions::{answer_subject, decision_subject};
use crate::api::{ClockOffset, HostApi, Http, Link, Route, Via, parse_base_url};
use crate::credentials::Credential;
use crate::relay::{Relay, clean_token, parse_relay_url};
use crate::store::{Host, Store};
use crate::{
    ActionRequest, ActionState, ActionView, Approval, ClientError, CoreEvent, GroupSummary,
    HostStatus, HostView, Inbox, InboxEntry, Message, PairingQr, SecureStore, TransportMode,
};

const EVENT_BUFFER: usize = 256;
const MAX_KEY_CHARS: usize = 200;
const SYNC_PAGE: &str = "200";
/// Further behind than this, a Group starts again from its newest messages.
const MAX_SYNC_PAGES: usize = 5;
/// How often a Host is asked whether its relay changed.
const RELAY_CHECK: Duration = Duration::from_secs(600);

/// All paired Hosts. Reads come from the local cache and never wait for the
/// network; `CoreEvent` says when to read again.
#[cfg_attr(feature = "mobile", derive(uniffi::Object))]
pub struct ClientCore {
    pub(crate) store: Store,
    secrets: Arc<dyn SecureStore>,
    http: Http,
    events: broadcast::Sender<CoreEvent>,
    hosts: Mutex<HashMap<String, Session>>,
    pub(crate) live: Mutex<Live>,
}

/// What is known about a Host only while the app runs.
#[derive(Default)]
struct Session {
    /// What the apps were last told.
    mode: TransportMode,
    /// Set on first use, from the way that worked before the app restarted.
    route: Option<Arc<Route>>,
    relay_checked: Option<Instant>,
    /// Kept in memory so that a phone locked later can still sync.
    credential: Option<(String, Arc<Credential>)>,
    /// Likewise; the inner `None` means that there is none.
    relay_token: Option<Option<String>>,
    clock: ClockOffset,
    /// One sender at a time keeps a Host's actions in order.
    sending: Arc<tokio::sync::Mutex<()>>,
}

#[derive(Default)]
pub(crate) struct Live {
    pub running: bool,
    pub tasks: HashMap<String, AbortHandle>,
}

#[derive(Deserialize)]
struct EventPage {
    events: Vec<Event>,
    #[serde(default)]
    has_more: bool,
}

#[derive(Deserialize)]
struct PushRegistration {
    push_device: PushDeviceView,
}

impl ClientCore {
    pub fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.events.subscribe()
    }
}

#[cfg_attr(feature = "mobile", uniffi::export(async_runtime = "tokio"))]
impl ClientCore {
    /// `database_path` is a file in the app's private data folder.
    #[cfg_attr(feature = "mobile", uniffi::constructor)]
    pub fn open(
        database_path: String,
        secrets: Arc<dyn SecureStore>,
    ) -> Result<Arc<Self>, ClientError> {
        Ok(Arc::new(Self {
            store: Store::open(Path::new(&database_path))?,
            secrets,
            http: Http::new()?,
            events: broadcast::channel(EVENT_BUFFER).0,
            hosts: Mutex::default(),
            live: Mutex::default(),
        }))
    }

    /// Pairs with the Host whose QR code was scanned. `base_url` replaces the
    /// address in the code; it is needed when the code has none that this device
    /// can reach, for example because the Host's page was opened as `localhost`.
    pub async fn pair(
        self: Arc<Self>,
        base_url: Option<String>,
        qr_payload: String,
        device_name: String,
        label: String,
    ) -> Result<HostView, ClientError> {
        self.pair_with_relay_token(base_url, qr_payload, device_name, label, None)
            .await
    }

    /// Like `pair`, for a relay that asks for an access token. The code never holds
    /// that token, so the user has to supply it.
    pub async fn pair_with_relay_token(
        self: Arc<Self>,
        base_url: Option<String>,
        qr_payload: String,
        device_name: String,
        label: String,
        relay_auth_token: Option<String>,
    ) -> Result<HostView, ClientError> {
        let qr = PairingQr::parse(&qr_payload)?;
        let given = base_url.as_deref().filter(|given| !given.trim().is_empty());
        let mut token = clean_token(relay_auth_token.as_deref().unwrap_or_default())?;
        let known = self.store.host(&qr.host_id)?;
        if token.is_none() && known.is_some_and(|known| known.relay_url == qr.relay_url) {
            token = self.relay_token(&qr.host_id);
        }
        let relay = Relay::new(
            qr.relay_url.as_deref(),
            qr.host_e2ee_public_key.as_deref(),
            token.clone(),
        );
        let base = match qr.address(given) {
            Ok(base) => Some(base),
            Err(_) if given.is_none() && relay.is_some() => None,
            Err(error) => return Err(error),
        };
        let link = Link {
            http: self.http.clone(),
            host_id: qr.host_id.clone(),
            direct: base.clone(),
            relay,
        };
        let name = format!("cccc.device.{}", uuid::Uuid::new_v4().simple());
        let credential = Credential::generate()?;
        // The code works once. Find out that secrets cannot be stored before using it.
        credential.save(&self.secrets, &name)?;
        let paired = exchange(&link, &qr, &credential, &device_name).await;
        let (via, paired) = match paired {
            Ok(paired) => paired,
            Err(error) => {
                self.forget_secret(&name);
                return Err(error);
            }
        };
        let replaced = self.store.host(&paired.host_id)?;
        let host = Host {
            host_id: paired.host_id,
            base_url: base.map(String::from).unwrap_or_default(),
            label: label.trim().to_owned(),
            device_id: paired.device.device_id,
            scopes: paired.device.scopes,
            credential: name,
            push_device_id: None,
            revoked: false,
            relay_url: link.relay.as_ref().and(qr.relay_url),
            relay_chosen: false,
            host_e2ee_public_key: link.relay.as_ref().and(qr.host_e2ee_public_key),
            via,
        };
        if let Err(error) = self.store.put_host(&host) {
            self.forget_secret(&host.credential);
            return Err(error);
        }
        if let Some(replaced) = replaced {
            self.stop_host(&host.host_id);
            self.forget_secret(&replaced.credential);
        }
        if let Err(error) = self.put_relay_token(&host.host_id, token) {
            // The pairing is done; the token can be entered again.
            tracing::warn!(%error, "could not store the relay access token");
        }
        {
            let mut sessions = self.sessions();
            let session = sessions.entry(host.host_id.clone()).or_default();
            session.mode = mode(via);
            session.route = None;
            session.relay_checked = None;
            session.credential = Some((host.device_id.clone(), Arc::new(credential)));
        }
        self.emit(CoreEvent::HostChanged {
            host_id: host.host_id.clone(),
        });
        self.resume_host(&host.host_id);
        self.view(&host)
    }

    pub fn hosts(&self) -> Result<Vec<HostView>, ClientError> {
        let hosts = self.store.hosts()?;
        hosts.iter().map(|host| self.view(host)).collect()
    }

    /// For a Host that moved to another address. The pairing stays valid.
    pub async fn set_host_address(
        self: Arc<Self>,
        host_id: String,
        base_url: String,
    ) -> Result<(), ClientError> {
        let base = parse_base_url(&base_url)?;
        self.active(&host_id)?;
        self.store.set_base_url(&host_id, base.as_str())?;
        self.reconnect(host_id);
        Ok(())
    }

    /// Sets the relay for a Host, or turns it off with `None`; the Host's own setting
    /// then no longer changes it. The relay is used once the Host's key is known, from
    /// the pairing code or from a direct connection.
    ///
    /// Without `relay_auth_token` the stored one is kept for the same relay and dropped
    /// for another; an empty one removes it.
    pub async fn set_host_relay(
        self: Arc<Self>,
        host_id: String,
        relay_url: Option<String>,
        relay_auth_token: Option<String>,
    ) -> Result<(), ClientError> {
        let mut host = self.active(&host_id)?;
        let given = relay_url.filter(|given| !given.trim().is_empty());
        let url = given.as_deref().map(parse_relay_url).transpose()?;
        let known = host.relay_url.as_deref().map(parse_relay_url);
        let same = url.is_some() && known.and_then(Result::ok) == url;
        let token = match relay_auth_token {
            Some(token) if url.is_some() => Some(clean_token(&token)?),
            _ if same => None,
            _ => Some(None),
        };
        if let Some(token) = token {
            self.put_relay_token(&host_id, token)?;
        }
        if !same {
            host.relay_url = url.map(String::from);
            host.relay_chosen = true;
            self.store.set_relay(&host)?;
        }
        self.reconnect(host_id);
        Ok(())
    }

    /// Removes a Host from this device. Only its administrator can also revoke
    /// the pairing on the Host.
    pub async fn remove_host(&self, host_id: String) -> Result<(), ClientError> {
        let host = self.store.host(&host_id)?.ok_or(ClientError::NotPaired)?;
        self.stop_host(&host_id);
        if host.push_device_id.is_some() {
            // The Host may be gone for good; that must not keep it on this device.
            let _ = self.unregister_push(host_id.clone()).await;
        }
        self.store.remove_host(&host_id)?;
        self.sessions().remove(&host_id);
        self.forget_secret(&host.credential);
        self.forget_secret(&relay_token_name(&host_id));
        self.emit(CoreEvent::HostChanged { host_id });
        Ok(())
    }

    /// Everything that needs the user, from the cache. A Host that is offline
    /// keeps showing what it last reported.
    pub fn inbox(&self) -> Result<Inbox, ClientError> {
        let mut inbox = Inbox {
            hosts: Vec::new(),
            entries: Vec::new(),
            groups: Vec::new(),
        };
        for host in self.store.hosts()? {
            let summary = self.store.inbox(&host.host_id)?;
            inbox.hosts.push(self.view_with(&host, summary.as_ref()));
            let Some(summary) = summary else { continue };
            let states: HashMap<String, ActionState> = self
                .store
                .actions(&host.host_id)?
                .into_iter()
                .filter_map(|action| Some((action.request.subject()?, action.state)))
                .collect();
            inbox.entries.extend(
                summary
                    .items
                    .into_iter()
                    .map(|item| inbox_entry(item, &states)),
            );
            inbox
                .groups
                .extend(summary.groups.into_iter().map(|group| GroupSummary {
                    host_id: host.host_id.clone(),
                    group_id: group.group_id,
                    title: group.title,
                    unread_count: count(group.unread_count),
                    running_count: count(group.running_count),
                    needs_you_count: count(group.needs_you_count),
                }));
        }
        inbox.entries.sort_by(|left, right| {
            (left.kind.priority_rank().cmp(&right.kind.priority_rank()))
                .then_with(|| right.since.cmp(&left.since))
        });
        Ok(inbox)
    }

    /// Updates every Host at once and returns the inbox. A Host that fails only
    /// changes its own status.
    pub async fn refresh(&self) -> Result<Inbox, ClientError> {
        let hosts = self.store.hosts()?;
        join_all(
            hosts
                .iter()
                .filter(|host| !host.revoked)
                .map(|host| self.sync_host(&host.host_id)),
        )
        .await;
        self.inbox()
    }

    /// Updates one Host, for example after its wake-up push, and sends what is
    /// waiting for it.
    pub async fn refresh_host(&self, host_id: String) -> Result<(), ClientError> {
        self.sync_host(&host_id).await
    }

    /// Cached messages of one Group, oldest first.
    pub fn messages(
        &self,
        host_id: String,
        group_id: String,
        limit: u32,
    ) -> Result<Vec<Message>, ClientError> {
        self.store
            .messages(&host_id, &group_id, limit)?
            .into_iter()
            .map(|event| message(&host_id, event))
            .collect()
    }

    /// Loads a Group's recent messages when the user opens it: only the new ones
    /// if some are cached, otherwise the last `limit`.
    pub async fn sync_messages(
        &self,
        host_id: String,
        group_id: String,
        limit: u32,
    ) -> Result<Vec<Message>, ClientError> {
        let (host, api) = self.connect(&host_id)?;
        let result = self.fetch_messages(&host, &api, &group_id, limit).await;
        self.settle(&host, result)?;
        self.messages(host_id, group_id, limit)
    }

    /// Marks a Group as read up to `event_id`, which clears its unread entry.
    /// Safe to repeat, so it is not queued: call it again if it fails.
    pub async fn mark_read(
        &self,
        host_id: String,
        group_id: String,
        event_id: String,
    ) -> Result<(), ClientError> {
        let (host, api) = self.connect(&host_id)?;
        let path = ["groups", &group_id, "inbox", "user", "read"];
        let body = serde_json::json!({"event_id": event_id});
        let result = api.post::<Value>(&path, &body).await;
        self.settle(&host, result)?;
        self.sync_host(&host_id).await
    }

    /// Cancels an open reply request so it leaves the user's Needs You list.
    /// Safe to repeat, so it is not queued: call it again if it fails.
    pub async fn cancel_reply_request(
        &self,
        host_id: String,
        group_id: String,
        source_event_id: String,
    ) -> Result<(), ClientError> {
        if group_id.trim().is_empty() || source_event_id.trim().is_empty() {
            return Err(ClientError::invalid("the request reference is incomplete"));
        }
        let (host, api) = self.connect(&host_id)?;
        if !host.scopes.contains(&DeviceScope::Reply) {
            return Err(ClientError::invalid(
                "this device is not allowed to do that",
            ));
        }
        let path = [
            "groups",
            &group_id,
            "messages",
            &source_event_id,
            "reply-request",
            "cancel",
        ];
        let body = serde_json::json!({});
        let result = api.post::<Value>(&path, &body).await;
        self.settle(&host, result)?;
        self.sync_host(&host_id).await
    }

    /// Stores an action, then tries to send it. An unreachable Host is not an
    /// error: the action stays pending and is sent later.
    ///
    /// `idempotency_key` lets a retried tap or draft count once; without it
    /// every call is a new action.
    pub async fn submit(
        &self,
        host_id: String,
        request: ActionRequest,
        idempotency_key: Option<String>,
    ) -> Result<ActionView, ClientError> {
        request.validate()?;
        let host = self.active(&host_id)?;
        if !host.scopes.contains(&request.scope()) {
            return Err(ClientError::invalid(
                "this device is not allowed to do that",
            ));
        }
        let key = match idempotency_key {
            Some(key) => key.trim().to_owned(),
            None => uuid::Uuid::new_v4().simple().to_string(),
        };
        if key.is_empty() || key.chars().count() > MAX_KEY_CHARS {
            return Err(ClientError::invalid("invalid idempotency key"));
        }
        let action = self.store.enqueue(&host, &key, &request)?;
        self.emit(CoreEvent::ActionChanged {
            host_id: host_id.clone(),
            action_id: action.action_id.clone(),
        });
        if action.state == ActionState::Pending {
            match self.send_pending(&host_id).await {
                Ok(())
                | Err(
                    ClientError::Unavailable { .. }
                    | ClientError::HostMismatch
                    | ClientError::SecureStorage { .. },
                ) => {}
                Err(error) => return Err(error),
            }
        }
        let current = self.store.actions(&host_id)?;
        Ok(current
            .into_iter()
            .find(|stored| stored.action_id == action.action_id)
            .unwrap_or(action))
    }

    /// Pending, failed and recently finished actions, oldest first.
    pub fn actions(&self, host_id: String) -> Result<Vec<ActionView>, ClientError> {
        self.store.actions(&host_id)
    }

    /// Takes back an action that was never sent, or clears a failed one.
    /// `false` means it may already have reached the Host.
    pub fn discard_action(&self, host_id: String, action_id: String) -> Result<bool, ClientError> {
        let discarded = self.store.discard_action(&host_id, &action_id)?;
        if discarded {
            self.emit(CoreEvent::ActionChanged { host_id, action_id });
        }
        Ok(discarded)
    }

    /// Lets one Host send wake-up pushes, which carry no content.
    pub async fn register_push(
        &self,
        host_id: String,
        platform: PushPlatform,
        push_token: String,
        sandbox: bool,
    ) -> Result<(), ClientError> {
        let (host, api) = self.connect(&host_id)?;
        let body = serde_json::to_value(PushDeviceRegisterRequest {
            platform,
            device_token: push_token,
            device_id: Some(host.device_id.clone()),
            sandbox,
        })?;
        let result = api
            .post::<PushRegistration>(&["push", "devices"], &body)
            .await;
        let registered = self.settle(&host, result)?;
        self.store
            .set_push_device(&host, Some(&registered.push_device.push_device_id))
    }

    pub async fn unregister_push(&self, host_id: String) -> Result<(), ClientError> {
        let (host, api) = self.connect(&host_id)?;
        let Some(push_id) = host.push_device_id.as_deref() else {
            return Ok(());
        };
        let result = api.delete(&["push", "devices", push_id]).await;
        self.settle(&host, result)?;
        self.store.set_push_device(&host, None)
    }
}

impl ClientCore {
    /// The connection to an active Host.
    pub(crate) fn connect(&self, host_id: &str) -> Result<(Host, HostApi), ClientError> {
        let host = self.active(host_id)?;
        let (cached, clock) = {
            let mut sessions = self.sessions();
            let session = sessions.entry(host_id.to_owned()).or_default();
            (session.credential.clone(), session.clock.clone())
        };
        let cached = cached.filter(|(device_id, _)| *device_id == host.device_id);
        let credential = match cached {
            Some((_, credential)) => credential,
            None => {
                let loaded = Arc::new(Credential::load(&self.secrets, &host.credential)?);
                self.sessions()
                    .entry(host_id.to_owned())
                    .or_default()
                    .credential = Some((host.device_id.clone(), loaded.clone()));
                loaded
            }
        };
        let direct = (!host.base_url.is_empty())
            .then(|| parse_base_url(&host.base_url))
            .transpose()?;
        let mut relay = Relay::new(
            host.relay_url.as_deref(),
            host.host_e2ee_public_key.as_deref(),
            None,
        );
        if let Some(relay) = &mut relay {
            relay.token = self.relay_token(host_id);
        }
        let via = match (&direct, &relay) {
            (Some(_), None) => Via::Direct,
            (None, Some(_)) => Via::Relay,
            _ => host.via,
        };
        let route = self
            .sessions()
            .entry(host_id.to_owned())
            .or_default()
            .route
            .get_or_insert_with(|| Arc::new(Route::new(via)))
            .clone();
        let api = HostApi {
            link: Link {
                http: self.http.clone(),
                host_id: host.host_id.clone(),
                direct,
                relay,
            },
            device_id: host.device_id.clone(),
            credential,
            clock,
            route,
        };
        Ok((host, api))
    }

    /// Applies what a response says about the Host itself.
    pub(crate) fn settle<T>(
        &self,
        host: &Host,
        result: Result<T, ClientError>,
    ) -> Result<T, ClientError> {
        match &result {
            Ok(_) | Err(ClientError::Rejected { .. } | ClientError::Busy { .. }) => {
                self.set_mode(&host.host_id, true)
            }
            Err(ClientError::Revoked) => self.drop_revoked(host)?,
            Err(ClientError::Unavailable { .. } | ClientError::HostMismatch) => {
                self.set_mode(&host.host_id, false);
            }
            Err(_) => {}
        }
        result
    }

    pub(crate) async fn sync_host(&self, host_id: &str) -> Result<(), ClientError> {
        let (host, api) = self.connect(host_id)?;
        // Send first, so that the inbox already reflects the user's decisions.
        self.send_pending(host_id).await?;
        let result = api
            .get::<NeedsYouSummary>(&["needs-you"], &[])
            .await
            .and_then(|summary| {
                let own = summary.host_id == host.host_id
                    && summary
                        .items
                        .iter()
                        .all(|item| item.host_id == host.host_id);
                own.then_some(summary).ok_or(ClientError::HostMismatch)
            });
        let summary = self.settle(&host, result)?;
        self.store.put_inbox(&host, &summary)?;
        self.emit(CoreEvent::InboxChanged {
            host_id: host.host_id.clone(),
        });
        self.learn_relay(host, &api).await;
        Ok(())
    }

    /// Follows the relay setting of the Host, now and then. Only an authenticated
    /// connection may replace a known key: whoever answers at a plain HTTP address
    /// could otherwise read everything that is relayed later.
    async fn learn_relay(&self, mut host: Host, api: &HostApi) {
        let now = Instant::now();
        {
            let mut sessions = self.sessions();
            let session = sessions.entry(host.host_id.clone()).or_default();
            if session
                .relay_checked
                .is_some_and(|at| now < at + RELAY_CHECK)
            {
                return;
            }
            session.relay_checked = Some(now);
        }
        let via = api.route.via();
        let Ok(identity) = api.link.identity(via).await else {
            return;
        };
        let (Some(url), Some(key)) = (identity.relay_url, identity.host_e2ee_public_key) else {
            return;
        };
        let valid = Relay::new(Some(&url), Some(&key), None).is_some();
        if !valid || identity.host_id != host.host_id {
            return;
        }
        let authenticated = via == Via::Relay
            || api
                .link
                .direct
                .as_ref()
                .is_some_and(|at| at.scheme() == "https");
        let new_key = host.host_e2ee_public_key.as_ref() != Some(&key);
        if new_key && host.host_e2ee_public_key.is_some() && !authenticated {
            tracing::warn!("ignored a new relay key from an unprotected address");
            return;
        }
        let known = host.relay_url.as_deref().map(parse_relay_url);
        let moved = !host.relay_chosen && known != Some(parse_relay_url(&url));
        if !moved && !new_key {
            return;
        }
        if moved {
            // The token belongs to the relay it was entered for.
            if let Err(error) = self.put_relay_token(&host.host_id, None) {
                tracing::warn!(%error, "kept the known relay");
                return;
            }
            host.relay_url = Some(url);
        }
        host.host_e2ee_public_key = Some(key);
        match self.store.set_relay(&host) {
            Ok(()) => self.emit(CoreEvent::HostChanged {
                host_id: host.host_id,
            }),
            Err(error) => tracing::warn!(%error, "could not store the relay"),
        }
    }

    /// Sends waiting actions in order. A Group that is busy keeps its later
    /// actions waiting too; other Groups continue.
    async fn send_pending(&self, host_id: &str) -> Result<(), ClientError> {
        let sending = self
            .sessions()
            .entry(host_id.to_owned())
            .or_default()
            .sending
            .clone();
        let _turn = sending.lock().await;
        let mut waiting_groups = HashSet::new();
        for action in self.store.actions(host_id)? {
            let group_id = action.request.group_id();
            if action.state != ActionState::Pending || waiting_groups.contains(group_id) {
                continue;
            }
            let (host, api) = self.connect(host_id)?;
            if !self.store.begin_attempt(&host, &action.action_id)? {
                continue;
            }
            let (path, body) = action.request.call(&action.action_id)?;
            let result = self.settle(&host, api.post::<Value>(&path, &body).await);
            match result {
                Ok(_) => self.store.finish_action(&host, &action.action_id, None)?,
                Err(ClientError::Rejected { code, detail, .. }) => {
                    self.store
                        .finish_action(&host, &action.action_id, Some((&code, &detail)))?;
                }
                Err(ClientError::Busy { .. }) => {
                    waiting_groups.insert(group_id.to_owned());
                    continue;
                }
                Err(error) => return Err(error),
            }
            self.emit(CoreEvent::ActionChanged {
                host_id: host.host_id,
                action_id: action.action_id,
            });
        }
        Ok(())
    }

    async fn fetch_messages(
        &self,
        host: &Host,
        api: &HostApi,
        group_id: &str,
        limit: u32,
    ) -> Result<(), ClientError> {
        let limit = limit.clamp(1, 200);
        let cached = self.store.messages(&host.host_id, group_id, limit)?;
        // With fewer messages than asked for, older ones may be missing too.
        let mut cursor = cached
            .last()
            .filter(|_| cached.len() == limit as usize)
            .map(|event| event.id.clone());
        for _ in 0..MAX_SYNC_PAGES {
            let Some(after) = cursor.take() else { break };
            let page = api
                .get::<EventPage>(
                    &["groups", group_id, "ledger", "search"],
                    &[("kind", "chat"), ("after", &after), ("limit", SYNC_PAGE)],
                )
                .await;
            let page = match page {
                Ok(page) => page,
                // The Host no longer has that message; start again below.
                Err(ClientError::Rejected { code, .. }) if code == "event_not_found" => break,
                Err(error) => return Err(error),
            };
            self.store
                .put_messages(host, group_id, &page.events, false)?;
            if !page.has_more {
                return Ok(());
            }
            cursor = page.events.last().map(|event| event.id.clone());
        }
        let limit = limit.to_string();
        let page = api
            .get::<EventPage>(
                &["groups", group_id, "ledger", "tail"],
                &[("kind", "chat"), ("limit", &limit)],
            )
            .await?;
        self.store.put_messages(host, group_id, &page.events, true)
    }

    fn drop_revoked(&self, host: &Host) -> Result<(), ClientError> {
        if !self.store.revoke(host)? {
            return Ok(());
        }
        if let Some(session) = self.sessions().get_mut(&host.host_id) {
            session.mode = TransportMode::Offline;
            session.credential = None;
            session.relay_token = None;
        }
        self.forget_secret(&host.credential);
        self.forget_secret(&relay_token_name(&host.host_id));
        self.emit(CoreEvent::HostChanged {
            host_id: host.host_id.clone(),
        });
        Ok(())
    }

    /// A secret left behind is useless without its row, so this never blocks
    /// the change that made it obsolete.
    fn forget_secret(&self, name: &str) {
        if let Err(error) = self.secrets.delete(name.to_owned()) {
            tracing::warn!(%error, "could not delete an obsolete device key");
        }
    }

    pub(crate) fn active(&self, host_id: &str) -> Result<Host, ClientError> {
        let host = self.store.host(host_id)?.ok_or(ClientError::NotPaired)?;
        if host.revoked {
            return Err(ClientError::Revoked);
        }
        Ok(host)
    }

    fn set_mode(&self, host_id: &str, online: bool) {
        let (previous, current, via) = {
            let mut sessions = self.sessions();
            let session = sessions.entry(host_id.to_owned()).or_default();
            let via = session
                .route
                .as_ref()
                .map_or(Via::Direct, |route| route.via());
            let current = if online {
                mode(via)
            } else {
                TransportMode::Offline
            };
            (std::mem::replace(&mut session.mode, current), current, via)
        };
        if previous == current {
            return;
        }
        if online && let Err(error) = self.store.set_via(host_id, via) {
            tracing::warn!(%error, "could not store how the Host was reached");
        }
        self.emit(CoreEvent::HostChanged {
            host_id: host_id.to_owned(),
        });
    }

    /// Starts again with new addresses.
    fn reconnect(self: &Arc<Self>, host_id: String) {
        self.stop_host(&host_id);
        if let Some(session) = self.sessions().get_mut(&host_id) {
            session.route = None;
            session.relay_checked = None;
        }
        self.resume_host(&host_id);
        self.emit(CoreEvent::HostChanged { host_id });
    }

    /// A token that cannot be read now must not keep the direct address from working.
    fn relay_token(&self, host_id: &str) -> Option<String> {
        let cached = self
            .sessions()
            .get(host_id)
            .and_then(|session| session.relay_token.clone());
        if let Some(token) = cached {
            return token;
        }
        match self.secrets.load(relay_token_name(host_id)) {
            Ok(secret) => {
                let token = secret.and_then(|secret| String::from_utf8(secret).ok());
                self.sessions()
                    .entry(host_id.to_owned())
                    .or_default()
                    .relay_token = Some(token.clone());
                token
            }
            Err(error) => {
                tracing::warn!(%error, "could not read the relay access token");
                None
            }
        }
    }

    fn put_relay_token(&self, host_id: &str, token: Option<String>) -> Result<(), ClientError> {
        let name = relay_token_name(host_id);
        match &token {
            Some(token) => self.secrets.save(name, token.clone().into_bytes())?,
            None => self.secrets.delete(name)?,
        }
        self.sessions()
            .entry(host_id.to_owned())
            .or_default()
            .relay_token = Some(token);
        Ok(())
    }

    fn view(&self, host: &Host) -> Result<HostView, ClientError> {
        let summary = self.store.inbox(&host.host_id)?;
        Ok(self.view_with(host, summary.as_ref()))
    }

    fn view_with(&self, host: &Host, summary: Option<&NeedsYouSummary>) -> HostView {
        let transport_mode = self
            .sessions()
            .get(&host.host_id)
            .map(|session| session.mode)
            .unwrap_or_default();
        let key = host.host_e2ee_public_key.as_deref();
        HostView {
            host_id: host.host_id.clone(),
            base_url: host.base_url.clone(),
            label: host.label.clone(),
            device_id: host.device_id.clone(),
            scopes: host.scopes.clone(),
            status: match (host.revoked, transport_mode != TransportMode::Offline) {
                (true, _) => HostStatus::Revoked,
                (false, true) => HostStatus::Online,
                (false, false) => HostStatus::Offline,
            },
            transport_mode,
            relay_url: host.relay_url.clone(),
            e2ee_fingerprint: key
                .and_then(|key| decode_key_b64(key).ok())
                .map(|key| e2ee_key_fingerprint(&key)),
            synced_at: summary.map(|summary| summary.generated_at.clone()),
        }
    }

    pub(crate) fn emit(&self, event: CoreEvent) {
        // Nobody listening is fine: the cache already holds the change.
        let _ = self.events.send(event);
    }

    fn sessions(&self) -> MutexGuard<'_, HashMap<String, Session>> {
        self.hosts.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

fn mode(via: Via) -> TransportMode {
    match via {
        Via::Direct => TransportMode::Direct,
        Via::Relay => TransportMode::Relay,
    }
}

fn relay_token_name(host_id: &str) -> String {
    format!("relay_token:{host_id}")
}

async fn exchange(
    link: &Link,
    qr: &PairingQr,
    credential: &Credential,
    device_name: &str,
) -> Result<(Via, PairingExchangeResponse), ClientError> {
    let request = credential.pairing_request(qr, device_name);
    let (via, paired): (_, PairingExchangeResponse) = link.exchange_pairing(&request).await?;
    if paired.host_id == qr.host_id {
        Ok((via, paired))
    } else {
        Err(ClientError::HostMismatch)
    }
}

fn inbox_entry(item: NeedsYouItem, states: &HashMap<String, ActionState>) -> InboxEntry {
    let field = |name: &str| item.action_payload[name].as_str().map(str::to_owned);
    let approval = (item.kind == NeedsYouKind::WaitingApproval)
        .then(|| Some((field("generation")?, field("request_id")?)))
        .flatten();
    let event_id = field("source_event_id").or_else(|| item.resolution_event_id.clone());
    let subject = match (&approval, &event_id) {
        (Some((generation, request)), _) => Some(decision_subject(
            &item.group_id,
            &item.actor_id,
            generation,
            request,
        )),
        (None, Some(event_id)) if item.kind == NeedsYouKind::WaitingReply => {
            Some(answer_subject(&item.group_id, event_id))
        }
        _ => None,
    };
    let reference = match (&approval, &event_id) {
        (Some((_, request)), _) => request.as_str(),
        (None, Some(event_id)) => event_id.as_str(),
        (None, None) => "",
    };
    let key = serde_json::json!([
        item.host_id,
        item.group_id,
        item.actor_id,
        item.kind,
        reference
    ])
    .to_string();
    let question = &item.action_payload["question"];
    InboxEntry {
        key,
        question_json: (!question.is_null()).then(|| question.to_string()),
        approval: approval
            .filter(|_| item.action_payload["interaction_kind"] == "permission")
            .map(|(generation, request_id)| Approval {
                generation,
                request_id,
            }),
        action_state: subject.and_then(|subject| states.get(&subject).copied()),
        event_id,
        host_id: item.host_id,
        group_id: item.group_id,
        actor_id: item.actor_id,
        kind: item.kind,
        since: item.since,
        summary: item.summary,
    }
}

fn message(host_id: &str, event: Event) -> Result<Message, ClientError> {
    let field = |name: &str| event.data.get(name).and_then(Value::as_str);
    Ok(Message {
        host_id: host_id.to_owned(),
        text: field("text").unwrap_or_default().to_owned(),
        reply_to: field("reply_to")
            .filter(|id| !id.is_empty())
            .map(str::to_owned),
        event_json: serde_json::to_string(&event)?,
        group_id: event.group_id,
        event_id: event.id,
        ts: event.ts,
        by: event.by,
    })
}

fn count(value: usize) -> u32 {
    u32::try_from(value).unwrap_or(u32::MAX)
}
