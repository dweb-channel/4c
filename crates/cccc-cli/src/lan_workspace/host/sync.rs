//! One daemon session per signed sharing generation. No browser is required
//! for admission, a newly added agent, an offline retry or retirement.
use super::*;
use cccc_contracts::Actor;
use cccc_core::{
    GroupDoc,
    instance_identity::InstanceIdentity,
    shared_group::{SharedGroupStore, agents::draft_key},
};
use cccc_daemon::shared_group_net;

impl Session {
    pub(super) fn reap(&mut self) {
        if self.server.as_ref().is_some_and(|s| !s.running()) {
            self.server = None;
            self.endpoint = None;
        }
        if self.follower.as_ref().is_some_and(|j| !j.running()) {
            self.follower = None;
        }
        self.watchers.retain(|_, job| job.running());
    }

    pub(super) async fn stop(&mut self) {
        let old = std::mem::take(self);
        for job in old
            .watchers
            .into_values()
            .chain(old.follower)
            .chain(old.server)
        {
            job.stop().await;
        }
    }
}

pub(super) fn read_binding(group: &Group) -> Result<Option<Binding>> {
    let file = root(group).join("binding.json");
    if group.is_owner() || !file.try_exists()? {
        return Ok(None);
    }
    let binding: Binding = read_json(&file)?;
    ensure!(
        lan(binding.endpoint.ip()) && binding.endpoint.port() != 0 && binding.path.is_absolute(),
        "invalid joined workspace"
    );
    Ok(Some(binding))
}

// The joining browser and the recovery loop can meet here. A completed
// checkout is reused; an interrupted activation can finish from main.json.
pub(super) async fn checkout(group: &Group, id: &str, binding: &Binding) -> Result<Checkout> {
    let dir = root(group);
    let path = dir.join("joined.json");
    if path.is_file() {
        let saved: Checkout = read_json(&path)?;
        ensure!(
            checkout_path(&binding.path)? == saved.destination,
            "joined folder changed"
        );
        return Ok(saved);
    }
    if !binding.path.try_exists()? {
        output(
            command(group, id, Some(binding.endpoint))?
                .args(["fetch", "main"])
                .arg(&binding.path),
        )
        .await?;
    }
    let dest = checkout_path(&binding.path)?;
    let progress: Value = read_json(&dir.join("main.json"))?;
    ensure!(progress["destination"] == json!(dest), "checkout changed");
    group.current()?;
    let scope = cccc_core::scope::detect(&dest)?;
    ensure!(Path::new(&scope.url) == dest, "invalid project root");
    group_scope::attach_initial(&GroupStore::new(group.home.clone())?, id, scope)?;
    write_secret_json(&path, &progress)?;
    Ok(serde_json::from_value(progress)?)
}

fn draft(group: &Group, actor: &Actor) -> PathBuf {
    group
        .home
        .root()
        .join("workspaces")
        .join(&group.wire)
        .join(draft_key(&actor.id))
}

fn managed(group: &Group, doc: &GroupDoc, actor: &Actor) -> bool {
    if !actor.enabled
        || !actor.id.is_ascii()
        || actor.internal_kind.is_some()
        || !actor.external_session_id.is_empty()
    {
        return false;
    }
    // Explicit local pins, including other checkouts of this project, are
    // never watched or redirected. Only a 4C-created folder may upload.
    if actor.default_scope_key.is_empty() {
        return !cccc_daemon::shared_workspace::has_workspace_session(&group.home, doc, actor);
    }
    group_scope::effective_scope(doc, Some(actor)).is_some_and(|scope| {
        Path::new(&scope.url) == draft(group, actor)
            || draft(group, actor)
                .canonicalize()
                .is_ok_and(|p| p == Path::new(&scope.url))
    }) || in_project(group, doc, actor)
}

/// Works in the folder that all of this person's agents share.
fn in_project(group: &Group, doc: &GroupDoc, actor: &Actor) -> bool {
    !actor.default_scope_key.is_empty()
        && shared_group_net::has_folder(&group.home, &group.wire)
        && group_scope::effective_scope(doc, Some(actor)).is_some_and(|scope| {
            upgrade::project(group).is_ok_and(|path| path == Path::new(&scope.url))
        })
}

async fn watched(
    group: &Group,
    actor: &Actor,
    state: &mut Session,
    remote: Option<SocketAddr>,
) -> Result<PathBuf> {
    if !state.watchers.contains_key(&actor.id) {
        group.authorize(&group.identity.public_key_b64, Some(&actor.id))?;
        let dest = draft(group, actor);
        fs::create_dir_all(dest.parent().context("missing draft parent")?)?;
        let mut cmd = command(group, &group_id(group)?, remote)?;
        cmd.args(["watch", &actor.id]).arg(&dest);
        let (mut job, ready) = Job::spawn(&mut cmd, &group.wire, dest).await?;
        ensure!(
            ready.starts_with(&format!("checkout agent-{} ", actor.id)),
            "failed to open draft"
        );
        job.path = checkout_path(&job.path)?;
        state.watchers.insert(actor.id.clone(), job);
    }
    Ok(state.watchers[&actor.id].path.clone())
}

fn group_id(group: &Group) -> Result<String> {
    Ok(SharedGroupStore::new(&group.home, &group.wire)?.local_id()?)
}

/// Empty folders and what the Finder leaves behind do not count.
fn holds_files(dir: &Path) -> Result<bool> {
    if !dir.try_exists()? {
        return Ok(false);
    }
    for entry in dir.read_dir()? {
        let entry = entry?;
        let found = if entry.file_type()?.is_dir() {
            holds_files(&entry.path())?
        } else {
            entry.file_name() != ".DS_Store"
        };
        if found {
            return Ok(true);
        }
    }
    Ok(false)
}

/// What the earlier version last uploaded from this folder. Empty if that is not certain.
fn uploaded(group: &Group, agent: &str, folder: &Path) -> Result<String> {
    let path = root(group).join(format!("{}.json", draft_key(agent)));
    if !path.is_file() {
        return Ok(String::new());
    }
    let saved: Checkout = read_json(&path)?;
    Ok(if saved.destination == checkout_path(folder)? {
        saved.head
    } else {
        String::new()
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Launch {
    /// The agent is not starting now.
    Background,
    /// It goes on with a conversation.
    Resume,
    /// It has no conversation to go on with.
    Fresh,
}

async fn watch(
    group: &Group,
    doc: &GroupDoc,
    actor: &Actor,
    state: &mut Session,
    remote: Option<SocketAddr>,
    launch: Launch,
) -> Result<PathBuf> {
    let id = &doc.group_id;
    let mut own = !actor.default_scope_key.is_empty();
    let path = if shared_group_net::has_folder(&group.home, &group.wire) {
        let dest = draft(group, actor);
        let known = shared_group_net::has_agent_folder(&group.home, &group.wire, &actor.id);
        let earlier = !known && holds_files(&dest)?;
        if earlier {
            let head = uploaded(group, &actor.id, &dest)?;
            let (home, wire, agent) = (group.home.clone(), group.wire.clone(), actor.id.clone());
            let folder = dest.clone();
            tokio::task::spawn_blocking(move || {
                shared_group_net::continue_draft(&home, &wire, &agent, &folder, &head)
            })
            .await??;
        }
        // One person's agents work in one folder. An agent that has its own from an earlier
        // version keeps it as long as its conversation, which belongs to that folder.
        own &= !in_project(group, doc, actor) && launch != Launch::Fresh;
        if !own {
            open_project(group, id).await?;
            let (home, wire, agent) = (group.home.clone(), group.wire.clone(), actor.id.clone());
            let project = upgrade::project(group)?;
            let folder = project.clone();
            let pinned = in_project(group, doc, actor);
            tokio::task::spawn_blocking(move || -> Result<()> {
                if launch != Launch::Background {
                    shared_group_net::open_agent_folder(&home, &wire, "user", &folder)?;
                } else if pinned
                    && shared_group_net::has_agent_folder(&home, &wire, &agent)
                    && shared_group_net::close_agent_folder(&home, &wire, &agent)?
                {
                    // Only an empty one goes away.
                    let _ = fs::remove_dir(dest);
                }
                Ok(())
            })
            .await??;
            let path = checkout_path(&project)?;
            pin(group, id, actor, &path)?;
            return Ok(path);
        }
        // Later updates run in the background.
        if launch != Launch::Background || !known && !earlier {
            let (home, wire, agent) = (group.home.clone(), group.wire.clone(), actor.id.clone());
            let folder = dest.clone();
            tokio::task::spawn_blocking(move || {
                shared_group_net::open_agent_folder(&home, &wire, &agent, &folder)
            })
            .await??;
        }
        checkout_path(&dest)?
    } else {
        watched(group, actor, state, remote).await?
    };
    if !own {
        pin(group, id, actor, &path)?;
    }
    Ok(path)
}

/// Let the agent work in `path` from now on.
fn pin(group: &Group, id: &str, actor: &Actor, path: &Path) -> Result<()> {
    let scope = cccc_core::scope::detect(path)?;
    ensure!(Path::new(&scope.url) == path, "invalid folder root");
    if actor.default_scope_key == scope.scope_key {
        return Ok(());
    }
    group.current()?;
    let store = GroupStore::new(group.home.clone())?;
    let generation = actors::generation_identity(actor);
    let previous = actor.default_scope_key.as_str();
    let updated = store.mutate(id, |current| {
        let target = current
            .actors
            .iter_mut()
            .find(|a| {
                a.id == actor.id
                    && actors::generation_identity(a) == generation
                    && a.enabled
                    && a.external_session_id.is_empty()
                    && a.default_scope_key == previous
            })
            .ok_or_else(|| std::io::Error::other("agent configuration changed"))?;
        if current.extra.get("shared_group").is_none_or(|s| {
            s["read_only"] == true || s["wire_group"].as_str().unwrap_or(id) != group.wire
        }) {
            return Err(std::io::Error::other("sharing session changed"));
        }
        if let Some(existing) = current
            .scopes
            .iter()
            .find(|s| s.scope_key == scope.scope_key)
        {
            if existing.url != scope.url {
                return Err(std::io::Error::other("draft path changed"));
            }
        } else {
            current.scopes.push(scope.clone());
        }
        target.default_scope_key = scope.scope_key.clone();
        Ok(current.clone())
    })?;
    // Its own folder is no project of the Group any more.
    if !previous.is_empty()
        && updated.active_scope_key != previous
        && updated
            .actors
            .iter()
            .all(|a| a.default_scope_key != previous)
    {
        // If this fails, the folder only stays listed.
        let _ = group_scope::detach(&store, id, previous);
    }
    Ok(())
}

pub(super) async fn prepare(
    group: &Group,
    id: &str,
    state: &mut Session,
    remote: Option<SocketAddr>,
    body: &Value,
) -> Result<Value> {
    let doc = GroupStore::new(group.home.clone())?.load(id)?;
    let actor = actors::find(&doc, field(body, "actor")?).context("unknown actor")?;
    ensure!(
        actors::generation_identity(actor) == field(body, "generation")?,
        "actor replaced"
    );
    let direct = shared_group_net::has_folder(&group.home, &group.wire);
    if (!group.is_owner() && remote.is_none() && !direct) || !managed(group, &doc, actor) {
        return Ok(json!({"managed":false}));
    }
    if direct {
        // The earlier version must not watch the same folder.
        state.stop().await;
    }
    if group.is_owner() && !direct {
        start(group, id, state).await?;
    }
    let launch = if body["fresh"] == true {
        Launch::Fresh
    } else {
        Launch::Resume
    };
    // During a start immediately following add, the owner's replica may
    // still be receiving the signed agent card.
    let start = std::time::Instant::now();
    loop {
        match watch(group, &doc, actor, state, remote, launch).await {
            Ok(path) => return Ok(json!({"managed":true,"path":path})),
            Err(e)
                if remote.is_some()
                    && start.elapsed() < Duration::from_secs(8)
                    && e.to_string().contains("refused") =>
            {
                tokio::time::sleep(Duration::from_millis(400)).await;
            }
            Err(e) => return Err(e),
        }
    }
}

/// The person's own copy of the shared files. Being listed is the last step, so a stopped
/// attempt starts over.
async fn open_project(group: &Group, id: &str) -> Result<()> {
    let (home, wire) = (group.home.clone(), group.wire.clone());
    if shared_group_net::has_agent_folder(&home, &wire, "user") {
        return Ok(());
    }
    group.current()?;
    let dest = upgrade::project(group)?;
    let attach = (!group.is_owner()).then(|| id.to_owned());
    tokio::task::spawn_blocking(move || -> Result<()> {
        shared_group_net::folder_ready(&home, &wire)?;
        super::super::cleanup::replace_project(&home, &wire)?;
        fs::create_dir_all(&dest)?;
        if let Some(id) = attach {
            let scope = cccc_core::scope::detect(&dest)?;
            ensure!(Path::new(&scope.url) == dest, "invalid project root");
            group_scope::attach_initial(&GroupStore::new(home.clone())?, &id, scope)?;
        }
        shared_group_net::open_agent_folder(&home, &wire, "user", &dest)?;
        Ok(())
    })
    .await?
}

async fn maintain(group: &Group, id: &str, state: &mut Session) -> Result<()> {
    if shared_group_net::has_folder(&group.home, &group.wire) {
        // Members exchange this folder directly. Nothing of the earlier version runs.
        state.stop().await;
        let doc = GroupStore::new(group.home.clone())?.load(id)?;
        let mut failure = open_project(group, id).await.err();
        for actor in actors::visible(&doc).filter(|a| managed(group, &doc, a)) {
            if let Err(error) = watch(group, &doc, actor, state, None, Launch::Background).await {
                failure = Some(error);
            }
        }
        return failure.map_or(Ok(()), Err);
    }
    if group.is_owner() && !root(group).join("layer").exists() {
        return upgrade::create(group).await;
    }
    let mut binding = read_binding(group)?;
    if !group.is_owner() && binding.is_none() {
        if state
            .last_discovery
            .is_some_and(|t| t.elapsed() < Duration::from_secs(30))
        {
            return Ok(());
        }
        state.last_discovery = Some(std::time::Instant::now());
        if let Some(endpoint) =
            cccc_daemon::shared_group_net::folder_endpoint(&group.home, &group.wire).await
        {
            group.current()?;
            let dir = group
                .home
                .root()
                .canonicalize()?
                .join("workspaces")
                .join(&group.wire);
            let saved = root(group).join("binding.json");
            if !saved.try_exists()? && lan(endpoint.ip()) && endpoint.port() != 0 {
                fs::create_dir_all(&dir)?;
                ensure!(dir.canonicalize()? == dir, "redirected shared folder");
                write_secret_json(
                    &saved,
                    &Binding {
                        endpoint,
                        path: dir.join("project"),
                    },
                )?;
            }
            binding = read_binding(group)?;
        }
    }
    if let Some(b) = &binding {
        checkout(group, id, b).await?;
    } else if group.is_owner() {
        start(group, id, state).await?;
    } else {
        return Ok(());
    }
    let remote = binding.as_ref().map(|b| b.endpoint);
    let doc = GroupStore::new(group.home.clone())?.load(id)?;
    let active: Vec<_> = actors::visible(&doc)
        .filter(|a| managed(group, &doc, a))
        .collect();
    let gone: Vec<_> = state
        .watchers
        .keys()
        .filter(|key| !active.iter().any(|a| &a.id == *key))
        .cloned()
        .collect();
    for key in gone {
        if let Some(job) = state.watchers.remove(&key) {
            job.stop().await;
        }
    }
    let mut failure = None;
    for actor in active {
        if let Err(error) = watch(group, &doc, actor, state, remote, Launch::Background).await {
            failure = Some(error);
        }
    }
    // Even before the member creates an Agent, keep peer previews current.
    if remote.is_some() && state.watchers.is_empty() {
        if state.follower.is_none() {
            let mut cmd = command(group, id, remote)?;
            cmd.arg("follow");
            let (job, _) = Job::spawn(&mut cmd, &group.wire, PathBuf::new()).await?;
            state.follower = Some(job);
        }
    } else if let Some(job) = state.follower.take() {
        job.stop().await;
    }
    failure.map_or(Ok(()), Err)
}

pub(super) async fn reconcile(home: &HomeLayout, wire: &str, retiring: bool) -> Result<()> {
    let store = SharedGroupStore::new(home, wire)?;
    let id = store.local_id()?;
    let dir = home.root().join("state/lan_workspace").join(wire);
    let slot = session(&dir).await;
    let mut state = if retiring {
        slot.lock().await
    } else if let Ok(state) = slot.try_lock() {
        state
    } else {
        return Ok(());
    };
    state.reap();
    let roster = store.roster()?;
    let identity = InstanceIdentity::load(home)?;
    let own = roster.member_by_key(&identity.public_key_b64);
    if store.read_only(&roster, own) {
        let direct = shared_group_net::has_folder(home, wire);
        if !dir.exists()
            && !direct
            && state.watchers.is_empty()
            && state.server.is_none()
            && state.follower.is_none()
        {
            return Ok(());
        }
        roster.verify()?;
        ensure!(
            roster.group_id == wire && own.is_some(),
            "invalid local membership"
        );
        state.stop().await;
        let owner = roster.owner_key == identity.public_key_b64;
        detach(home, &id, wire, owner, direct)?;
        if !owner {
            let home = home.clone();
            let wire = wire.to_owned();
            tokio::task::spawn_blocking(move || super::super::cleanup::remove(&home, &wire))
                .await??;
        }
        return Ok(());
    }
    if retiring {
        return Ok(());
    }
    let group = Group::open(home.clone(), &id)?;
    ensure!(group.wire == wire, "retired sharing session");
    state.error = maintain(&group, &id, &mut state)
        .await
        .err()
        .map(|e| format!("{e:#}"));
    Ok(())
}

/// Agents go back to the Group's own project. The folder that members exchanged directly stays
/// attached where it is that project.
fn detach(home: &HomeLayout, id: &str, wire: &str, owner: bool, direct: bool) -> Result<()> {
    let store = GroupStore::new(home.clone())?;
    let doc = store.load(id)?;
    let local = home.root().canonicalize()?.join("workspaces").join(wire);
    let mut remove = Vec::new();
    let mut unpin = Vec::new();
    for scope in &doc.scopes {
        let path = Path::new(&scope.url);
        if path.parent() != Some(local.as_path()) {
            continue;
        }
        let project = path == local.join("project");
        if project {
            unpin.push(scope.scope_key.clone());
        }
        let keep = if owner {
            doc.active_scope_key == scope.scope_key
        } else {
            direct
        };
        let managed = (project && !keep)
            || actors::visible(&doc)
                .any(|a| a.id.is_ascii() && path == local.join(draft_key(&a.id)));
        if managed {
            remove.push(scope.scope_key.clone());
        }
    }
    unpin.extend(remove.iter().cloned());
    if unpin.is_empty() {
        return Ok(());
    }
    store.mutate(id, |g| {
        for a in &mut g.actors {
            if unpin.contains(&a.default_scope_key) {
                a.default_scope_key.clear();
            }
        }
        Ok(())
    })?;
    for key in remove {
        group_scope::detach(&store, id, &key)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn launch(group: &Group, id: &str, agent: &str, fresh: bool) -> PathBuf {
        let doc = GroupStore::new(group.home.clone())
            .unwrap()
            .load(id)
            .unwrap();
        let actor = actors::find(&doc, agent).unwrap();
        let body = json!({"action":"launch","group_id":id,"actor":agent,"restoring":false,
            "fresh":fresh,"generation":actors::generation_identity(actor)});
        let reply = handle(group.home.clone(), body)
            .await
            .expect("the launch folder");
        assert_eq!(reply["managed"], true);
        let doc = GroupStore::new(group.home.clone())
            .unwrap()
            .load(id)
            .unwrap();
        let actor = actors::find(&doc, agent).unwrap();
        let path = PathBuf::from(reply["path"].as_str().unwrap());
        let scope = group_scope::effective_scope(&doc, Some(actor)).unwrap();
        assert_eq!(Path::new(&scope.url), path);
        path
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn one_persons_agents_work_in_one_folder() {
        let temp = tempfile::tempdir().unwrap();
        let home = HomeLayout::from_path(temp.path().join("home")).unwrap();
        home.initialize().unwrap();
        InstanceIdentity::load_or_create(&home).unwrap();
        let store = GroupStore::new(home.clone()).unwrap();
        let id = store.create("Team", "").unwrap().group_id;
        let source = temp.path().join("source");
        fs::create_dir(&source).unwrap();
        let source = cccc_core::scope::detect(&source.canonicalize().unwrap()).unwrap();
        group_scope::attach(&store, &id, source.clone()).unwrap();
        SharedGroupStore::share(&home, &id, "owner").unwrap();
        let group = Group::open(home.clone(), &id).unwrap();
        upgrade::create(&group).await.unwrap();

        // From an earlier version, with a conversation in its own folder.
        store
            .mutate(&id, |doc| {
                for name in ["owner-old", "owner-one", "owner-two"] {
                    actors::add(doc, Actor::new(name))?;
                }
                Ok(())
            })
            .unwrap();
        let doc = store.load(&id).unwrap();
        let old = draft(&group, actors::find(&doc, "owner-old").unwrap());
        fs::create_dir_all(&old).unwrap();
        let old = old.canonicalize().unwrap();
        let scope = cccc_core::scope::detect(&old).unwrap();
        store
            .mutate(&id, |doc| {
                doc.scopes.push(scope.clone());
                let actor = doc.actors.iter_mut().find(|a| a.id == "owner-old").unwrap();
                actor.default_scope_key.clone_from(&scope.scope_key);
                Ok(())
            })
            .unwrap();
        assert_eq!(launch(&group, &id, "owner-old", false).await, old);
        // A terminal member is told apart by the conversation it saved there.
        let keeps_folder = || {
            let doc = store.load(&id).unwrap();
            let mut actor = actors::find(&doc, "owner-old").unwrap().clone();
            actor.runtime = cccc_contracts::ActorRuntime::Antigravity;
            cccc_daemon::shared_workspace::has_workspace_session(&home, &doc, &actor)
        };
        assert!(!keeps_folder());
        let conversation = "11111111-1111-4111-8111-111111111111";
        for saved in [conversation, ""] {
            cccc_core::terminal_conversation::begin(&home, &id, "owner-old", "launch", saved, &old)
                .unwrap();
            assert_eq!(keeps_folder(), !saved.is_empty());
        }
        cccc_core::terminal_conversation::begin(
            &home,
            &id,
            "owner-old",
            "launch",
            conversation,
            &old,
        )
        .unwrap();
        assert_eq!(launch(&group, &id, "owner-old", !keeps_folder()).await, old);

        let project = upgrade::project(&group).unwrap();
        assert_eq!(launch(&group, &id, "owner-one", true).await, project);
        assert_eq!(launch(&group, &id, "owner-two", true).await, project);
        assert_eq!(launch(&group, &id, "owner-two", false).await, project);
        let folder = project.parent().unwrap();
        assert!(!folder.join("agent-owner-one").exists());

        // Without that conversation it joins the others. Its unshared work is not lost.
        fs::write(old.join("draft.txt"), "work").unwrap();
        assert_eq!(launch(&group, &id, "owner-old", true).await, project);
        let doc = store.load(&id).unwrap();
        assert!(doc.scopes.iter().all(|s| s.scope_key != scope.scope_key));
        assert_eq!(doc.active_scope_key, source.scope_key);
        reconcile(&home, &group.wire, false).await.unwrap();
        assert!(shared_group_net::has_agent_folder(
            &home,
            &group.wire,
            "owner-old"
        ));
        let shared = async {
            while shared_group_net::has_agent_folder(&home, &group.wire, "owner-old")
                || !project.join("draft.txt").is_file()
            {
                reconcile(&home, &group.wire, false).await.unwrap();
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(60), shared)
            .await
            .expect("the last edits are shared");
        assert!(old.join("draft.txt").is_file());

        // After sharing the agents work in the owner's own project again.
        detach(&home, &id, &group.wire, true, true).unwrap();
        let doc = store.load(&id).unwrap();
        assert!(doc.actors.iter().all(|a| a.default_scope_key.is_empty()));
        assert_eq!(doc.scopes.len(), 1);
        assert_eq!(doc.active_scope_key, source.scope_key);
    }
}
