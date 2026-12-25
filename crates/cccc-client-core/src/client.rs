use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use cccc_contracts::Event;
use cccc_contracts::companion::{
    PairingExchangeResponse, PushDeviceRegisterRequest, PushDeviceView, PushPlatform,
};
use cccc_contracts::needs_you::{NeedsYouItem, NeedsYouKind, NeedsYouSummary};
use futures_util::future::join_all;
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::broadcast;
use tokio::task::AbortHandle;

use crate::actions::{answer_subject, decision_subject};
use crate::api::{ClockOffset, HostApi, Http, parse_base_url};
use crate::credentials::Credential;
use crate::store::{Host, Store};
use crate::{
    ActionRequest, ActionState, ActionView, Approval, ClientError, CoreEvent, GroupSummary,
    HostStatus, HostView, Inbox, InboxEntry, Message, PairingQr, SecureStore,
};

const EVENT_BUFFER: usize = 256;
const MAX_KEY_CHARS: usize = 200;
const SYNC_PAGE: &str = "200";
/// Further behind than this, a Group starts again from its newest messages.
const MAX_SYNC_PAGES: usize = 5;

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
    online: bool,
    /// Kept in memory so that a phone locked later can still sync.
    credential: Option<(String, Arc<Credential>)>,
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
        let qr = PairingQr::parse(&qr_payload)?;
        let base = qr.address(base_url.as_deref())?;
        let name = format!("cccc.device.{}", uuid::Uuid::new_v4().simple());
        let credential = Credential::generate()?;
        // The code works once. Find out that secrets cannot be stored before using it.
        credential.save(&self.secrets, &name)?;
        let paired = self.exchange(&base, &qr, &credential, &device_name).await;
        let paired = match paired {
            Ok(paired) => paired,
            Err(error) => {
                self.forget_secret(&name);
                return Err(error);
            }
        };
        let replaced = self.store.host(&paired.host_id)?;
        let host = Host {
            host_id: paired.host_id,
            base_url: base.to_string(),
            label: label.trim().to_owned(),
            device_id: paired.device.device_id,
            scopes: paired.device.scopes,
            credential: name,
            push_device_id: None,
            revoked: false,
        };
        if let Err(error) = self.store.put_host(&host) {
            self.forget_secret(&host.credential);
            return Err(error);
        }
        if let Some(replaced) = replaced {
            self.stop_host(&host.host_id);
            self.forget_secret(&replaced.credential);
        }
        {
            let mut sessions = self.sessions();
            let session = sessions.entry(host.host_id.clone()).or_default();
            session.online = true;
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
        self.stop_host(&host_id);
        self.resume_host(&host_id);
        self.emit(CoreEvent::HostChanged { host_id });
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
        let api = HostApi {
            http: self.http.clone(),
            base: parse_base_url(&host.base_url)?,
            host_id: host.host_id.clone(),
            device_id: host.device_id.clone(),
            credential,
            clock,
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
                self.set_online(&host.host_id, true)
            }
            Err(ClientError::Revoked) => self.drop_revoked(host)?,
            Err(ClientError::Unavailable { .. } | ClientError::HostMismatch) => {
                self.set_online(&host.host_id, false);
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
            host_id: host.host_id,
        });
        Ok(())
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

    async fn exchange(
        &self,
        base: &url::Url,
        qr: &PairingQr,
        credential: &Credential,
        device_name: &str,
    ) -> Result<PairingExchangeResponse, ClientError> {
        let request = credential.pairing_request(qr, device_name);
        let paired: PairingExchangeResponse = self.http.exchange_pairing(base, &request).await?;
        if paired.host_id == qr.host_id {
            Ok(paired)
        } else {
            Err(ClientError::HostMismatch)
        }
    }

    fn drop_revoked(&self, host: &Host) -> Result<(), ClientError> {
        if !self.store.revoke(host)? {
            return Ok(());
        }
        if let Some(session) = self.sessions().get_mut(&host.host_id) {
            session.online = false;
            session.credential = None;
        }
        self.forget_secret(&host.credential);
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

    fn set_online(&self, host_id: &str, online: bool) {
        let previous = {
            let mut sessions = self.sessions();
            let session = sessions.entry(host_id.to_owned()).or_default();
            std::mem::replace(&mut session.online, online)
        };
        if previous != online {
            self.emit(CoreEvent::HostChanged {
                host_id: host_id.to_owned(),
            });
        }
    }

    fn view(&self, host: &Host) -> Result<HostView, ClientError> {
        let summary = self.store.inbox(&host.host_id)?;
        Ok(self.view_with(host, summary.as_ref()))
    }

    fn view_with(&self, host: &Host, summary: Option<&NeedsYouSummary>) -> HostView {
        let online = self
            .sessions()
            .get(&host.host_id)
            .is_some_and(|session| session.online);
        HostView {
            host_id: host.host_id.clone(),
            base_url: host.base_url.clone(),
            label: host.label.clone(),
            device_id: host.device_id.clone(),
            scopes: host.scopes.clone(),
            status: match (host.revoked, online) {
                (true, _) => HostStatus::Revoked,
                (false, true) => HostStatus::Online,
                (false, false) => HostStatus::Offline,
            },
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
