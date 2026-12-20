//! Join through the normal daemon, then fetch only after it has installed the replica.
use super::{client, protocol};
use anyhow::{Context, Result, bail, ensure};
use cccc_core::{HomeLayout, shared_group::join_key::JoinKey};
use cccc_daemon::shared_group_net;
use serde_json::{Value, json};
use std::{
    fs,
    net::SocketAddr,
    path::PathBuf,
    time::{Duration, Instant},
};

pub(crate) struct WorkspaceJoin {
    group: String,
    owner: SocketAddr,
    parent: PathBuf,
}

impl WorkspaceJoin {
    pub(crate) fn prepare(
        home: &HomeLayout,
        key: &str,
        owner: SocketAddr,
        path: Option<String>,
    ) -> Result<Self> {
        ensure!(
            protocol::lan(owner.ip()) && owner.port() != 0,
            "expected a direct private IPv4 endpoint"
        );
        let group = JoinKey::decode(key)?.group_id;
        let parent = path
            .map(PathBuf::from)
            .unwrap_or_else(|| home.root().join("workspaces").join(&group));
        fs::create_dir_all(&parent)?;
        let parent = parent.canonicalize()?;
        ensure!(
            cccc_core::scope::detect(&parent)?.url == parent.to_string_lossy(),
            "choose a workspace directory outside an existing Git repository"
        );
        let dest = parent.join("project");
        ensure!(
            !dest.try_exists()? && !dest.is_symlink(),
            "{} already exists",
            dest.display()
        );
        Ok(Self {
            group,
            owner,
            parent,
        })
    }

    pub(crate) fn directory(&self) -> Result<String> {
        Ok(self
            .parent
            .to_str()
            .context("invalid workspace directory")?
            .to_owned())
    }

    pub(crate) async fn fetch(self, home: HomeLayout) -> Result<Value> {
        let Self {
            group,
            owner,
            parent,
        } = self;
        let dest = parent.join("project");
        let retry = format!(
            "cccc shared workspace --group {group} --owner {owner} fetch main {}",
            shell_words::quote(&dest.to_string_lossy())
        );
        admit(&home, &group, &retry).await?;
        let start = Instant::now();
        let revision = client::fetch_main(home, &group, owner, &dest)
            .await
            .with_context(|| format!("could not fetch main for {group}; check cccc shared status and retry with {retry}"))?;
        Ok(json!({
            "path": dest,
            "branch": "main",
            "revision": revision,
            "fetch_ms": start.elapsed().as_millis(),
        }))
    }
}

async fn admit(home: &HomeLayout, group: &str, retry: &str) -> Result<()> {
    let start = Instant::now();
    while let Some(pending) = shared_group_net::joining(home)
        .into_iter()
        .find(|p| p.key.group_id == group)
    {
        ensure!(
            !pending.refused,
            "admission refused for {group}; check cccc shared status"
        );
        if start.elapsed() >= Duration::from_secs(60) {
            bail!(
                "still joining {group}; check cccc shared status and after admission run {retry}"
            );
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }

    Ok(())
}

pub(crate) fn split(text: &str) -> Result<(&str, Option<SocketAddr>)> {
    match text.split_once("#workspace=") {
        None => Ok((text, None)),
        Some((key, suffix)) => {
            let endpoint: SocketAddr = suffix.parse().context("invalid workspace endpoint")?;
            ensure!(
                protocol::lan(endpoint.ip()) && endpoint.port() != 0,
                "invalid workspace endpoint"
            );
            Ok((key, Some(endpoint)))
        }
    }
}

pub(super) async fn web(home: HomeLayout, body: Value) -> Result<Value> {
    let (key, addr) = split(body["key"].as_str().context("missing invitation")?.trim())?;
    let addr = addr.context("missing project endpoint")?;
    let path = body["path"]
        .as_str()
        .map(str::trim)
        .filter(|p| !p.is_empty());
    if let Some(p) = path {
        ensure!(
            std::path::Path::new(p).is_absolute(),
            "select an absolute directory"
        );
    }
    let join = WorkspaceJoin::prepare(&home, key, addr, path.map(str::to_owned))?;
    let args = json!({"key":key,"name":body["name"],"path":join.directory()?,"by":"user"});
    let result = cccc_client::DaemonClient::new(home.clone())
        .call(&cccc_contracts::DaemonRequest {
            v: 1,
            op: "shared_group_join".into(),
            args: args.as_object().cloned().context("invalid invitation")?,
        })
        .await?;
    if let Some(error) = result.error {
        bail!("{}", error.message)
    }
    ensure!(
        result.ok && result.result.get("group_id").and_then(Value::as_str) == Some(&join.group),
        "group admission not confirmed"
    );
    let group = join.group;
    let dest = join.parent.join("project");
    let start = Instant::now();
    let requested = group.clone();
    // Finish an accepted join even if the user closes the dialog.
    tokio::spawn(async move{
        admit(&home,&group,"reopen the shared group").await?;
        super::host::joined(&home,&group,addr,&dest).await?;
        let workspace=match super::host::handle(home,json!({"action":"workspace_fetch","group_id":group,"branch":"main"})).await{
            Ok(v)=>json!({"path":v["path"],"revision":v["main"],"branch":"main","fetch_ms":start.elapsed().as_millis()}),
            Err(e)=>json!({"error":e.to_string()}),
        };
        Ok::<Value,anyhow::Error>(json!({"group_id":requested,"joining":false,"workspace":workspace}))
    }).await?
}
