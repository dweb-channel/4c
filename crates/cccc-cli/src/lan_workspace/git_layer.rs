//! Native Windows storage for the same LAN protocol. Only the owner's private
//! bare repository changes. No checkout, hooks, filters, remotes or user index.
use super::{activity, files, host};
use anyhow::{Context, Result, bail, ensure};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{Read, Seek, Write},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use walkdir::WalkDir;

#[derive(Clone)]
pub struct Layer {
    pub bin: PathBuf,
    pub root: PathBuf,
}

// Encode user-facing names, including case, independently of NTFS ref names.
fn reference(branch: &str) -> String {
    if branch == "main" {
        return "refs/heads/main".into();
    }
    let mut suffix = String::new();
    for b in branch.bytes() {
        use std::fmt::Write;
        let _ = write!(suffix, "{b:02x}");
    }
    format!("refs/heads/d-{suffix}")
}

fn revision(id: &str) -> Result<&str> {
    ensure!(
        id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()),
        "invalid workspace revision"
    );
    Ok(id)
}

fn run(cmd: &mut Command) -> Result<Vec<u8>> {
    let output = cmd.output()?;
    ensure!(
        output.status.success(),
        "Git workspace operation failed: {}",
        String::from_utf8_lossy(&output.stderr).trim()
    );
    Ok(output.stdout)
}

fn oid(cmd: &mut Command) -> Result<String> {
    Ok(revision(std::str::from_utf8(&run(cmd)?)?.trim())?.to_owned())
}

impl Layer {
    fn repo(&self) -> PathBuf {
        self.root.join("history.git")
    }

    fn git(&self) -> Command {
        let mut cmd = host::git_command(&self.bin, &self.repo());
        cmd.arg("--git-dir=.")
            .args(["-c", "core.ignorecase=false", "-c", "core.quotePath=false"])
            .env("GIT_AUTHOR_NAME", "4C")
            .env("GIT_AUTHOR_EMAIL", "workspace@localhost")
            .env("GIT_COMMITTER_NAME", "4C")
            .env("GIT_COMMITTER_EMAIL", "workspace@localhost")
            .stdin(Stdio::null());
        cmd
    }

    fn lock(&self) -> Result<File> {
        let file = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(self.root.join("write.lock"))?;
        fs2::FileExt::try_lock_exclusive(&file).context("project busy; retry the operation")?;
        Ok(file)
    }

    fn branches(&self) -> Result<BTreeMap<String, String>> {
        let output = run(self.git().args([
            "for-each-ref",
            "--format=%(refname:strip=2) %(objectname)",
            "refs/heads/",
        ]))?;
        let mut heads = BTreeMap::new();
        for row in std::str::from_utf8(&output)?.lines() {
            let (name, head) = row.split_once(' ').context("invalid branch")?;
            let name = if name == "main" {
                "main".into()
            } else {
                let hex = name.strip_prefix("d-").context("unknown workspace ref")?;
                ensure!(
                    hex.is_ascii() && hex.len() % 2 == 0,
                    "invalid workspace ref"
                );
                let bytes = (0..hex.len())
                    .step_by(2)
                    .map(|i| u8::from_str_radix(&hex[i..i + 2], 16))
                    .collect::<Result<Vec<_>, _>>()?;
                String::from_utf8(bytes)?
            };
            heads.insert(name, revision(head)?.to_owned());
        }
        Ok(heads)
    }

    pub async fn heads(&self) -> Result<BTreeMap<String, String>> {
        let layer = self.clone();
        tokio::task::spawn_blocking(move || layer.branches()).await?
    }

    pub async fn init(&self, source: &Path) -> Result<String> {
        let (layer, source) = (self.clone(), source.to_owned());
        tokio::task::spawn_blocking(move || {
            let _lock = layer.lock()?;
            let temp = tempfile::tempdir_in(&layer.root)?;
            let seed = temp.path().join("seed");
            files::copy_seed(&source, &seed).context("stage initial project")?;
            let repo = layer.repo();
            if !repo.try_exists()? {
                std::fs::create_dir(&repo)?;
                run(host::git_command(&layer.bin, &repo).args([
                    "init",
                    "--bare",
                    "--initial-branch=main",
                    "--object-format=sha256",
                    "--template=",
                    ".",
                ]))?;
            }
            ensure!(
                !layer.branches()?.contains_key("main"),
                "workspace already initialized"
            );
            layer
                .save("main", None, &seed)
                .context("commit initial project")
        })
        .await?
    }

    pub async fn export(&self, _branch: &str, at: &str, dest: &Path) -> Result<()> {
        let (layer, at, dest) = (self.clone(), revision(at)?.to_owned(), dest.to_owned());
        tokio::task::spawn_blocking(move || {
            std::fs::create_dir(&dest)?;
            host::export_revision(&layer.bin, &layer.repo(), &at, &dest)
        })
        .await?
    }

    pub async fn fork(&self, _agent: &str, branch: &str) -> Result<String> {
        let _lock = self.lock()?;
        let main = self.branches()?.remove("main").context("missing main")?;
        run(self
            .git()
            .args(["update-ref", &reference(branch), &main, ""]))?;
        Ok(main)
    }

    pub async fn apply(
        &self,
        _agent: &str,
        branch: &str,
        base: &str,
        changes: &Path,
    ) -> Result<String> {
        let (layer, branch, base, changes) = (
            self.clone(),
            branch.to_owned(),
            revision(base)?.to_owned(),
            changes.to_owned(),
        );
        tokio::task::spawn_blocking(move || {
            let _lock = layer.lock()?;
            ensure!(
                layer.branches()?.get(&branch) == Some(&base),
                "branch moved while offline"
            );
            layer.save(&branch, Some(&base), &changes)
        })
        .await?
    }

    // Hash byte-for-byte with one Git invocation for the whole batch. Build a
    // temporary index from the supplied revision, then compare-and-swap its ref.
    fn save(&self, branch: &str, base: Option<&str>, changes: &Path) -> Result<String> {
        let mut names = tempfile::tempfile_in(&self.root)?;
        let mut writes = Vec::new();
        for item in WalkDir::new(changes).follow_root_links(false) {
            let item = item?;
            if item.file_type().is_dir() {
                continue;
            }
            let path = item.into_path();
            let name = files::relative_name(path.strip_prefix(changes)?)?;
            ensure!(
                files::allowed(&name) && path.symlink_metadata()?.is_file(),
                "invalid change path"
            );
            let full = cccc_runtime::compatible_path(&path)
                .to_str()
                .context("invalid checkout path")?;
            ensure!(!full.contains(['\r', '\n']), "invalid checkout path");
            writeln!(names, "{full}")?;
            writes.push((format!("/{name}"), path));
        }
        ensure!(base.is_none() || !writes.is_empty(), "empty save");
        names.rewind()?;
        let output = run(self
            .git()
            .args(["hash-object", "-w", "--no-filters", "--stdin-paths"])
            .stdin(names))?;
        let mut ids = std::str::from_utf8(&output)?.lines();
        let mut entries = tempfile::tempfile_in(&self.root)?;
        for (path, file) in &writes {
            let id = revision(ids.next().context("missing Git object")?)?;
            let mode = if files::executable(file)? {
                "100755"
            } else {
                "100644"
            };
            write!(entries, "{mode} {id}\t{}\0", &path[1..])?;
        }
        ensure!(ids.next().is_none(), "unexpected Git object");
        entries.rewind()?;
        let temp = tempfile::tempdir_in(&self.root)?;
        let index = temp.path().join("index");
        let indexed = || {
            let mut cmd = self.git();
            cmd.env("GIT_INDEX_FILE", cccc_runtime::compatible_path(&index));
            cmd
        };
        if let Some(parent) = base {
            run(indexed().args(["read-tree", parent]))?;
        }
        run(indexed()
            .args(["update-index", "-z", "--index-info"])
            .stdin(entries))?;
        let tree = oid(indexed().arg("write-tree"))?;
        let mut commit = self.git();
        commit.args(["commit-tree", &tree, "-m", "Save workspace"]);
        if let Some(parent) = base {
            commit.args(["-p", parent]);
        }
        let head = oid(&mut commit)?;
        run(self
            .git()
            .args(["update-ref", &reference(branch), &head, base.unwrap_or("")]))?;
        if base.is_some() {
            activity::record(&self.root, branch, &head, base, &writes);
        }
        Ok(head)
    }

    pub async fn publish(&self, branch: &str, at: &str, expected: &str) -> Result<String> {
        let _lock = self.lock()?;
        let heads = self.branches()?;
        ensure!(
            heads.get(branch).is_some_and(|h| h == at)
                && heads.get("main").is_some_and(|h| h == expected),
            "stale review; refresh the diff"
        );
        if !self
            .git()
            .args(["merge-base", "--is-ancestor", expected, at])
            .status()?
            .success()
        {
            bail!("branch publish: Conflict")
        }
        run(self
            .git()
            .args(["update-ref", "refs/heads/main", at, expected]))?;
        activity::record(&self.root, "main", at, None, &[]);
        Ok(at.into())
    }

    pub async fn review(&self, expected: &str, at: &str) -> Result<(Vec<String>, String, bool)> {
        let (layer, expected, at) = (
            self.clone(),
            revision(expected)?.to_owned(),
            revision(at)?.to_owned(),
        );
        tokio::task::spawn_blocking(move || {
            let diff = || {
                let mut cmd = layer.git();
                cmd.args([
                    "diff",
                    "--no-ext-diff",
                    "--no-textconv",
                    "--no-renames",
                    "--no-color",
                    &expected,
                    &at,
                ]);
                cmd
            };
            let names = run(diff().args(["--name-only", "-z", "--"]))?;
            let mut paths = std::str::from_utf8(&names)?.split_terminator('\0');
            let files = paths.by_ref().take(100).map(str::to_owned).collect();
            let mut child = diff().arg("--").stdout(Stdio::piped()).spawn()?;
            let mut bytes = Vec::new();
            let mut stream = child.stdout.take().context("missing Git diff")?;
            const LIMIT: usize = 96 * 1024;
            stream
                .by_ref()
                .take((LIMIT + 1) as u64)
                .read_to_end(&mut bytes)?;
            let truncated = bytes.len() > LIMIT || paths.next().is_some();
            if bytes.len() > LIMIT {
                let _ = child.kill();
            }
            let status = child.wait()?;
            ensure!(status.success() || bytes.len() > LIMIT, "Git diff failed");
            bytes.truncate(LIMIT);
            Ok((
                files,
                String::from_utf8_lossy(&bytes).into_owned(),
                truncated,
            ))
        })
        .await?
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn blank_group_can_publish_its_first_file() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let layer = Layer {
            #[cfg(unix)]
            bin: "/usr/bin/git".into(),
            #[cfg(windows)]
            bin: host::layerfs_bin()?,
            root: tmp.path().join("store"),
        };
        let seed = tmp.path().join("empty");
        std::fs::create_dir(&layer.root)?;
        std::fs::create_dir(&seed)?;
        let base = layer.init(&seed).await?;
        layer.fork("a", "agent-a").await?;
        std::fs::write(seed.join("README.md"), "hello")?;
        let draft = layer.apply("a", "agent-a", &base, &seed).await?;
        layer.publish("agent-a", &draft, &base).await?;
        Ok(())
    }

    #[tokio::test]
    async fn independent_drafts_publish_only_reviewed_descendants() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let layer = Layer {
            #[cfg(unix)]
            bin: "/usr/bin/git".into(),
            #[cfg(windows)]
            bin: host::layerfs_bin()?,
            root: tmp.path().join("private store"),
        };
        let seed = tmp.path().join("seed");
        std::fs::create_dir(&layer.root)?;
        std::fs::create_dir(&seed)?;
        let file = seed.join("示例 file.txt");
        std::fs::write(&file, "before\n")?;
        std::fs::write(seed.join("data.bin"), [0, 255, 13, 10])?;
        let base = layer.init(&seed).await?;
        for name in ["agent-A", "agent-a"] {
            layer.fork(name, name).await?;
        }
        assert_eq!(layer.heads().await?.len(), 3);
        std::fs::write(&file, "approved\n")?;
        let a = layer.apply("A", "agent-A", &base, &seed).await?;
        let (paths, diff, truncated) = layer.review(&base, &a).await?;
        assert!(!truncated && diff.contains("+approved"));
        assert_eq!(paths, ["示例 file.txt"]);
        assert!(layer.publish("agent-A", &base, &base).await.is_err());
        std::fs::write(&file, "other\n")?;
        let b = layer.apply("a", "agent-a", &base, &seed).await?;
        let main = layer.publish("agent-A", &a, &base).await?;
        assert!(layer.publish("agent-a", &b, &main).await.is_err());
        let dest = tmp.path().join("result");
        layer.export("main", &main, &dest).await?;
        assert_eq!(std::fs::read(dest.join("示例 file.txt"))?, b"approved\n");
        assert_eq!(std::fs::read(dest.join("data.bin"))?, [0, 255, 13, 10]);
        Ok(())
    }
}
