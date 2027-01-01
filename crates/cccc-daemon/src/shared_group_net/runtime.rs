//! Sync loop scheduling, peer backoff cooldowns, endpoint startup, and shutdown.

use super::*;

pub(super) const PARALLEL_PEERS: usize = 2;
const FIRST_RETRY: Duration = Duration::from_secs(30);
const LONGEST_RETRY: Duration = Duration::from_secs(300);

pub(super) struct Cooldown {
    wait: Duration,
    until: std::time::Instant,
}

/// Members that could not be reached wait before the next attempt (§8).
pub(super) type Cooldowns = Mutex<BTreeMap<(PathBuf, [u8; 32]), Cooldown>>;

pub(super) fn cooldowns() -> &'static Cooldowns {
    static COOLDOWNS: OnceLock<Cooldowns> = OnceLock::new();
    COOLDOWNS.get_or_init(Default::default)
}

pub(super) fn note_reach(home: &HomeLayout, key: [u8; 32], reached: bool) {
    let mut all = cooldowns()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner());
    let entry = (home.root().to_path_buf(), key);
    if reached {
        all.remove(&entry);
        return;
    }
    let wait = all.get(&entry).map_or(FIRST_RETRY, |cooldown| {
        (cooldown.wait * 2).min(LONGEST_RETRY)
    });
    all.insert(
        entry,
        Cooldown {
            wait,
            until: std::time::Instant::now() + wait,
        },
    );
}

/// One pass over every shared Group and pending join.
pub async fn round(home: &HomeLayout) {
    use_relays(home).await;
    let joins =
        futures_util::stream::iter(joining(home).into_iter().filter(|pending| !pending.refused))
            .for_each_concurrent(2, |pending| {
                let home = home.clone();
                async move { complete_join(&home, pending).await }
            });
    let groups = async {
        let Ok(identity) = InstanceIdentity::load(home) else {
            return;
        };
        let Ok(groups) = SharedGroupStore::list(home) else {
            return;
        };
        // A slow peer or a join in another Group must not serialize all replicas.
        futures_util::stream::iter(groups)
            .for_each_concurrent(4, |group_id| {
                let home = home.clone();
                let own_key = identity.public_key_b64.clone();
                async move { sync_group(&home, &own_key, group_id).await }
            })
            .await;
    };
    let departures_work = departures::process_all(home);
    tokio::join!(joins, groups, departures_work);
}

pub(super) async fn sync_group(home: &HomeLayout, own_key: &str, group_id: String) {
    crate::shared_workspace::reconcile(home, &group_id);
    let Ok(store) = SharedGroupStore::new(home, &group_id) else {
        return;
    };
    let Ok(roster) = store.roster() else { return };
    let Some(own) = roster.member_by_key(own_key) else {
        return;
    };
    if roster.dissolved || own.removed.is_some() {
        return;
    }
    let peers = load_peers(home, &group_id);
    if !store.is_leaving() {
        workspace::spawn_update(home, &group_id);
    }
    {
        let (home, group_id) = (home.clone(), group_id.clone());
        if let Err(error) =
            blocking(move || cccc_core::shared_group::agents::publish(&home, &group_id)).await
        {
            tracing::debug!(%error, "could not publish shared Group agents");
        }
    }
    {
        // Events held for the clock come due with time alone (§10), even
        // while the member that sent them is offline.
        let (home, group_id) = (home.clone(), group_id.clone());
        let released = blocking(move || {
            let joined_ms = SharedGroupStore::new(&home, &group_id)?.state()?.joined_ms;
            let mut fresh = Vec::new();
            let count =
                cccc_core::shared_group::import::release_due(&home, &group_id, &mut |local| {
                    if let Some(meta) = cccc_core::shared_group::SgMeta::of(local) {
                        clear_history_errors(&home, &group_id, &meta.author, 1, meta.seq);
                    }
                    if eligible_for_delivery(local, joined_ms) {
                        fresh.push(local.clone());
                    }
                })?;
            deliver(&home, &group_id, &fresh);
            Ok(count)
        })
        .await;
        if let Err(error) = released {
            tracing::debug!(%error, "could not release held shared Group events");
        }
    }
    if store.is_leaving() {
        ask_to_leave(home, &store, &roster, &peers).await;
        return;
    }
    let others = roster
        .active()
        .filter(|member| member.key != own_key)
        .filter_map(|member| {
            Some((
                key_bytes(&member.key)?,
                peers
                    .addresses
                    .get(&member.handle)
                    .cloned()
                    .unwrap_or_default(),
                peers
                    .received
                    .get(&member.key)
                    .and_then(|vv| vv.get(&own.handle))
                    .copied()
                    .unwrap_or_default(),
            ))
        });
    let due: Vec<_> = others.filter(|(key, _, _)| due(home, *key)).collect();
    futures_util::stream::iter(due)
        .for_each_concurrent(PARALLEL_PEERS, |(key, addresses, confirmed)| {
            let group_id = group_id.clone();
            async move {
                // A member without hints can still have an incoming stream.
                // A cache miss alone says nothing about its other Groups.
                let has_route = !addresses.is_empty();
                let reached = sync_member(home, &group_id, key, addresses.clone(), confirmed).await;
                if reached {
                    workspace::spawn_pull(home, &group_id, key, addresses.clone());
                    presence::ask(home, &group_id, key, &addresses).await;
                }
                if reached || has_route {
                    note_reach(home, key, reached);
                }
            }
        })
        .await;
}

/// A leaving member asks the owner to apply it, and stops pulling meanwhile (§15).
/// The owner still pulls this member's last events through its own rounds.
pub(super) async fn ask_to_leave(
    home: &HomeLayout,
    store: &SharedGroupStore,
    roster: &Roster,
    peers: &Peers,
) {
    let owner = roster.owner();
    let (Some(key), Some(addresses)) = (key_bytes(&owner.key), peers.addresses.get(&owner.handle))
    else {
        return;
    };
    let identity = match InstanceIdentity::load(home) {
        Ok(identity) => identity,
        Err(_) => return,
    };
    let Some(own) = roster.member_by_key(&identity.public_key_b64) else {
        return;
    };
    let Ok(state) = store.state() else { return };
    if !due(home, key) {
        return;
    }
    let request = Request::Leave {
        group_id: roster.group_id.clone(),
        final_seq: state.head(&own.handle).seq,
    };
    let answer = call(home, key, addresses, &request).await;
    note_reach(home, key, answer.is_ok());
    if let Ok(Response::Left { roster }) = answer
        && let Err(error) = store.save_roster(&roster)
    {
        tracing::debug!(%error, "could not save the roster after leaving");
    }
}

/// Whether a member is out of its retry wait (§8).
pub(super) fn due(home: &HomeLayout, key: [u8; 32]) -> bool {
    let now = std::time::Instant::now();
    cooldowns().lock().map_or(true, |all| {
        all.get(&(home.root().to_path_buf(), key))
            .is_none_or(|cooldown| cooldown.until <= now)
    })
}

pub(super) fn wakers() -> &'static Mutex<BTreeMap<PathBuf, Arc<tokio::sync::Notify>>> {
    static WAKERS: OnceLock<Mutex<BTreeMap<PathBuf, Arc<tokio::sync::Notify>>>> = OnceLock::new();
    WAKERS.get_or_init(Default::default)
}

pub(super) fn waker(home: &HomeLayout) -> Arc<tokio::sync::Notify> {
    wakers()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .entry(home.root().to_path_buf())
        .or_default()
        .clone()
}

/// Run the next round now instead of at the next tick.
pub(crate) fn wake(home: &HomeLayout) {
    waker(home).notify_one();
}

pub(super) struct Inbound {
    pub(super) home: HomeLayout,
}

impl SharedGroupInbound for Inbound {
    fn handle(
        &self,
        peer_key: [u8; 32],
        paths: Vec<String>,
        request: Vec<u8>,
    ) -> BoxFuture<'static, Result<Vec<u8>, String>> {
        let home = self.home.clone();
        Box::pin(async move {
            let mut request: Request =
                serde_json::from_slice(&request).map_err(|_| "malformed request".to_owned())?;
            // Ignore unverified address claims. Use paths observed by QUIC instead.
            if let Request::Join { addresses, .. } | Request::Sync { addresses, .. } = &mut request
            {
                *addresses = paths;
            }
            let response = tokio::task::spawn_blocking(move || answer(&home, peer_key, request))
                .await
                .map_err(|error| error.to_string())?;
            serde_json::to_vec(&response).map_err(|error| error.to_string())
        })
    }
}

#[derive(Default, Serialize, Deserialize)]
pub(super) struct PortFile {
    port: u16,
}

/// Start the endpoint and the sync loop while this instance has a shared Group or a join.
pub(crate) fn spawn(home: &HomeLayout) {
    let Some(host) = host() else { return };
    let home = home.clone();
    tokio::spawn(async move {
        // Refresh every replica's Group document mirror, so fields added since a
        // roster last changed (such as revocations) appear after an upgrade.
        let refresh = home.clone();
        let _ = blocking(move || {
            for group_id in SharedGroupStore::list(&refresh)? {
                if validate_group_id(&group_id).is_err() {
                    continue;
                }
                // Older replicas saved an unused copy after joining. Reconnects use
                // the instance identity and the roster, never the invitation.
                let _ = std::fs::remove_file(
                    shared_dir(&refresh).join(&group_id).join("join_key.json"),
                );
                if let Err(error) = SharedGroupStore::new(&refresh, &group_id)?.refresh_mirror() {
                    tracing::debug!(%error, group_id, "could not refresh a shared Group mirror");
                }
            }
            Ok(())
        })
        .await;
        let wake = waker(&home);
        let mut started = false;
        loop {
            let needed = !SharedGroupStore::list(&home).unwrap_or_default().is_empty()
                || !joining(&home).is_empty()
                || departures::has_any(&home);
            if needed && !started {
                started = start(&host, &home).await;
            }
            if started {
                round(&home).await;
            }
            tokio::select! {
                () = tokio::time::sleep(ROUND) => {}
                () = wake.notified() => {}
            }
        }
    });
}

/// Start the registered endpoint now, without the sync loop. For tools and tests
/// that drive rounds themselves.
pub async fn start_endpoint(home: &HomeLayout) -> bool {
    match host() {
        Some(host) => start(&host, home).await,
        None => false,
    }
}

pub(super) async fn start(host: &Arc<dyn SharedGroupHost>, home: &HomeLayout) -> bool {
    let Ok(identity) = InstanceIdentity::load_or_create(home) else {
        return false;
    };
    let saved: PortFile = read_json(&port_path(home)).unwrap_or_default();
    let inbound = Arc::new(Inbound { home: home.clone() });
    match host
        .start(home.clone(), identity.secret_seed(), saved.port, inbound)
        .await
    {
        Ok(port) => {
            bound_port()
                .lock()
                .unwrap_or_else(|poison| poison.into_inner())
                .insert(home.root().to_path_buf(), port);
            if port != saved.port {
                let _ = write_secret_json(&port_path(home), &PortFile { port });
            }
            true
        }
        Err(error) => {
            tracing::warn!(%error, "could not start the shared Group endpoint");
            false
        }
    }
}

pub async fn shutdown(home: &HomeLayout) {
    cursors()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|(root, _, _), _| root != home.root());
    refusals()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .retain(|(root, _, _, _), _| root != home.root());
    if let Some(host) = host() {
        host.stop(home.clone()).await;
    }
    workspace::close(home);
    bound_port()
        .lock()
        .unwrap_or_else(|poison| poison.into_inner())
        .remove(home.root());
}
