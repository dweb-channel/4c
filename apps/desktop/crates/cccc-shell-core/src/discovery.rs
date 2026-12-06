//! Discovery of the `cccc` executable used to start the daemon.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Where the selected `cccc` executable came from.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum BinarySource {
    /// Explicit `$CCCC_BIN` configuration.
    Environment,
    /// Bundled sidecar next to the shell executable.
    Sidecar,
    /// Per-user install at `~/.local/bin/cccc`.
    UserLocalBin,
    /// A `PATH` entry, or the bare executable name for OS `PATH` lookup.
    Path,
}

/// A discovered `cccc` executable and the rule that selected it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct DiscoveredBinary {
    /// Executable path or bare executable name.
    pub path: PathBuf,
    /// Discovery rule that selected `path`.
    pub source: BinarySource,
}

/// Inputs for [`discover_binary`].
///
/// Keeping environment values and filesystem existence outside the pure
/// discovery function makes the precedence order directly testable.
#[derive(Clone, Copy, Debug, Default)]
pub struct DiscoveryInputs<'a> {
    /// Value of `$CCCC_BIN`, when set.
    pub configured_binary: Option<&'a OsStr>,
    /// Path of the running shell executable, when known.
    pub shell_executable: Option<&'a Path>,
    /// User home directory, when known.
    pub home_dir: Option<&'a Path>,
    /// Value of `$PATH`, when set.
    pub path_env: Option<&'a OsStr>,
    /// Whether executable names should use the Windows `.exe` suffix.
    pub windows: bool,
}

/// Discover the `cccc` executable in the shell's documented order:
///
/// 1. `$CCCC_BIN`
/// 2. sidecar next to the shell executable
/// 3. `~/.local/bin/cccc`
/// 4. `PATH`
///
/// An explicit `$CCCC_BIN` is returned even when it does not exist, so a
/// misconfiguration is reported against the configured path instead of
/// silently starting a different daemon binary. When no `PATH` entry
/// contains the executable, the bare executable name is returned and the
/// operating system performs its normal lookup at spawn time.
pub fn discover_binary(
    inputs: &DiscoveryInputs<'_>,
    exists: impl Fn(&Path) -> bool,
) -> DiscoveredBinary {
    if let Some(configured) = inputs.configured_binary.filter(|value| !value.is_empty()) {
        return DiscoveredBinary {
            path: PathBuf::from(configured),
            source: BinarySource::Environment,
        };
    }

    let executable_name = executable_name(inputs.windows);

    if let Some(sidecar) = inputs
        .shell_executable
        .and_then(Path::parent)
        .map(|directory| directory.join(executable_name))
        .filter(|candidate| exists(candidate))
    {
        return DiscoveredBinary {
            path: sidecar,
            source: BinarySource::Sidecar,
        };
    }

    if let Some(user_local) = inputs
        .home_dir
        .map(|home| home.join(".local").join("bin").join(executable_name))
        .filter(|candidate| exists(candidate))
    {
        return DiscoveredBinary {
            path: user_local,
            source: BinarySource::UserLocalBin,
        };
    }

    if let Some(path_env) = inputs.path_env {
        for directory in std::env::split_paths(path_env) {
            let candidate = directory.join(executable_name);
            if exists(&candidate) {
                return DiscoveredBinary {
                    path: candidate,
                    source: BinarySource::Path,
                };
            }
        }
    }

    DiscoveredBinary {
        path: PathBuf::from(executable_name),
        source: BinarySource::Path,
    }
}

/// Discover the `cccc` executable from the current process environment.
pub fn discover_binary_from_env() -> DiscoveredBinary {
    let configured_binary = std::env::var_os("CCCC_BIN");
    let shell_executable = std::env::current_exe().ok();
    let home_dir = std::env::var_os("HOME")
        .filter(|value| !value.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|value| !value.is_empty()))
        .map(PathBuf::from);
    let path_env = std::env::var_os("PATH");

    let inputs = DiscoveryInputs {
        configured_binary: configured_binary.as_deref(),
        shell_executable: shell_executable.as_deref(),
        home_dir: home_dir.as_deref(),
        path_env: path_env.as_deref(),
        windows: cfg!(windows),
    };
    discover_binary(&inputs, |candidate| candidate.is_file())
}

fn executable_name(windows: bool) -> &'static str {
    if windows { "cccc.exe" } else { "cccc" }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::ffi::OsString;

    fn inputs<'a>(
        configured_binary: Option<&'a OsStr>,
        shell_executable: Option<&'a Path>,
        home_dir: Option<&'a Path>,
        path_env: Option<&'a OsStr>,
    ) -> DiscoveryInputs<'a> {
        DiscoveryInputs {
            configured_binary,
            shell_executable,
            home_dir,
            path_env,
            windows: false,
        }
    }

    #[test]
    fn configured_binary_wins_over_every_other_location() {
        let configured = OsString::from("/opt/custom/cccc");
        let shell = Path::new("/opt/4c/cccc-desktop");
        let home = Path::new("/home/tester");
        let path = OsString::from("/usr/local/bin:/usr/bin");
        let existing: HashSet<PathBuf> = [
            PathBuf::from("/opt/4c/cccc"),
            PathBuf::from("/home/tester/.local/bin/cccc"),
            PathBuf::from("/usr/local/bin/cccc"),
        ]
        .into_iter()
        .collect();

        let discovered = discover_binary(
            &inputs(
                Some(configured.as_os_str()),
                Some(shell),
                Some(home),
                Some(path.as_os_str()),
            ),
            |candidate| existing.contains(candidate),
        );

        assert_eq!(discovered.path, PathBuf::from("/opt/custom/cccc"));
        assert_eq!(discovered.source, BinarySource::Environment);
    }

    #[test]
    fn configured_binary_is_not_silently_replaced_when_missing() {
        let configured = OsString::from("/missing/cccc");
        let shell = Path::new("/opt/4c/cccc-desktop");
        let existing: HashSet<PathBuf> = [PathBuf::from("/opt/4c/cccc")].into_iter().collect();

        let discovered = discover_binary(
            &inputs(Some(configured.as_os_str()), Some(shell), None, None),
            |candidate| existing.contains(candidate),
        );

        assert_eq!(discovered.path, PathBuf::from("/missing/cccc"));
        assert_eq!(discovered.source, BinarySource::Environment);
    }

    #[test]
    fn empty_configured_binary_is_ignored() {
        let configured = OsString::new();
        let shell = Path::new("/opt/4c/cccc-desktop");
        let existing: HashSet<PathBuf> = [PathBuf::from("/opt/4c/cccc")].into_iter().collect();

        let discovered = discover_binary(
            &inputs(Some(configured.as_os_str()), Some(shell), None, None),
            |candidate| existing.contains(candidate),
        );

        assert_eq!(discovered.path, PathBuf::from("/opt/4c/cccc"));
        assert_eq!(discovered.source, BinarySource::Sidecar);
    }

    #[test]
    fn sidecar_wins_over_user_local_bin_and_path() {
        let shell = Path::new("/opt/4c/cccc-desktop");
        let home = Path::new("/home/tester");
        let path = OsString::from("/usr/local/bin");
        let existing: HashSet<PathBuf> = [
            PathBuf::from("/opt/4c/cccc"),
            PathBuf::from("/home/tester/.local/bin/cccc"),
            PathBuf::from("/usr/local/bin/cccc"),
        ]
        .into_iter()
        .collect();

        let discovered = discover_binary(
            &inputs(None, Some(shell), Some(home), Some(path.as_os_str())),
            |candidate| existing.contains(candidate),
        );

        assert_eq!(discovered.path, PathBuf::from("/opt/4c/cccc"));
        assert_eq!(discovered.source, BinarySource::Sidecar);
    }

    #[test]
    fn user_local_bin_wins_over_path_when_sidecar_is_missing() {
        let shell = Path::new("/opt/4c/cccc-desktop");
        let home = Path::new("/home/tester");
        let path = OsString::from("/usr/local/bin");
        let existing: HashSet<PathBuf> = [
            PathBuf::from("/home/tester/.local/bin/cccc"),
            PathBuf::from("/usr/local/bin/cccc"),
        ]
        .into_iter()
        .collect();

        let discovered = discover_binary(
            &inputs(None, Some(shell), Some(home), Some(path.as_os_str())),
            |candidate| existing.contains(candidate),
        );

        assert_eq!(
            discovered.path,
            PathBuf::from("/home/tester/.local/bin/cccc")
        );
        assert_eq!(discovered.source, BinarySource::UserLocalBin);
    }

    #[test]
    fn path_entries_are_searched_in_order() {
        let path =
            std::env::join_paths(["/opt/first", "/opt/second"]).expect("join test PATH entries");
        let existing: HashSet<PathBuf> = [
            PathBuf::from("/opt/first/cccc"),
            PathBuf::from("/opt/second/cccc"),
        ]
        .into_iter()
        .collect();

        let discovered = discover_binary(
            &inputs(None, None, None, Some(path.as_os_str())),
            |candidate| existing.contains(candidate),
        );

        assert_eq!(discovered.path, PathBuf::from("/opt/first/cccc"));
        assert_eq!(discovered.source, BinarySource::Path);
    }

    #[test]
    fn bare_name_is_returned_when_no_candidate_exists() {
        let shell = Path::new("/opt/4c/cccc-desktop");
        let home = Path::new("/home/tester");
        let path = OsString::from("/usr/local/bin");

        let discovered = discover_binary(
            &inputs(None, Some(shell), Some(home), Some(path.as_os_str())),
            |_| false,
        );

        assert_eq!(discovered.path, PathBuf::from("cccc"));
        assert_eq!(discovered.source, BinarySource::Path);
    }

    #[test]
    fn windows_candidates_use_exe_suffix() {
        let shell = Path::new("/opt/4c/cccc-desktop.exe");
        let existing: HashSet<PathBuf> = [PathBuf::from("/opt/4c/cccc.exe")].into_iter().collect();
        let inputs = DiscoveryInputs {
            shell_executable: Some(shell),
            windows: true,
            ..DiscoveryInputs::default()
        };

        let discovered = discover_binary(&inputs, |candidate| existing.contains(candidate));

        assert_eq!(discovered.path, PathBuf::from("/opt/4c/cccc.exe"));
        assert_eq!(discovered.source, BinarySource::Sidecar);
    }
}
