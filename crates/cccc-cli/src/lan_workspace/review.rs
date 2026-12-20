//! Compare immutable revisions. Publishing checks both heads under Layer's write lock.
#[cfg(not(windows))]
use super::layer::PROJECT;
use super::{host, layer::Layer, protocol::Group};
use anyhow::{Context, Result, bail, ensure};
use cccc_core::{HomeLayout, actors};
use serde_json::{Value, json};
#[cfg(not(windows))]
use std::fmt::Write;

pub(super) async fn handle(home: HomeLayout, body: Value) -> Result<Value> {
    let group_id = body["group_id"].as_str().context("missing group")?;
    let branch = body["branch"].as_str().context("missing draft")?;
    let actor = branch
        .strip_prefix("agent-")
        .context("expected an agent draft")?;
    ensure!(
        actor.is_ascii() && actors::validate_actor_id(actor)? == actor,
        "invalid draft"
    );
    let group = Group::open(home.clone(), group_id)?;
    ensure!(
        group.is_owner(),
        "only the group owner can review or publish"
    );
    let status = json!({"action":"workspace_status","group_id":group_id});
    let mut state = host::handle(home.clone(), status.clone()).await?;
    ensure!(
        state["active"] == true && state["owner"] == true,
        "workspace not active"
    );
    let layer = Layer {
        bin: host::layerfs_bin()?,
        root: home
            .root()
            .join("state/lan_workspace")
            .join(&group.wire)
            .join("layer"),
    };
    group.current()?;
    match body["action"].as_str() {
        Some("workspace_publish") => {
            let at = body["at"].as_str().context("missing reviewed revision")?;
            let expected = body["expected"].as_str().context("missing reviewed main")?;
            layer.publish(branch, at, expected).await?;
            host::handle(home, status).await
        }
        Some("workspace_review") => {
            let heads = layer.heads().await?;
            let at = heads.get(branch).context("unknown draft")?;
            let expected = heads.get("main").context("missing main")?;
            #[cfg(windows)]
            let (files, diff, truncated) = layer.review(expected, at).await?;
            #[cfg(not(windows))]
            let patch = layer
                .call(
                    "owner",
                    &[
                        "commit", "diff", PROJECT, at, "--from", expected, "--with", "patch",
                        "--detail", "--limit", "100",
                    ],
                )
                .await?;
            #[cfg(not(windows))]
            ensure!(
                patch["from"] == expected.as_str() && patch["to"] == at.as_str(),
                "unexpected diff revisions"
            );
            group.current()?;
            #[cfg(not(windows))]
            let (files, diff, truncated) = preview(&patch)?;
            state["review"] = json!({ "branch": branch, "at": at, "expected": expected,
                "files": files, "diff": diff, "truncated": truncated });
            Ok(state)
        }
        _ => bail!("unknown workspace action"),
    }
}

#[cfg(not(windows))]
fn preview(patch: &Value) -> Result<(Vec<&str>, String, bool)> {
    const LIMIT: usize = 96 * 1024;
    let mut files = Vec::new();
    let mut diff = String::new();
    let mut truncated = !patch["next_cursor"].is_null();
    for item in patch["items"].as_array().context("missing diff entries")? {
        if item["type"] == "dir" {
            continue;
        }
        let path = item["path"].as_str().context("missing diff path")?;
        let old = if item["change"] == "added" {
            "/dev/null".into()
        } else {
            format!("a{path}")
        };
        let new = if item["change"] == "removed" {
            "/dev/null".into()
        } else {
            format!("b{path}")
        };
        let mut block = format!("--- {old}\n+++ {new}\n");
        let header_len = block.len();
        if item["metadata_fields"]
            .as_array()
            .is_some_and(|fields| fields.iter().any(|f| f == "mode"))
        {
            block.push_str("[File permissions changed]\n");
        }
        if item["no_text"] == "binary" {
            block.push_str("[Binary file]\n");
        } else if !item["no_text"].is_null() || item["hunks_omitted"] == true {
            block.push_str("[Text diff omitted]\n");
            truncated = true;
        } else if let Some(lines) = item["hunks"].as_array() {
            if lines.len() == 1 && lines[0]["text"] == "" && item["change"] != "modified" {
                block.push_str("[Empty file]\n");
            } else {
                append_lines(&mut block, lines)?;
            }
        } else if item["change"] == "mtime" {
            block.push_str("[Timestamp changed]\n");
        }
        files.push(path.trim_start_matches('/'));
        if diff.len() + block.len() > LIMIT {
            truncated = true;
            block.truncate(header_len);
            block.push_str("[Text diff omitted]\n");
            if diff.len() + block.len() > LIMIT {
                break;
            }
        }
        diff.push_str(&block);
    }
    Ok((files, diff, truncated))
}

// LayerFS includes the entire file. Keep three lines of context on either side.
#[cfg(not(windows))]
fn append_lines(block: &mut String, lines: &[Value]) -> Result<()> {
    let mut omitted = false;
    for (i, line) in lines.iter().enumerate() {
        if lines[i.saturating_sub(3)..(i + 4).min(lines.len())]
            .iter()
            .all(|row| row["op"] == " ")
        {
            if !omitted {
                block.push_str("@@ … @@\n");
            }
            omitted = true;
            continue;
        }
        omitted = false;
        let op = line["op"].as_str().context("missing diff operation")?;
        let text = line["text"].as_str().context("missing diff text")?;
        writeln!(block, "{op}{text}")?;
    }
    Ok(())
}
