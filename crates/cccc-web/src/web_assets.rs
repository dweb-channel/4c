use std::borrow::Cow;
use std::ffi::OsStr;
use std::path::{Component, Path, PathBuf};
use std::sync::OnceLock;

use sha2::{Digest, Sha256};

use crate::WebAssets;

const ENV_WEB_DIST_DIR: &str = "CCCC_WEB_DIST_DIR";
const ENV_WEB_EMBED_ONLY: &str = "CCCC_WEB_EMBED_ONLY";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WebAssetsInfo {
    pub assets_id: String,
    pub entry_script: String,
}

fn env_flag_enabled(value: Option<&OsStr>) -> bool {
    value
        .and_then(|v| v.to_str())
        .map(|s| s.trim().to_ascii_lowercase())
        .is_some_and(|s| matches!(s.as_str(), "1" | "true" | "yes" | "on"))
}

/// 解析开发态/环境变量指定的磁盘前端目录：
/// 1. `CCCC_WEB_EMBED_ONLY` 为真时强制使用内嵌 `rust-embed`；
/// 2. 显式设置 `CCCC_WEB_DIST_DIR` 且目录下存在 `index.html` 时启用磁盘直读；
/// 3. 仅在 `debug_assertions` 且未设置 `CCCC_WEB_DIST_DIR` 时，若当前目录存在 `./web/dist/index.html` 则自动启用；
/// 4. 生产 `release` 构建未设置环境变量时恒返回 `None`，保持单二进制行为不变。
fn resolve_disk_dir_from(
    embed_only: bool,
    env_dist_dir: Option<&Path>,
    cwd_web_dist: &Path,
    is_debug: bool,
) -> Option<PathBuf> {
    if embed_only {
        return None;
    }
    if let Some(dir) = env_dist_dir
        && !dir.as_os_str().is_empty()
    {
        return dir.join("index.html").is_file().then(|| dir.to_path_buf());
    }
    if is_debug && cwd_web_dist.join("index.html").is_file() {
        return Some(cwd_web_dist.to_path_buf());
    }
    None
}

pub(crate) fn active_disk_dir() -> Option<PathBuf> {
    let embed_only = env_flag_enabled(std::env::var_os(ENV_WEB_EMBED_ONLY).as_deref());
    let env_dist_dir = std::env::var_os(ENV_WEB_DIST_DIR).map(PathBuf::from);
    resolve_disk_dir_from(
        embed_only,
        env_dist_dir.as_deref(),
        Path::new("web/dist"),
        cfg!(debug_assertions),
    )
}

/// 检查请求路径是否包含路径穿越、反斜杠、空字节或百分号编码穿越片段。
pub(crate) fn is_unsafe_asset_path(path: &str) -> bool {
    if path.contains('\0') || path.contains('\\') {
        return true;
    }
    let lower = path.to_ascii_lowercase();
    if lower.contains("%2e")
        || lower.contains("%2f")
        || lower.contains("%5c")
        || lower.contains("%00")
    {
        return true;
    }
    Path::new(path)
        .components()
        .any(|component| !matches!(component, Component::Normal(_)))
}

/// 从磁盘目录安全读取静态资源：同时校验路径片段与 `canonicalize` 前缀，阻断 `..` 与符号链接逃逸。
pub(crate) fn read_disk_asset(root: &Path, path: &str) -> Option<Vec<u8>> {
    if path.is_empty() || is_unsafe_asset_path(path) {
        return None;
    }
    let canonical_root = std::fs::canonicalize(root).ok()?;
    let canonical_candidate = std::fs::canonicalize(canonical_root.join(path)).ok()?;
    if !canonical_candidate.starts_with(&canonical_root) || !canonical_candidate.is_file() {
        return None;
    }
    std::fs::read(&canonical_candidate).ok()
}

/// 统一资源读取入口；返回 `(字节内容, 是否来自磁盘直读)`。
pub(crate) fn get_asset(path: &str) -> Option<(Cow<'static, [u8]>, bool)> {
    if is_unsafe_asset_path(path) {
        return None;
    }
    if let Some(dir) = active_disk_dir() {
        return read_disk_asset(&dir, path).map(|bytes| (Cow::Owned(bytes), true));
    }
    WebAssets::get(path).map(|file| (file.data, false))
}

fn collect_disk_asset_names(
    canonical_root: &Path,
    current_dir: &Path,
    out: &mut Vec<String>,
) -> Option<()> {
    let entries = std::fs::read_dir(current_dir).ok()?;
    for entry in entries.flatten() {
        let file_type = match entry.file_type() {
            Ok(ft) => ft,
            Err(_) => continue,
        };
        let entry_path = entry.path();
        if file_type.is_dir() {
            collect_disk_asset_names(canonical_root, &entry_path, out)?;
        } else if file_type.is_file() || file_type.is_symlink() {
            let Ok(canonical_file) = std::fs::canonicalize(&entry_path) else {
                continue;
            };
            if !canonical_file.starts_with(canonical_root) || !canonical_file.is_file() {
                continue;
            }
            let Ok(rel) = entry_path.strip_prefix(canonical_root) else {
                continue;
            };
            let parts: Vec<&str> = rel
                .components()
                .filter_map(|c| match c {
                    Component::Normal(seg) => seg.to_str(),
                    _ => None,
                })
                .collect();
            if !parts.is_empty() {
                out.push(parts.join("/"));
            }
        }
    }
    Some(())
}

fn inspect_disk_dir(root: &Path) -> Option<WebAssetsInfo> {
    let canonical_root = std::fs::canonicalize(root).ok()?;
    let index = read_disk_asset(&canonical_root, "index.html")?;
    let mut names = Vec::new();
    collect_disk_asset_names(&canonical_root, &canonical_root, &mut names)?;
    inspect_assets(&index, names, |name| {
        read_disk_asset(&canonical_root, name).map(Cow::Owned)
    })
}

/// Inspect the same asset source as the HTTP handler. Embedded data is immutable;
/// disk-backed debug assets can change without restarting or recompiling Rust.
/// Unavailable assets produce no identity, never a stale compile-time fallback.
pub fn web_assets_info() -> Option<WebAssetsInfo> {
    if let Some(dir) = active_disk_dir() {
        return inspect_disk_dir(&dir);
    }
    let index = WebAssets::get("index.html")?;
    let inspect = || {
        inspect_assets(
            &index.data,
            WebAssets::iter().map(|name| name.into_owned()).collect(),
            |name| WebAssets::get(name).map(|file| file.data),
        )
    };
    if matches!(index.data, Cow::Borrowed(_)) {
        static INFO: OnceLock<Option<WebAssetsInfo>> = OnceLock::new();
        INFO.get_or_init(inspect).clone()
    } else {
        inspect()
    }
}

fn inspect_assets(
    index: &[u8],
    mut names: Vec<String>,
    read: impl Fn(&str) -> Option<Cow<'static, [u8]>>,
) -> Option<WebAssetsInfo> {
    let html = String::from_utf8_lossy(index);
    let entry_script = html
        .split("<script")
        .skip(1)
        .find_map(|script| {
            let tag = script.split('>').next()?;
            if !tag.contains("type=\"module\"") {
                return None;
            }
            tag.split("src=\"").nth(1)?.split('"').next()
        })
        .unwrap_or("")
        .to_owned();
    names.sort();
    let mut hash = Sha256::new();
    for name in names {
        // Use the same index bytes for the fingerprint and the entry identity.
        let bytes = if name == "index.html" {
            Cow::Borrowed(index)
        } else {
            read(&name)?
        };
        hash.update((name.len() as u64).to_le_bytes());
        hash.update(name.as_bytes());
        hash.update((bytes.len() as u64).to_le_bytes());
        hash.update(&bytes);
    }
    Some(WebAssetsInfo {
        assets_id: format!("{:x}", hash.finalize()),
        entry_script,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_dir_resolution_respects_embed_only_env_and_release_defaults() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dist = tmp.path().join("dist");
        let cwd_dist = tmp.path().join("cwd_dist");
        std::fs::create_dir_all(&dist).expect("create dist");
        std::fs::create_dir_all(&cwd_dist).expect("create cwd_dist");
        std::fs::write(dist.join("index.html"), "<html>env</html>").expect("write env index");
        std::fs::write(cwd_dist.join("index.html"), "<html>cwd</html>").expect("write cwd index");

        // 生产 release 且未设环境变量时保持纯内嵌（不自动读 ./web/dist）
        assert_eq!(resolve_disk_dir_from(false, None, &cwd_dist, false), None);
        // debug 下未设环境变量时自动命中 ./web/dist
        assert_eq!(
            resolve_disk_dir_from(false, None, &cwd_dist, true),
            Some(cwd_dist.clone())
        );
        // 显式设 CCCC_WEB_DIST_DIR 时，release 与 debug 均可启用磁盘直读
        assert_eq!(
            resolve_disk_dir_from(false, Some(&dist), &cwd_dist, false),
            Some(dist.clone())
        );
        // CCCC_WEB_EMBED_ONLY=1 强制走内嵌
        assert_eq!(
            resolve_disk_dir_from(true, Some(&dist), &cwd_dist, true),
            None
        );
    }

    #[test]
    fn disk_asset_reads_live_updates_and_blocks_path_traversal_and_symlinks() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dist = tmp.path().join("dist");
        let assets = dist.join("assets");
        std::fs::create_dir_all(&assets).expect("create assets");

        let secret = tmp.path().join("secret.txt");
        std::fs::write(&secret, "top-secret").expect("write secret");
        std::fs::write(
            dist.join("index.html"),
            r#"<!doctype html><script type="module" src="/ui/assets/app-v1.js"></script>"#,
        )
        .expect("write index v1");
        std::fs::write(assets.join("app-v1.js"), "console.log('v1');").expect("write js v1");

        // 磁盘直读命中且能实时感知更新
        assert_eq!(
            read_disk_asset(&dist, "assets/app-v1.js").as_deref(),
            Some(b"console.log('v1');".as_slice())
        );
        let info_v1 = inspect_disk_dir(&dist).expect("inspect v1");
        assert_eq!(info_v1.entry_script, "/ui/assets/app-v1.js");

        std::fs::write(
            dist.join("index.html"),
            r#"<!doctype html><script type="module" src="/ui/assets/app-v2.js"></script>"#,
        )
        .expect("write index v2");
        let info_v2 = inspect_disk_dir(&dist).expect("inspect v2");
        assert_eq!(info_v2.entry_script, "/ui/assets/app-v2.js");
        assert_ne!(info_v1.assets_id, info_v2.assets_id);

        // 路径穿越全部拒绝
        for bad in [
            "../secret.txt",
            "assets/../../secret.txt",
            "assets/%2e%2e/%2e%2e/secret.txt",
            r"..\secret.txt",
            "/etc/passwd",
        ] {
            assert!(is_unsafe_asset_path(bad), "expected unsafe: {bad}");
            assert_eq!(read_disk_asset(&dist, bad), None, "must block: {bad}");
        }

        // 指向目录外的符号链接也必须拒绝
        #[cfg(unix)]
        {
            let link_path = dist.join("leak.txt");
            std::os::unix::fs::symlink(&secret, &link_path).expect("create symlink");
            assert_eq!(read_disk_asset(&dist, "leak.txt"), None);
        }
    }
}
