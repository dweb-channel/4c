//! Join key management, invitation handshake, peer calls, and replica creation.

use super::*;

/// A key the owner hands out (§5).
pub fn create_key(
    home: &HomeLayout,
    group_id: &str,
    expires_at: Option<chrono::DateTime<chrono::Utc>>,
    max_uses: Option<u32>,
) -> io::Result<JoinKey> {
    let store = SharedGroupStore::new(home, group_id)?;
    let identity = InstanceIdentity::load(home)?;
    let roster = store.roster()?;
    if roster.dissolved || roster.owner_key != identity.public_key_b64 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "only the owner of an active Group creates join keys",
        ));
    }
    let (record, key) = KeyRecord::issue(
        group_id,
        &identity,
        invitation_address(home),
        cccc_core::shared_group::join_key::expiry(expires_at),
        max_uses,
    )?;
    store.locked(|| {
        if store.roster()?.dissolved {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "sharing has stopped",
            ));
        }
        let mut keys = store.keys()?;
        keys.push(record);
        store.save_keys(&keys)
    })?;
    Ok(key)
}

pub(super) fn invitation_address(home: &HomeLayout) -> OwnerAddr {
    OwnerAddr {
        addresses: local_addresses(home),
        relays: own_relay(home).into_iter().collect(),
    }
}

/// A copy never writes. A confirmed legacy reset replaces exactly one record
/// under the same lock used by admission, revocation and stopping sharing.
pub(crate) fn existing_key(
    home: &HomeLayout,
    store: &SharedGroupStore,
    key_id: &str,
    reset: bool,
) -> io::Result<JoinKey> {
    let identity = InstanceIdentity::load(home)?;
    store.locked(|| {
        let roster = store.roster()?;
        if roster.dissolved || roster.owner_key != identity.public_key_b64 {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "only the active owner can copy an invitation",
            ));
        }
        let mut keys = store.keys()?;
        let record = keys
            .iter_mut()
            .find(|entry| entry.key_id == key_id)
            .ok_or_else(|| io::Error::new(io::ErrorKind::NotFound, "invitation not found"))?;
        if !reset {
            return record.copy_key(store.wire_id(), &identity);
        }
        if record.copy_status(chrono::Utc::now()) != "legacy" {
            return Err(io::Error::new(
                io::ErrorKind::PermissionDenied,
                "only active legacy invitations can be reset",
            ));
        }
        let address = invitation_address(home);
        if address.addresses.is_empty() && address.relays.is_empty() {
            return Err(io::Error::new(
                io::ErrorKind::NotConnected,
                "shared Group endpoint unavailable",
            ));
        }
        let (mut replacement, key) = KeyRecord::issue(
            store.wire_id(),
            &identity,
            address,
            record.expires_at.clone(),
            record.max_uses,
        )?;
        replacement.used_by = std::mem::take(&mut record.used_by);
        *record = replacement;
        store.save_keys(&keys)?;
        Ok(key)
    })
}

/// A join waiting for the owner: kept until it succeeds or is refused.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Joining {
    pub key: JoinKey,
    pub name: String,
    /// The project directory on this computer to attach once the replica exists.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<SocketAddr>,
    #[serde(default)]
    pub error: Option<String>,
    #[serde(default)]
    pub refused: bool,
}

pub(super) fn joining_path(home: &HomeLayout, group_id: &str) -> io::Result<PathBuf> {
    validate_group_id(group_id)?;
    Ok(shared_dir(home)
        .join("joining")
        .join(format!("{group_id}.json")))
}

pub(super) fn check_join_target(home: &HomeLayout, group_id: &str) -> io::Result<()> {
    validate_group_id(group_id)?;
    for path in [
        home.groups_dir().join(group_id),
        shared_dir(home).join(group_id),
    ] {
        match std::fs::symlink_metadata(path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "this Group already exists on this instance",
                ));
            }
        }
    }
    if cccc_core::registry::Registry::load(home)?
        .groups
        .contains_key(group_id)
    {
        return Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "this Group is already registered",
        ));
    }
    Ok(())
}

pub fn begin_join(
    home: &HomeLayout,
    key: JoinKey,
    name: &str,
    directory: Option<String>,
) -> io::Result<()> {
    begin_join_with_folder(home, key, name, directory, None)
}

pub(crate) fn begin_join_with_folder(
    home: &HomeLayout,
    key: JoinKey,
    name: &str,
    directory: Option<String>,
    workspace: Option<SocketAddr>,
) -> io::Result<()> {
    let path = joining_path(home, &key.group_id)?;
    if key_bytes(&key.owner_key).is_none() || name.len() > 256 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid owner key or member name",
        ));
    }
    let group_id = key.group_id.clone();
    cccc_core::fs::with_exclusive_lock(&shared_dir(home).join("joining.lock"), || {
        check_join_target(home, &key.group_id)?;
        if let Ok(existing) = read_json::<Joining>(&path)
            && !existing.refused
        {
            return if existing.key == key {
                Ok(())
            } else {
                Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "a join is already pending for this Group",
                ))
            };
        }
        write_secret_json(
            &path,
            &Joining {
                key,
                name: name.to_owned(),
                path: directory,
                workspace,
                error: None,
                refused: false,
            },
        )
    })?;
    departures::cancel_member_leave_for_join(home, &group_id);
    wake(home);
    Ok(())
}

pub fn joining(home: &HomeLayout) -> Vec<Joining> {
    let Ok(entries) = std::fs::read_dir(shared_dir(home).join("joining")) else {
        return Vec::new();
    };
    entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            if !entry.file_type().ok()?.is_file() {
                return None;
            }
            let record = read_json::<Joining>(&entry.path()).ok()?;
            (joining_path(home, &record.key.group_id).ok()? == entry.path()).then_some(record)
        })
        .collect()
}

pub(crate) fn cancel_join(home: &HomeLayout, group_id: &str) -> io::Result<()> {
    let path = joining_path(home, group_id)?;
    cccc_core::fs::with_exclusive_lock(&shared_dir(home).join("joining.lock"), || {
        match std::fs::remove_file(path) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    })
}

pub(super) fn addresses(list: &[String]) -> Vec<SocketAddr> {
    list.iter()
        .filter_map(|address| direct_address(address))
        .take(MAX_ADDRESSES)
        .collect()
}

pub(super) async fn call(
    home: &HomeLayout,
    peer_key: [u8; 32],
    peer_addresses: &[String],
    request: &Request,
) -> Result<Response, String> {
    let host = host().ok_or("the shared Group endpoint is not available")?;
    let targets = addresses(peer_addresses);
    let relays: Vec<String> = peer_addresses
        .iter()
        .filter_map(|raw| relay_url(raw))
        .take(MAX_RELAYS)
        .collect();
    // The transport may already hold an authenticated inbound connection,
    // including when no observed address is usable for a fresh dial.
    let bytes = serde_json::to_vec(request).map_err(|error| error.to_string())?;
    let reply = tokio::time::timeout(
        PEER_BUDGET,
        host.send(home.clone(), peer_key, targets, relays, bytes),
    )
    .await
    .map_err(|_| "shared Group request timed out".to_owned())??;
    serde_json::from_slice(&reply).map_err(|error| error.to_string())
}

/// Request the workspace address only from the authenticated roster owner.
/// A failed lookup must not interrupt ordinary message replication.
pub async fn folder_endpoint(home: &HomeLayout, group_id: &str) -> Option<SocketAddr> {
    let store = SharedGroupStore::new(home, group_id).ok()?;
    let roster = store.roster().ok()?;
    let owner = roster.owner();
    let peers = load_peers(home, group_id);
    let direct: Vec<_> = peers
        .addresses
        .get(&owner.handle)?
        .iter()
        .filter(|a| direct_address(a).is_some())
        .cloned()
        .collect();
    let request = Request::Folder {
        group_id: group_id.to_owned(),
    };
    match call(home, key_bytes(&owner.key)?, &direct, &request)
        .await
        .ok()?
    {
        Response::Folder { endpoint } => Some(endpoint),
        _ => None,
    }
}

pub(super) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> io::Result<T> + Send + 'static,
) -> io::Result<T> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(io::Error::other)?
}

/// Finish a pending join: dial the owner, then create the local replica.
pub(super) async fn complete_join(home: &HomeLayout, pending: Joining) {
    let key = pending.key.clone();
    let Some(owner) = key_bytes(&key.owner_key) else {
        return;
    };
    let request = Request::Join {
        group_id: key.group_id.clone(),
        key_id: key.key_id.clone(),
        secret: key.secret.clone(),
        name: pending.name.clone(),
        addresses: advertised(home).await,
    };
    let owner_route: Vec<String> = key
        .owner_addr
        .addresses
        .iter()
        .chain(&key.owner_addr.relays)
        .cloned()
        .collect();
    let outcome = call(home, owner, &owner_route, &request).await;
    let home = home.clone();
    let result = blocking(move || {
        cccc_core::fs::with_exclusive_lock(&shared_dir(&home).join("joining.lock"), || {
            let path = joining_path(&home, &key.group_id)?;
            // Do not resurrect a cancelled join or overwrite a replacement invitation.
            if !read_json::<Joining>(&path)
                .is_ok_and(|current| !current.refused && current.key == key)
            {
                return Ok(());
            }
            match outcome {
                Ok(Response::Joined {
                    roster,
                    title,
                    topic,
                }) => {
                    if let Err(error) = create_replica(&home, &key, &roster, &title, &topic) {
                        if error.kind() != io::ErrorKind::AlreadyExists {
                            return Err(error);
                        }
                        std::fs::remove_file(path)?;
                        return Ok(());
                    }
                    if let Some(endpoint) = pending.workspace {
                        let parent =
                            pending.path.as_ref().map(PathBuf::from).unwrap_or_else(|| {
                                home.root().join("workspaces").join(&key.group_id)
                            });
                        std::fs::create_dir_all(&parent)?;
                        let destination = parent.canonicalize()?.join("project");
                        let state = home.root().join("state/lan_workspace").join(&key.group_id);
                        write_secret_json(
                            &state.join("binding.json"),
                            &serde_json::json!({"endpoint":endpoint,"path":destination}),
                        )?;
                    } else if let Some(dir) = &pending.path {
                        attach_directory(&home, &key.group_id, dir);
                    }
                    std::fs::remove_file(path)?;
                    wake(&home);
                    Ok(())
                }
                Ok(Response::Refused { reason }) => {
                    let mut record = pending;
                    record.error = Some(reason.replace(&record.key.secret, "[redacted]"));
                    record.key.secret.clear();
                    record.refused = true;
                    write_secret_json(&path, &record)
                }
                Ok(_) => Ok(()),
                Err(error) => {
                    let mut record = pending;
                    record.error = Some(error);
                    write_secret_json(&path, &record)
                }
            }
        })
    })
    .await;
    if let Err(error) = result {
        tracing::warn!(%error, "could not finish joining a shared Group");
    }
}

/// Attach the directory chosen at join (§5 step 5). Best effort: the Group exists
/// either way, and the member can attach one later.
pub(super) fn attach_directory(home: &HomeLayout, group_id: &str, dir: &str) {
    let attached = cccc_core::scope::detect(std::path::Path::new(dir)).and_then(|scope| {
        let store = GroupStore::new(home.clone())?;
        cccc_core::group_scope::attach(&store, group_id, scope)
    });
    if let Err(error) = attached {
        tracing::warn!(%error, group_id, "could not attach the directory chosen at join");
    }
}

pub(super) fn create_replica(
    home: &HomeLayout,
    key: &JoinKey,
    roster: &Roster,
    title: &str,
    topic: &str,
) -> io::Result<()> {
    check_join_target(home, &key.group_id)?;
    roster
        .verify()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if roster.group_id != key.group_id || roster.owner_key != key.owner_key {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the owner answered for another Group",
        ));
    }
    let identity = InstanceIdentity::load_or_create(home)?;
    if roster.member_by_key(&identity.public_key_b64).is_none() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "the owner did not admit this instance",
        ));
    }
    let groups = GroupStore::new(home.clone())?;
    let now = cccc_contracts::utc_now();
    groups.import(cccc_core::GroupDoc {
        v: 1,
        group_id: key.group_id.clone(),
        generation: String::new(),
        title: if title.is_empty() {
            "Shared Group".into()
        } else {
            title.into()
        },
        topic: topic.into(),
        created_at: now.clone(),
        updated_at: now,
        running: false,
        state: cccc_contracts::GroupState::Active,
        active_scope_key: String::new(),
        scopes: Vec::new(),
        actors: Vec::new(),
        automation: serde_json::Map::new(),
        extra: serde_json::Map::new(),
    })?;
    let store = SharedGroupStore::new(home, &key.group_id)?;
    // The first roster publication also mirrors the join boundary into the Group.
    let mut state = store.state()?;
    state.joined_ms = u64::try_from(chrono::Utc::now().timestamp_millis()).unwrap_or(0);
    store.save_state(&state)?;
    store.save_roster(roster)?;
    let owner_route: Vec<String> = key
        .owner_addr
        .addresses
        .iter()
        .chain(&key.owner_addr.relays)
        .cloned()
        .collect();
    note_peer(home, &key.group_id, &roster.owner().handle, &owner_route);
    departures::clear_member_leave(home, &key.group_id);
    Ok(())
}
