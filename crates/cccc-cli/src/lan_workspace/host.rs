//! Web owns the CLI children. A session is keyed by Home and the signed
//! sharing generation, so re-sharing a local Group cannot reuse its project.
#[cfg(all(unix, cccc_bundled_layerfs))]
mod bundled;
mod git;
mod process;

#[cfg(windows)]
pub(super) use git::{checked_git_bin, discover as layerfs_bin};
#[cfg(any(windows, test))]
pub(super) use git::{command as git_command, export_revision};

use super::{
    layer::Layer,
    protocol::{Group, lan},
};
use anyhow::{Context, Result, bail, ensure};
use cccc_core::{
    GroupStore, HomeLayout, actors,
    fs::{read_json, write_secret_json},
    group_scope, local_network,
};
pub(super) use process::parent_closed;
use process::{Job, command, output};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    fs,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::{Mutex, OwnedMutexGuard};

#[cfg(all(unix, cccc_bundled_layerfs))]
pub(super) fn layerfs_bin() -> Result<PathBuf> {
    bundled::install(HomeLayout::resolve()?.root())
}

#[cfg(all(unix, not(cccc_bundled_layerfs)))]
pub(super) fn layerfs_bin() -> Result<PathBuf> {
    use std::{env, os::unix::fs::PermissionsExt};
    let candidates = match env::var_os("CCCC_LAYERFS_BIN") {
        Some(bin) => vec![PathBuf::from(bin)],
        None => [
            "/opt/homebrew/bin/layerfs",
            "/usr/local/bin/layerfs",
            "/usr/bin/layerfs",
        ]
        .map(PathBuf::from)
        .into(),
    };
    candidates
        .into_iter()
        .find(|p| {
            p.is_absolute()
                && p.metadata()
                    .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
        })
        .context("set CCCC_LAYERFS_BIN to an absolute LayerFS executable path")?
        .canonicalize()
        .map_err(Into::into)
}

#[derive(Default)]
struct Session {
    server: Option<Job>,
    watchers: BTreeMap<String, Job>,
    endpoint: Option<SocketAddr>,
}

#[derive(Deserialize)]
struct Checkout {
    destination: PathBuf,
    head: String,
}

#[derive(Serialize, Deserialize)]
struct Binding {
    endpoint: SocketAddr,
    path: PathBuf,
}

fn root(group: &Group) -> PathBuf {
    group
        .home
        .root()
        .join("state/lan_workspace")
        .join(&group.wire)
}

async fn session(group: &Group) -> OwnedMutexGuard<Session> {
    static SESSIONS: Mutex<BTreeMap<PathBuf, Arc<Mutex<Session>>>> =
        Mutex::const_new(BTreeMap::new());
    let slot = SESSIONS
        .lock()
        .await
        .entry(root(group))
        .or_default()
        .clone();
    let mut state = slot.lock_owned().await;
    if state.server.as_mut().is_some_and(|s| !s.running()) {
        state.server = None;
        state.endpoint = None;
        state.watchers.clear();
    }
    state.watchers.retain(|_, job| job.running());
    state
}

pub(super) async fn endpoint(home: &HomeLayout, group: &str) -> Option<SocketAddr> {
    let group = Group::open(home.clone(), group).ok()?;
    if !group.is_owner() {
        return None;
    }
    session(&group).await.endpoint
}

pub(super) async fn joined(
    home: &HomeLayout,
    group: &str,
    endpoint: SocketAddr,
    path: &Path,
) -> Result<()> {
    let group = Group::open(home.clone(), group)?;
    ensure!(
        !group.is_owner() && lan(endpoint.ip()) && endpoint.port() != 0 && path.is_absolute(),
        "invalid joined workspace"
    );
    let _guard = session(&group).await;
    let root = root(&group);
    fs::create_dir_all(&root)?;
    write_secret_json(
        &root.join("binding.json"),
        &Binding {
            endpoint,
            path: path.into(),
        },
    )?;
    Ok(())
}

fn checkout_path(path: &Path) -> Result<PathBuf> {
    ensure!(
        path.symlink_metadata()?.is_dir(),
        "invalid checkout directory"
    );
    Ok(path.canonicalize()?)
}

fn scope(group: &Group, id: &str) -> Result<PathBuf> {
    let doc = GroupStore::new(group.home.clone())?.load(id)?;
    let scope = group_scope::effective_scope(&doc, None).context("select a project first")?;
    Ok(Path::new(&scope.url).canonicalize()?)
}

async fn start(group: &Group, id: &str, state: &mut Session) -> Result<()> {
    ensure!(group.is_owner(), "only the owner can share a project");
    if state.server.is_some() {
        return Ok(());
    }
    let ip = local_network::detect_lan_ipv4()
        .filter(|ip| ip.is_private())
        .context("no private LAN address")?;
    let bin = layerfs_bin()?;
    let root = root(group);
    fs::create_dir_all(&root)?;
    let layer = root.join("layer");
    let source = scope(group, id)?;
    if !layer.try_exists()? {
        let tmp = tempfile::tempdir_in(&root)?;
        let seed = tmp.path().join("seed");
        fs::create_dir(&seed)?;
        let origin = source.clone();
        let dest = seed.clone();
        tokio::task::spawn_blocking(move || git::export(&origin, &dest))
            .await?
            .context("export committed project")?;
        let staged = tmp.path().join("layer");
        fs::create_dir(&staged)?;
        Layer {
            bin,
            root: staged.clone(),
        }
        .init(&seed)
        .await
        .context("initialize project store")?;
        write_secret_json(&staged.join("source.json"), &source)?;
        group.current()?;
        ensure!(scope(group, id)? == source, "active project changed");
        #[cfg(windows)]
        cccc_windows_process::rename_noreplace(&staged, &layer)
            .context("activate project store")?;
        #[cfg(not(windows))]
        fs::rename(staged, &layer).context("activate project store")?;
    } else {
        let origin: PathBuf = read_json(&layer.join("source.json"))
            .context("existing workspace has no verified project source")?;
        ensure!(
            origin == source,
            "switch to the previously shared project before restarting"
        );
    }
    let mut cmd = command(group, id, None)?;
    // Existing invitations contain the bound port. Never silently invalidate
    // them by picking another port on restart.
    let port_file = root.join("port.json");
    let previous: u16 = if port_file.try_exists()? {
        read_json(&port_file)?
    } else {
        0
    };
    cmd.args(["serve", "--members", "--port"])
        .arg(previous.to_string());
    let (server, line) = tokio::time::timeout(
        Duration::from_secs(30),
        Job::spawn(&mut cmd, &group.wire, source),
    )
    .await??;
    let port: u16 = line
        .strip_prefix(&format!("ready {} ", group.wire))
        .context("invalid workspace startup reply")?
        .parse()?;
    ensure!(port != 0, "missing workspace port");
    group.current()?;
    if previous == 0 {
        write_secret_json(&port_file, &port)?;
    }
    state.server = Some(server);
    state.endpoint = Some(SocketAddr::new(ip.into(), port));
    Ok(())
}

fn field<'a>(body: &'a Value, key: &str) -> Result<&'a str> {
    body[key].as_str().with_context(|| format!("missing {key}"))
}

pub(super) async fn handle(home: HomeLayout, body: Value) -> Result<Value> {
    let id = field(&body, "group_id")?;
    let action = body["action"]
        .as_str()
        .or_else(|| body["op"].as_str())
        .context("missing workspace action")?;
    let group = Group::open(home, id)?;
    let owner = group.is_owner();
    let root = root(&group);
    let mut state = session(&group).await;
    group.current()?;
    let binding = root.join("binding.json");
    let binding: Option<Binding> = if !owner && binding.try_exists()? {
        Some(read_json(&binding)?)
    } else {
        None
    };
    let remote = binding.as_ref().map(|b| b.endpoint);
    let mut path = binding.as_ref().map(|b| b.path.clone());
    let local = group.home.root().join("workspaces").join(&group.wire);
    match action {
        "workspace_start" => start(&group, id, &mut state).await?,
        "workspace_stop" => {
            ensure!(owner, "only the owner may stop sharing");
            state.endpoint = None;
            if let Some(server) = state.server.take() {
                server.stop().await;
            }
            for (_, job) in std::mem::take(&mut state.watchers) {
                job.stop().await;
            }
        }
        "workspace_status" => {}
        "workspace_pause" => {
            let actor = field(&body, "actor")?;
            if let Some(job) = state.watchers.remove(actor) {
                job.stop().await;
            }
        }
        "workspace_watch" => {
            ensure!(
                state.server.is_some() || remote.is_some(),
                "project is not shared"
            );
            let actor = field(&body, "actor")?;
            group.authorize(&group.identity.public_key_b64, Some(actor))?;
            if !state.watchers.contains_key(actor) {
                fs::create_dir_all(&local)?;
                let dest = local.join(cccc_core::shared_group::agents::draft_key(actor));
                let mut cmd = command(&group, id, remote)?;
                cmd.args(["watch", actor]).arg(&dest);
                let (mut job, ready) = Job::spawn(&mut cmd, &group.wire, dest).await?;
                ensure!(
                    ready.starts_with(&format!("checkout agent-{actor} ")),
                    "watch failed to start"
                );
                job.path = checkout_path(&job.path)?;
                state.watchers.insert(actor.into(), job);
            }
            path = Some(state.watchers[actor].path.clone());
        }
        "workspace_fetch" => {
            ensure!(
                state.server.is_some() || remote.is_some(),
                "project is not shared"
            );
            let branch = field(&body, "branch")?;
            if branch != "main" {
                let actor = branch.strip_prefix("agent-").context("invalid branch")?;
                ensure!(actors::validate_actor_id(actor)? == actor, "invalid branch");
            }
            let first = branch == "main" && path.as_ref().is_some_and(|p| !p.exists());
            let dest = if first {
                path.context("missing checkout path")?
            } else {
                fs::create_dir_all(&local)?;
                local.join(format!("{branch}-{}", uuid::Uuid::new_v4()))
            };
            output(
                command(&group, id, remote)?
                    .args(["fetch", branch])
                    .arg(&dest),
            )
            .await?;
            let dest = checkout_path(&dest)?;
            if first {
                let progress: Value = read_json(&root.join("main.json"))?;
                ensure!(progress["destination"] == json!(dest), "checkout changed");
                write_secret_json(&root.join("joined.json"), &progress)?;
            }
            path = Some(dest);
        }
        _ => bail!("unknown workspace action"),
    }
    let endpoint = state.endpoint.or(remote);
    let source = if owner {
        state
            .server
            .as_ref()
            .map(|s| s.path.clone())
            .or_else(|| scope(&group, id).ok())
    } else {
        None
    };
    let available = if owner {
        source.as_ref().is_some_and(|s| s.join(".git").exists())
            && (cfg!(all(unix, cccc_bundled_layerfs)) || layerfs_bin().is_ok())
    } else {
        binding.is_some()
    };
    let paths: BTreeMap<_, _> = state
        .watchers
        .iter()
        .filter_map(|(actor, job)| {
            checkout_path(&job.path)
                .ok()
                .filter(|p| p == &job.path)
                .map(|p| (actor, p))
        })
        .collect();
    let mut result = json!({
        "owner":owner, "active":endpoint.is_some(), "available":available,
        "watching":state.watchers.keys().collect::<Vec<_>>(), "paths":paths
    });
    if let Some(path) = path
        .as_deref()
        .and_then(|p| checkout_path(p).ok())
        .or_else(|| paths.values().next().cloned())
    {
        result["path"] = json!(path)
    }
    if let Some(source) = source {
        result["source"] = json!(source)
    }
    if let Some(addr) = endpoint {
        result["endpoint"] = json!(addr);
        let summary = async {
            let data = output(command(&group, id, remote)?.arg("summary")).await?;
            Ok::<Value, anyhow::Error>(serde_json::from_slice(&data)?)
        };
        match tokio::time::timeout(Duration::from_secs(12), summary).await {
            Ok(Ok(mut data)) => {
                result["main"] = data["branches"]["main"].clone();
                if !owner
                    && let Ok(progress) = read_json::<Checkout>(&root.join("main.json"))
                    && progress.destination.is_dir()
                {
                    result["update_available"] =
                        json!(result["main"].as_str() != Some(&progress.head));
                }
                result["branches"] = data["branches"].take();
                result["updates"] = data["updates"].take();
            }
            Ok(Err(e)) => result["error"] = json!(e.to_string()),
            Err(_) => result["error"] = json!("workspace status timed out"),
        }
    }
    if let Some(error) = state.watchers.values().find_map(Job::error) {
        result["error"] = json!(error)
    }
    Ok(result)
}
