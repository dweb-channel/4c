//! Private per-Chet attachment storage.
//!
//! Files live under each Chet's own private state directory (`state/chet/attachments`
//! for the first Chet, `state/chets/<id>/attachments` for further Chets) so Chets
//! never share attachments with each other or with any Group.
use crate::HomeLayout;
use crate::chet_history::TextAttachment;
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// Matches the Group local upload limit (`MAX_LOCAL_UPLOAD_BYTES`).
pub const MAX_ATTACHMENT_BYTES: usize = 100 * 1024 * 1024;
pub const MAX_ATTACHMENTS_PER_INPUT: usize = 10;
pub const MAX_GROUPS_PER_INPUT: usize = 10;
pub const MAX_TITLE_BYTES: usize = 512;
pub const MAX_MIME_TYPE_BYTES: usize = 256;

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct StoredAttachment {
    pub path: String,
    pub bytes: u64,
    pub sha256: String,
}

fn chet_state_root(home: &HomeLayout) -> PathBuf {
    match home.chet() {
        Some(id) => crate::chets::state_dir(home, id),
        None => home.root().join("state").join("chet"),
    }
}

/// Private attachments directory for the scoped Chet.
#[must_use]
pub fn attachments_dir(home: &HomeLayout) -> PathBuf {
    chet_state_root(home).join("attachments")
}

/// Lowercase 64-char hex SHA-256 digest; forbids separators and traversal.
#[must_use]
pub fn valid_sha256(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || matches!(byte, b'a'..=b'f'))
}

/// Extract the content digest from a canonical `attachments/<sha256>` relative path.
#[must_use]
pub fn parse_attachment_path(path: &str) -> Option<&str> {
    path.strip_prefix("attachments/")
        .filter(|digest| valid_sha256(digest))
}

fn reject_symlink_if_present(path: &Path) -> io::Result<()> {
    match fs::symlink_metadata(path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid attachment directory",
                ));
            }
            Ok(())
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

fn ensure_safe_attachments_dir(home: &HomeLayout) -> io::Result<PathBuf> {
    let state_root = chet_state_root(home);
    reject_symlink_if_present(&state_root)?;
    let dir = state_root.join("attachments");
    reject_symlink_if_present(&dir)?;
    fs::create_dir_all(&dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700))?;
    }
    // Re-check after creation to reject symlink races.
    reject_symlink_if_present(&state_root)?;
    reject_symlink_if_present(&dir)?;
    Ok(dir)
}

pub struct ChetAttachmentUpload {
    file: tempfile::NamedTempFile,
    dir: PathBuf,
    hasher: Sha256,
    bytes: u64,
}

impl ChetAttachmentUpload {
    pub fn new(home: &HomeLayout) -> io::Result<Self> {
        let dir = ensure_safe_attachments_dir(home)?;
        Ok(Self {
            file: tempfile::NamedTempFile::new_in(&dir)?,
            dir,
            hasher: Sha256::new(),
            bytes: 0,
        })
    }

    pub fn write_chunk(&mut self, data: &[u8]) -> io::Result<()> {
        let next = self.bytes.saturating_add(data.len() as u64);
        if next > MAX_ATTACHMENT_BYTES as u64 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "attachment exceeds size limit",
            ));
        }
        self.file.write_all(data)?;
        self.hasher.update(data);
        self.bytes = next;
        Ok(())
    }

    #[must_use]
    pub fn bytes(&self) -> u64 {
        self.bytes
    }

    pub fn finish(self) -> io::Result<StoredAttachment> {
        self.file.as_file().sync_all()?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            self.file
                .as_file()
                .set_permissions(fs::Permissions::from_mode(0o600))?;
        }
        let digest = format!("{:x}", self.hasher.finalize());
        let target = self.dir.join(&digest);
        let check_existing = |path: &Path| -> io::Result<()> {
            let meta = fs::symlink_metadata(path)?;
            if meta.file_type().is_symlink() || !meta.is_file() {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid attachment path",
                ));
            }
            Ok(())
        };
        match fs::symlink_metadata(&target) {
            Ok(_) => check_existing(&target)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                if let Err(error) = self.file.persist_noclobber(&target) {
                    if error.error.kind() == io::ErrorKind::AlreadyExists {
                        check_existing(&target)?;
                    } else {
                        return Err(error.error);
                    }
                }
            }
            Err(error) => return Err(error),
        }
        Ok(StoredAttachment {
            path: format!("attachments/{digest}"),
            bytes: self.bytes,
            sha256: digest,
        })
    }
}

/// Resolve an attachment belonging to this Chet by either `<sha256>` or
/// `attachments/<sha256>`. Rejects path traversal and symlinks.
pub fn resolve(home: &HomeLayout, sha256_or_path: &str) -> io::Result<PathBuf> {
    let digest = if sha256_or_path.contains('/') || sha256_or_path.contains('\\') {
        parse_attachment_path(sha256_or_path)
    } else {
        valid_sha256(sha256_or_path).then_some(sha256_or_path)
    }
    .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid attachment path"))?;

    let state_root = chet_state_root(home);
    let state_meta = fs::symlink_metadata(&state_root)?;
    if state_meta.file_type().is_symlink() || !state_meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid attachment directory",
        ));
    }
    let dir = state_root.join("attachments");
    let dir_meta = fs::symlink_metadata(&dir)?;
    if dir_meta.file_type().is_symlink() || !dir_meta.is_dir() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid attachment directory",
        ));
    }
    let target = dir.join(digest);
    let target_meta = fs::symlink_metadata(&target)?;
    if target_meta.file_type().is_symlink() || !target_meta.is_file() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid attachment path",
        ));
    }
    let base = fs::canonicalize(&dir)?;
    let resolved = fs::canonicalize(&target)?;
    if resolved.parent() != Some(base.as_path()) || !resolved.starts_with(&base) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid attachment path",
        ));
    }
    Ok(resolved)
}

/// Verify that a submitted attachment belongs to this Chet and return a
/// normalized copy whose `path`, `bytes`, and `sha256` come from disk.
pub fn verify_owned(home: &HomeLayout, attachment: &TextAttachment) -> io::Result<TextAttachment> {
    let expected_digest = parse_attachment_path(&attachment.path)
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid attachment path"))?;
    let resolved = resolve(home, &attachment.path)?;
    let (actual_sha256, actual_bytes) = crate::blobs::digest_file(&resolved)?;
    if actual_sha256 != expected_digest {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "attachment digest mismatch",
        ));
    }
    if actual_bytes > MAX_ATTACHMENT_BYTES as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "attachment exceeds size limit",
        ));
    }
    let title = attachment.title.trim();
    if title.len() > MAX_TITLE_BYTES || title.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid attachment title",
        ));
    }
    let title = if title.is_empty() {
        "attachment".to_owned()
    } else {
        title.to_owned()
    };
    let mime_type = attachment.mime_type.trim();
    if mime_type.len() > MAX_MIME_TYPE_BYTES || mime_type.chars().any(char::is_control) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "invalid attachment mime_type",
        ));
    }
    let mime_type = if mime_type.is_empty() {
        "application/octet-stream".to_owned()
    } else {
        mime_type.to_owned()
    };
    Ok(TextAttachment {
        path: format!("attachments/{actual_sha256}"),
        title,
        mime_type,
        bytes: actual_bytes,
        sha256: actual_sha256,
    })
}

/// Remove all attachments stored for the scoped Chet without following symlinks.
pub fn remove_all(home: &HomeLayout) -> io::Result<()> {
    let dir = attachments_dir(home);
    match fs::symlink_metadata(&dir) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                fs::remove_file(&dir)
            } else {
                fs::remove_dir_all(&dir)
            }
        }
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_home() -> (tempfile::TempDir, HomeLayout) {
        let temp = tempfile::tempdir().expect("tempdir");
        let home = HomeLayout::from_path(temp.path().join("home")).expect("home");
        home.initialize().expect("init");
        (temp, home)
    }

    fn store_bytes(home: &HomeLayout, data: &[u8]) -> StoredAttachment {
        let mut upload = ChetAttachmentUpload::new(home).expect("upload");
        upload.write_chunk(data).expect("chunk");
        upload.finish().expect("finish")
    }

    #[test]
    fn attachments_are_isolated_per_chet_and_removed_when_chet_is_deleted() {
        let (_temp, home) = test_home();
        let ops = crate::chets::create(&home, "Ops", Default::default()).expect("ops");
        let dev = crate::chets::create(&home, "Dev", Default::default()).expect("dev");
        let ops_home = home.for_chet(&ops.id);
        let dev_home = home.for_chet(&dev.id);

        let first_file = store_bytes(&home, b"first chet bytes");
        let ops_file = store_bytes(&ops_home, b"ops chet bytes");

        assert!(resolve(&home, &first_file.sha256).is_ok());
        assert!(resolve(&ops_home, &first_file.sha256).is_err());
        assert!(resolve(&dev_home, &ops_file.sha256).is_err());
        assert!(resolve(&home, &ops_file.sha256).is_err());
        assert!(resolve(&ops_home, &ops_file.path).is_ok());

        crate::chets::remove(&home, &ops.id).expect("remove ops");
        assert!(!attachments_dir(&ops_home).exists());
        assert!(resolve(&home, &first_file.sha256).is_ok());
    }

    #[test]
    fn verify_owned_uses_server_bytes_and_sha256_and_rejects_traversal() {
        let (_temp, home) = test_home();
        let stored = store_bytes(&home, b"hello attachment");
        let claimed = TextAttachment {
            path: stored.path.clone(),
            title: "report.txt".into(),
            mime_type: "text/plain".into(),
            bytes: 999_999,
            sha256: "0".repeat(64),
        };
        let verified = verify_owned(&home, &claimed).expect("verify");
        assert_eq!(verified.bytes, b"hello attachment".len() as u64);
        assert_eq!(verified.sha256, stored.sha256);
        assert_eq!(verified.path, stored.path);

        for bad_path in [
            format!("../chet/attachments/{}", stored.sha256),
            format!("attachments/../{}", stored.sha256),
            format!("attachments/{}/extra", stored.sha256),
            stored.sha256.clone(),
            "attachments/not-a-sha".into(),
        ] {
            let bad = TextAttachment {
                path: bad_path.clone(),
                ..claimed.clone()
            };
            assert!(
                verify_owned(&home, &bad).is_err(),
                "should reject {bad_path}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_file_and_symlinked_directory() {
        let (temp, home) = test_home();
        let outside = temp.path().join("secret.txt");
        fs::write(&outside, b"top secret").expect("write outside");
        let digest = format!("{:x}", Sha256::digest(b"top secret"));
        let dir = attachments_dir(&home);
        fs::create_dir_all(&dir).expect("dir");
        std::os::unix::fs::symlink(&outside, dir.join(&digest)).expect("symlink file");

        assert_eq!(
            resolve(&home, &digest).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        let submitted = TextAttachment {
            path: format!("attachments/{digest}"),
            title: "secret.txt".into(),
            mime_type: "text/plain".into(),
            bytes: 10,
            sha256: digest.clone(),
        };
        assert_eq!(
            verify_owned(&home, &submitted).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );

        let ops = crate::chets::create(&home, "Ops", Default::default()).expect("ops");
        let ops_home = home.for_chet(&ops.id);
        let ext_dir = temp.path().join("ext_dir");
        fs::create_dir_all(&ext_dir).expect("ext_dir");
        fs::write(ext_dir.join(&digest), b"top secret").expect("write ext");
        std::os::unix::fs::symlink(&ext_dir, attachments_dir(&ops_home)).expect("symlink dir");
        assert_eq!(
            resolve(&ops_home, &digest).unwrap_err().kind(),
            io::ErrorKind::InvalidInput
        );
        assert!(ChetAttachmentUpload::new(&ops_home).is_err());

        // Deleting the Chet removes the symlink itself without deleting the external directory.
        remove_all(&ops_home).expect("remove_all");
        assert!(!attachments_dir(&ops_home).exists());
        assert!(ext_dir.join(&digest).is_file());
    }
}
