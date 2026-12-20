//! The release binary is the only source of executable bytes. Installation is
//! lazy, and nothing from a joined workspace participates in tool discovery.
use anyhow::{Context, Result, ensure};
use rustix::fs::{Mode, OFlags, open};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, Permissions},
    io::{self, Write},
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::{LazyLock, Mutex},
};

static BINARY: &[u8] = include_bytes!(env!("CCCC_BUNDLED_LAYERFS"));
static NAME: LazyLock<String> = LazyLock::new(|| format!("layerfs-{:x}", Sha256::digest(BINARY)));

fn directory(path: &Path, private: bool) -> Result<()> {
    if let Err(error) = fs::DirBuilder::new().mode(0o700).create(path)
        && error.kind() != io::ErrorKind::AlreadyExists
    {
        return Err(error.into());
    }
    let meta = path.symlink_metadata()?;
    ensure!(
        meta.is_dir()
            && meta.uid() == rustix::process::geteuid().as_raw()
            && meta.mode() & (if private { 0o077 } else { 0o022 }) == 0,
        "unsafe LayerFS tool directory"
    );
    Ok(())
}

#[derive(PartialEq, Eq)]
struct Stamp(u64, u64, i64, i64);

fn stamp(meta: fs::Metadata) -> Result<Stamp> {
    ensure!(
        meta.is_file()
            && meta.uid() == rustix::process::geteuid().as_raw()
            && meta.nlink() == 1
            && meta.mode() & 0o7777 == 0o500
            && meta.len() == BINARY.len() as u64,
        "invalid cached LayerFS executable"
    );
    Ok(Stamp(
        meta.dev(),
        meta.ino(),
        meta.ctime(),
        meta.ctime_nsec(),
    ))
}

pub(super) fn install(home: &Path) -> Result<PathBuf> {
    // Verify a pre-existing file once per process. Later checks pin the
    // inode and change time, rejecting edits as well as replacements.
    static VERIFIED: Mutex<Option<(PathBuf, Stamp)>> = Mutex::new(None);
    let mut verified = VERIFIED
        .lock()
        .map_err(|_| anyhow::anyhow!("LayerFS installer unavailable"))?;
    let home = home.canonicalize()?;
    let state = home.join("state");
    let tools = state.join("tools");
    directory(&home, false)?;
    directory(&state, false)?;
    directory(&tools, true)?;
    let path = tools.join(NAME.as_str());
    if let Some((old, id)) = verified.as_ref()
        && old == &path
    {
        ensure!(
            *id == stamp(path.symlink_metadata()?)?,
            "cached LayerFS changed"
        );
        return Ok(path);
    }
    let notice = tools.join("LICENSE-LayerFS");
    if !notice.try_exists()? {
        let mut tmp = tempfile::NamedTempFile::new_in(&tools)?;
        tmp.write_all(include_bytes!("LICENSE-LayerFS"))?;
        if let Err(error) = tmp.persist_noclobber(&notice)
            && error.error.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(error.error.into());
        }
    }
    if !path.try_exists()? {
        let mut tmp = tempfile::NamedTempFile::new_in(&tools)?;
        tmp.write_all(BINARY)?;
        tmp.as_file()
            .set_permissions(Permissions::from_mode(0o500))?;
        tmp.as_file().sync_all()?;
        if let Err(error) = tmp.persist_noclobber(&path)
            && error.error.kind() != io::ErrorKind::AlreadyExists
        {
            return Err(error.error.into());
        }
    }
    let mut file = File::from(
        open(
            &path,
            OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        )
        .context("open bundled LayerFS")?,
    );
    let id = stamp(file.metadata()?)?;
    let mut digest = Sha256::new();
    io::copy(&mut file, &mut digest)?;
    ensure!(
        format!("layerfs-{:x}", digest.finalize()) == *NAME
            && id == stamp(path.symlink_metadata()?)?,
        "cached LayerFS verification failed"
    );
    *verified = Some((path.clone(), id));
    Ok(path)
}
