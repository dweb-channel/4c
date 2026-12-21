//! Only the owner invokes LayerFS. Its database and executable stay outside the working copy.
use super::files;
use anyhow::{Context, Result, bail, ensure};
use base64::{engine::general_purpose::STANDARD, write::EncoderWriter};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    fs::File,
    io::{self, BufWriter, Write},
    path::{Path, PathBuf},
    process::Stdio,
};
use walkdir::WalkDir;

pub(super) const PROJECT: &str = "team/project";

pub struct Layer {
    pub bin: PathBuf,
    pub root: PathBuf,
}

fn stored(branch: &str) -> String {
    branch
        .strip_prefix("agent-")
        .map(cccc_core::shared_group::agents::draft_key)
        .unwrap_or_else(|| branch.to_owned())
}

fn visible(branch: &str) -> Result<String> {
    let Some(value) = branch.strip_prefix("draft-") else {
        return Ok(branch.to_owned());
    };
    let (name, bits) = value.rsplit_once('.').context("invalid draft name")?;
    ensure!(name.len() <= 32 && name.is_ascii(), "invalid draft name");
    let mut capitals = u32::from_str_radix(bits, 16)?;
    let mut id = name.as_bytes().to_owned();
    for byte in id.iter_mut().rev() {
        if capitals & 1 != 0 {
            byte.make_ascii_uppercase();
        }
        capitals >>= 1;
    }
    let actor = String::from_utf8(id)?;
    ensure!(
        cccc_core::shared_group::agents::draft_key(&actor) == branch,
        "noncanonical draft name"
    );
    Ok(format!("agent-{actor}"))
}

pub fn version(value: &str) -> Result<()> {
    ensure!(
        value.len() == 66 && value.bytes().all(|c| c.is_ascii_hexdigit()),
        "invalid LayerFS 2.0 revision"
    );
    Ok(())
}

impl Layer {
    // Serve and publish run in separate processes. --at can name history, so
    // keep the draft head stable from the review check through publication.
    fn write_lock(&self) -> Result<std::fs::File> {
        let lock = std::fs::File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.root.join("write.lock"))?;
        fs2::FileExt::try_lock_exclusive(&lock).context("project busy; retry the operation")?;
        Ok(lock)
    }

    pub(super) async fn call(&self, actor: &str, args: &[&str]) -> Result<Value> {
        let mut command = cccc_runtime::background_tokio_command(&self.bin);
        command
            .args(args)
            .arg("--json")
            .env_clear()
            .env("LAYERFS_CALLER", actor)
            .env("LAYERFS_ROOT", &self.root)
            .env("HOME", &self.root)
            .env("PATH", "/usr/bin:/bin")
            .current_dir(&self.root)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let output = command.output().await?;
        if !output.status.success() {
            // LayerFS writes its JSON error to stderr. Only expose the code.
            let data: Value = serde_json::from_slice(&output.stderr).unwrap_or_default();
            bail!(
                "LayerFS {} {}: {}",
                args[0],
                args[1],
                data["error"].as_str().unwrap_or("failed")
            );
        }
        serde_json::from_slice(&output.stdout).context("invalid LayerFS reply")
    }

    pub async fn init(&self, source: &Path) -> Result<String> {
        let dir = tempfile::tempdir_in(&self.root)?;
        let seed = dir.path().join("approved");
        files::copy_seed(source, &seed)?;
        self.call("owner", &["home", "init"]).await?;
        if !self.call("owner", &["store", "list"]).await?["items"]
            .as_array()
            .context("bad store list")?
            .iter()
            .any(|s| s["store"] == "team")
        {
            self.call("owner", &["store", "create", "team"]).await?;
        }
        let result = self
            .call(
                "owner",
                &[
                    "project",
                    "init",
                    PROJECT,
                    seed.to_str().context("invalid seed directory")?,
                ],
            )
            .await?;
        commit(&result)
    }

    pub async fn heads(&self) -> Result<BTreeMap<String, String>> {
        let list = self
            .call("owner", &["branch", "list", PROJECT, "--limit", "300"])
            .await?;
        ensure!(list["next_cursor"].is_null(), "too many prototype branches");
        list["items"]
            .as_array()
            .context("bad branch list")?
            .iter()
            .map(|row| {
                Ok((
                    visible(row["branch"].as_str().context("bad branch")?)?,
                    commit(row)?,
                ))
            })
            .collect()
    }

    pub async fn export(&self, branch: &str, at: &str, dest: &Path) -> Result<()> {
        version(at)?;
        self.call(
            "owner",
            &[
                "project",
                "export",
                PROJECT,
                dest.to_str().context("invalid export directory")?,
                "--branch",
                &stored(branch),
                "--at",
                at,
            ],
        )
        .await?;
        Ok(())
    }

    pub async fn fork(&self, agent: &str, branch: &str) -> Result<String> {
        commit(
            &self
                .call(agent, &["branch", "fork", PROJECT, &stored(branch), "main"])
                .await?,
        )
    }

    pub async fn apply(
        &self,
        agent: &str,
        branch: &str,
        base: &str,
        changes: &Path,
    ) -> Result<String> {
        version(base)?;
        let mut writes = Vec::new();
        for entry in WalkDir::new(changes).follow_root_links(false) {
            let entry = entry?;
            if entry.file_type().is_dir() {
                continue;
            }
            let name = files::relative_name(entry.path().strip_prefix(changes)?)?;
            ensure!(
                entry.file_type().is_file() && files::allowed(&name),
                "invalid file change"
            );
            writes.push((format!("/{name}"), entry.into_path()));
        }
        ensure!(!writes.is_empty(), "empty save");
        let internal = stored(branch);
        let batch;
        let (mut args, input) = if let [(path, source)] = writes.as_slice() {
            (
                vec![
                    "file",
                    "write",
                    PROJECT,
                    &internal,
                    path.as_str(),
                    "--mode",
                    file_mode(source)?,
                ],
                source.as_path(),
            )
        } else {
            batch = tempfile::NamedTempFile::new_in(&self.root)?;
            write_batch(batch.as_file(), &writes)?;
            (vec!["file", "apply", PROJECT, &internal], batch.path())
        };
        args.extend([
            "--from",
            input.to_str().context("invalid input path")?,
            "--expected",
            base,
        ]);
        let _lock = self.write_lock()?;
        let head = commit(&self.call(agent, &args).await?)?;
        super::activity::record(&self.root, branch, &head, Some(base), &writes);
        Ok(head)
    }

    pub async fn publish(&self, branch: &str, at: &str, expected: &str) -> Result<String> {
        version(at)?;
        version(expected)?;
        let _lock = self.write_lock()?;
        let heads = self.heads().await?;
        ensure!(
            heads.get(branch).is_some_and(|v| v == at)
                && heads.get("main").is_some_and(|v| v == expected),
            "stale review; refresh the diff"
        );
        // LayerFS checks both main's expected head and the draft's ancestry.
        let head = commit(
            &self
                .call(
                    "owner",
                    &[
                        "branch",
                        "publish",
                        PROJECT,
                        &stored(branch),
                        "--at",
                        at,
                        "--expected",
                        expected,
                    ],
                )
                .await?,
        )?;
        super::activity::record(&self.root, "main", &head, None, &[]);
        Ok(head)
    }
}

fn commit(data: &Value) -> Result<String> {
    let id = data["commit"].as_str().context("missing revision")?;
    version(id)?;
    Ok(id.to_owned())
}

fn file_mode(path: &Path) -> Result<&'static str> {
    Ok(if files::executable(path)? {
        "0700"
    } else {
        "0600"
    })
}

// LayerFS accepts bytes as {"base64":"..."}. Stream one JSON array to disk
// so the entire save is one commit without buffering all files in memory.
fn write_batch(file: &File, writes: &[(String, PathBuf)]) -> Result<()> {
    let mut out = BufWriter::new(file);
    out.write_all(b"[")?;
    for (i, (path, source)) in writes.iter().enumerate() {
        if i != 0 {
            out.write_all(b",")?;
        }
        out.write_all(br#"{"op":"write","path":"#)?;
        serde_json::to_writer(&mut out, path)?;
        out.write_all(br#","mode":"#)?;
        serde_json::to_writer(&mut out, file_mode(source)?)?;
        out.write_all(br#","content":{"base64":""#)?;
        {
            let mut encoder = EncoderWriter::new(&mut out, &STANDARD);
            io::copy(&mut File::open(source)?, &mut encoder)?;
            encoder.finish()?;
        }
        out.write_all(br#""}}"#)?;
    }
    out.write_all(b"]")?;
    out.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn draft_names_round_trip_across_case_insensitive_stores() -> Result<()> {
        for actor in [
            "a",
            "A",
            "Code_",
            "bob-Agent-",
            "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
        ] {
            let name = format!("agent-{actor}");
            let key = stored(&name);
            assert_eq!(visible(&key)?, name);
            assert!(key.ends_with(|c: char| c.is_ascii_alphanumeric()));
        }
        assert_eq!(stored("agent-a"), "agent-a");
        assert_ne!(stored("agent-a"), stored("agent-A"));
        Ok(())
    }
}
