use cccc_contracts::ActorRuntime;
use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Debug)]
pub(super) struct Output {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

pub(super) fn run(
    command: &[String],
    cwd: &Path,
    env: &BTreeMap<String, String>,
    timeout: Duration,
    cccc: &Path,
) -> io::Result<Output> {
    let (program, args) = command
        .split_first()
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "empty MCP command"))?;
    let inherited_path = std::env::var_os("PATH");
    let search_path = cccc_runtime::launch_env_value(env, "PATH")
        .map(OsStr::new)
        .or(inherited_path.as_deref());
    let program = cccc_core::runtime_mcp::find_program_in(program, search_path, cwd)
        .or_else(|| {
            super::super::codex_mcp::resolve_beside_cccc(ActorRuntime::Custom, program, cccc)
        })
        .unwrap_or_else(|| PathBuf::from(program));
    let mut process = cccc_runtime::background_command(program);
    process.args(args).current_dir(cwd).envs(env);
    let output = cccc_runtime::capture_command_blocking(&mut process, None, timeout, 2_000_000)?;
    if output.stdout_truncated || output.stderr_truncated {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "MCP command output exceeds 2000000 bytes per stream",
        ));
    }
    Ok(Output {
        code: output.status.code().unwrap_or(-1),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}
