use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use cccc_contracts::{Actor, ActorRuntime, RuntimeMode, utc_now};
use cccc_core::{GroupDoc, HomeLayout};
use serde_json::Map;
use tracing::Instrument;

use super::{Key, StartGuard, sessions, stop_locked};
use crate::ops::codex_voice_analyst::{
    ActorLaunchConfig, AnalystSession, is_bare_runtime_program, lifecycle_timing,
};
use crate::ops::local_headless::{
    HeadlessStatus, Session, managed_reader, poisoned, provider_cli, run_managed_launch,
};

/// What a managed launch prepares before it starts the provider: the adapter's
/// configuration, the values its journal must redact and the program to run.
/// A resume precheck builds the same thing without starting anything.
struct ManagedLaunch {
    config: ActorLaunchConfig,
    private_values: Vec<String>,
    preferred_executable: Option<PathBuf>,
}

pub(super) fn start_managed_agent(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    key: Key,
) -> io::Result<()> {
    let cwd = working_directory(group, actor)?;
    match launch_managed(home, group, actor, &cwd) {
        Ok(app) => attach_managed(home, group, actor, key, cwd, app),
        Err(refusal) if crate::ops::local_headless::workspace_trust::refused(actor, &refusal) => {
            crate::ops::local_headless::workspace_trust::prompt(
                home, group, actor, key, cwd, refusal,
            )
        }
        Err(refusal) if crate::ops::local_headless::hermes_setup::needed(actor, &refusal) => {
            crate::ops::local_headless::hermes_setup::open(home, group, actor, key, cwd, refusal)
        }
        Err(error) => Err(error),
    }
}

pub(in crate::ops::local_headless) fn launch_managed(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    cwd: &Path,
) -> io::Result<AnalystSession> {
    let instruction_snapshot = crate::ops::instruction_files::Snapshot::read(cwd);
    let inherited = crate::session_owner::launch_environment(&group.group_id, &actor.id);
    let ManagedLaunch {
        config,
        private_values,
        preferred_executable,
    } = managed_launch_config(home, group, actor, cwd, inherited)?;
    // Each launch reads the resume setting its controller sent, not the
    // owner's cleared process environment.
    let resume = crate::ops::actor_resume_enabled(&group.group_id, &actor.id);
    let launch_home = home.clone();
    let app = run_managed_launch(
        crate::ops::LAUNCH_RESUME
            .scope(resume, async move {
                AnalystSession::launch_actor_with_diagnostics(
                    &launch_home,
                    config,
                    &private_values,
                    preferred_executable.as_deref(),
                )
                .await
            })
            .instrument(tracing::info_span!(
                "actor_runtime_start", group_id = %group.group_id, actor_id = %actor.id
            )),
    )?;
    if let Some(snapshot) = instruction_snapshot {
        crate::ops::instruction_files::record(
            home,
            &group.group_id,
            actor,
            &format!("headless:{}", app.generation()),
            snapshot,
        );
    }
    Ok(app)
}

/// Builds a managed launch from the environment the owner holds for this
/// member (`inherited`), or this process's when there is none.
/// The launch configuration as far as it is known before anything is
/// written: what a resume precheck compares. A launch then resolves the
/// program and adds the CCCC program and its PATH entry.
fn launch_config_view(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    cwd: &Path,
    inherited: Option<BTreeMap<String, String>>,
) -> (ActorLaunchConfig, bool) {
    let (mut env, inherit_process_path) = managed_launch_environment(actor, inherited);
    crate::ops::actor_runtime::set_member_identity(&mut env, home, group, actor);
    let mut config = ActorLaunchConfig {
        // Members inherit the controller's host environment; only what the
        // member's own configuration sets decides whether it may resume.
        member_environment: actor.env.clone(),
        workdir: cwd.to_path_buf(),
        group_id: group.group_id.clone(),
        actor_id: actor.id.clone(),
        runtime: actor.runtime,
        runtime_mode: actor.runtime_mode,
        // Kimi's ACP adapter must distinguish the inherited command from an
        // explicit override when matching an existing conversation.
        command: if actor.runtime == ActorRuntime::Kimi {
            actor.command.clone()
        } else {
            provider_cli::base_command(actor)
        },
        environment: env,
    };
    if actor.runtime == ActorRuntime::AcpPlugin
        && !actor.acp_plugin_id.is_empty()
        && let Ok(spec) = cccc_core::acp_plugins::load_plugin(home, &actor.acp_plugin_id)
    {
        if config.command.is_empty() {
            config.command = spec.command;
        }
        for (k, v) in spec.env {
            config.environment.entry(k).or_insert(v);
        }
    }
    (config, inherit_process_path)
}

/// The configuration a managed launch of `actor`, as prepared for launch,
/// would compare with its saved conversation, built without writing
/// anything. The controller's host environment stands in for what a session
/// owner would receive with the Start. With it, whether that launch looks up
/// programs in the process `PATH`.
pub(crate) fn precheck_config(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    cwd: &Path,
) -> (ActorLaunchConfig, bool) {
    let inherited = crate::ops::actor_runtime::managed_inherited_environment(home, actor);
    launch_config_view(home, group, actor, cwd, inherited)
}

/// The app-server command a managed Codex launch of `actor` runs, built from
/// its precheck configuration without writing anything, for a record saved
/// before the parts were kept. `None` when only the launch can find the
/// program, beside the CCCC executable.
pub(crate) fn legacy_codex_server(
    actor: &Actor,
    config: &ActorLaunchConfig,
    inherit_process_path: bool,
) -> Option<Vec<String>> {
    let executable = match find_executable(
        actor,
        &config.environment,
        &config.workdir,
        inherit_process_path,
    ) {
        (None, Some(_)) => return None,
        (executable, _) => executable,
    };
    crate::ops::codex_voice_analyst::codex_app_server_command(
        &config.command,
        &config.environment,
        executable.as_deref(),
    )
    .ok()
}

/// What a managed launch finds before it configures anything: the program in
/// the launch environment, and a bare program it then looks for beside CCCC
/// when that lookup finds nothing.
fn find_executable(
    actor: &Actor,
    env: &BTreeMap<String, String>,
    cwd: &Path,
    inherit_process_path: bool,
) -> (Option<PathBuf>, Option<String>) {
    let base_command = provider_cli::base_command(actor);
    let uses_acp = crate::ops::actor_runtime::uses_acp_launch(actor);
    let program = base_command.first().map(String::as_str);
    let managed_program = program
        .map(str::trim)
        .filter(|program| !uses_acp && is_bare_runtime_program(program));
    // The configured command and the environment given to the adapter still
    // identify the receipt. Resolve only the actual program before MCP setup.
    let lookup_program = if uses_acp { program } else { managed_program };
    let preferred = lookup_program
        // An absent PATH in a captured controller environment is intentional.
        .filter(|_| inherit_process_path || env.contains_key("PATH"))
        .and_then(|program| {
            cccc_runtime::resolve_launch_executable(actor.runtime, program, env, cwd)
        });
    (preferred, managed_program.map(str::to_owned))
}

fn managed_launch_config(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    cwd: &Path,
    inherited: Option<BTreeMap<String, String>>,
) -> io::Result<ManagedLaunch> {
    let (mut config, inherit_process_path) = launch_config_view(home, group, actor, cwd, inherited);
    let env = &mut config.environment;
    let (preferred_executable, managed_program) =
        find_executable(actor, env, cwd, inherit_process_path);
    let cccc = crate::ops::codex_mcp::configure_actor_cli_with_process_path(
        home,
        env,
        inherit_process_path,
    )?;
    let preferred_executable = match (preferred_executable, managed_program) {
        (None, Some(program)) => Some(
            cccc.and_then(|cccc| {
                if cfg!(target_os = "linux") {
                    return crate::ops::codex_mcp::resolve_beside_cccc(
                        actor.runtime,
                        &program,
                        &cccc,
                    );
                }
                let beside = cccc.parent()?.join(&program);
                cccc_runtime::resolve_launch_executable(actor.runtime, beside.to_str()?, env, cwd)
            })
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    format!("runtime executable is not installed or not in PATH: {program}"),
                )
            })?,
        ),
        (preferred, _) => preferred,
    };
    let private_values = managed_private_values(actor, env);
    Ok(ManagedLaunch {
        config,
        private_values,
        preferred_executable,
    })
}

fn managed_launch_environment(
    actor: &Actor,
    inherited: Option<BTreeMap<String, String>>,
) -> (BTreeMap<String, String>, bool) {
    let Some(mut inherited) = inherited else {
        return (actor.env.clone(), true);
    };
    if actor.runtime == ActorRuntime::Claude && actor.runtime_mode != RuntimeMode::Structured {
        // Agent View merges the rest through its own environment allowlist.
        let mut env = actor.env.clone();
        if let Some(path) = inherited.remove("PATH") {
            env.entry("PATH".into()).or_insert(path);
        }
        (env, false)
    } else {
        inherited.extend(actor.env.clone());
        (inherited, false)
    }
}

fn managed_private_values(actor: &Actor, environment: &BTreeMap<String, String>) -> Vec<String> {
    // The provider inherits this process's environment besides the one it was given.
    crate::ops::local_headless::output::journal_private_values(
        &actor.env,
        environment,
        cccc_runtime::unicode_environment(),
    )
}

pub(in crate::ops::local_headless) fn attach_managed(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    key: Key,
    cwd: PathBuf,
    app: AnalystSession,
) -> io::Result<()> {
    let journal_private = managed_private_values(actor, &app.tui_environment());
    attach_with_diagnostics(home, group, actor, key, cwd, app, journal_private)
}

/// DeepSeek already carries its complete environment, including the controller's
/// inherited values. Only the member's own secrets and sensitive host values
/// should participate in diagnostic redaction.
pub(crate) fn start_deepseek(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    cwd: PathBuf,
    mut private_values: Vec<String>,
) -> io::Result<()> {
    let key = (group.group_id.clone(), actor.id.clone());
    let _guard = StartGuard::acquire(&key)?;
    stop_locked(&key)?;
    let snapshot = crate::ops::instruction_files::Snapshot::read(&cwd);
    let generation = uuid::Uuid::new_v4().simple().to_string();
    let (launch, env) =
        crate::ops::deepseek_runtime::prepare(home, group, actor, &cwd, &generation)?;
    private_values.extend(crate::ops::local_headless::output::journal_private_values(
        &BTreeMap::new(),
        &env,
        cccc_runtime::unicode_environment(),
    ));
    private_values.retain(|value| !value.is_empty());
    private_values.sort_by(|a, b| b.len().cmp(&a.len()).then(a.cmp(b)));
    private_values.dedup();
    let policy = crate::ops::deepseek_runtime::Policy {
        home: home.clone(),
        group_id: group.group_id.clone(),
        actor_id: actor.id.clone(),
        created_at: actor.created_at.clone(),
        pinned: cccc_runtime::deepseek_managed_command(&actor.command),
    };
    let app = run_managed_launch(AnalystSession::launch_deepseek(
        launch,
        env,
        generation.clone(),
        policy,
        private_values.clone(),
    ))?;
    if let Some(snapshot) = snapshot {
        crate::ops::instruction_files::record(
            home,
            &group.group_id,
            actor,
            &format!("headless:{generation}"),
            snapshot,
        );
    }
    attach_with_diagnostics(home, group, actor, key, cwd, app, private_values)
}

fn attach_with_diagnostics(
    home: &HomeLayout,
    group: &GroupDoc,
    actor: &Actor,
    key: Key,
    cwd: PathBuf,
    app: AnalystSession,
    journal_private: Vec<String>,
) -> io::Result<()> {
    let app = Arc::new(app);
    let workspace = crate::ops::actor_runtime::LaunchWorkspace::capture(group, actor, &cwd);
    let scope = workspace.clone().for_actor(actor);
    let prompt = crate::ops::actor_runtime::launch_prompt(home, group, actor, scope.as_ref());
    let usage_scope_key =
        crate::ops::usage_limits::actor_account_scope(home, &group.group_id, actor, actor.runtime);
    let item = Arc::new(Session {
        home: home.clone(),
        group_id: group.group_id.clone(),
        actor_id: actor.id.clone(),
        usage_scope_key,
        workspace,
        managed: Arc::clone(&app),
        has_terminal: AtomicBool::new(false),
        viewer: Mutex::new(app.has_native_tui().then(|| {
            crate::ops::local_headless::ViewerLaunch {
                command: app.actor_tui_command(),
                env: app.tui_environment(),
                cwd: cwd.clone(),
                submit: actor.submit,
                confirmed_input: None,
            }
        })),
        status: Mutex::new(HeadlessStatus {
            status: "idle".into(),
            task_id: None,
            updated_at: utc_now(),
            pid: app.process_id(),
            reason: None,
        }),
        stopped: AtomicBool::new(false),
        stop_lock: Mutex::new(()),
        startup_prompt: Mutex::new(Some(prompt)),
        delivery_sources: Mutex::new(Default::default()),
        active_turn: Mutex::new(None),
        journal_private,
    });
    if let Err(error) = managed_reader::spawn(Arc::clone(&item), app.subscribe()) {
        return Err(cleanup_failed_start(&item, error));
    }
    if app.has_native_tui() {
        let terminal =
            match lifecycle_timing::run_sync("runtime.terminal_attach", || item.open_viewer()) {
                Ok(status) => status,
                Err(error) => {
                    return Err(cleanup_failed_start(&item, error));
                }
            };
        item.attach_terminal(terminal.pid);
    }
    if item.managed.runtime() == ActorRuntime::Deepseek
        && let Err(error) = cccc_core::deepseek_restart_gate::record_running_generation(
            home,
            &group.group_id,
            &actor.id,
            &actor.created_at,
            item.managed.generation(),
        )
    {
        return Err(cleanup_failed_start(&item, error));
    }
    if let Err(error) = sessions()
        .write()
        .map_err(|_| poisoned())
        .map(|mut items| items.insert(key.clone(), Arc::clone(&item)))
    {
        return Err(cleanup_failed_start(&item, error));
    }
    crate::ops::local_headless::output::emit(&item, "headless.session.started", Map::new());
    crate::ops::runtime_session::announce_replaced(home, &group.group_id, &actor.id);
    Ok(())
}

fn cleanup_failed_start(item: &Session, primary: io::Error) -> io::Error {
    match item.stop() {
        Ok(_) => primary,
        Err(cleanup) => io::Error::new(
            primary.kind(),
            format!("{primary}; managed-session rollback also failed: {cleanup}"),
        ),
    }
}

fn working_directory(group: &GroupDoc, actor: &Actor) -> io::Result<PathBuf> {
    crate::ops::actor_runtime::working_directory(group, actor)
        .map_err(|error| io::Error::new(io::ErrorKind::NotFound, error.message))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cccc_core::{GroupStore, Scope};

    #[test]
    fn claude_uses_the_captured_path_without_importing_other_host_values() {
        let mut actor = Actor::new("claude");
        actor.runtime = ActorRuntime::Claude;
        let inherited = BTreeMap::from([
            ("PATH".into(), "controller-path".into()),
            ("OTHER".into(), "host-only".into()),
        ]);
        let (env, inherit_process_path) =
            managed_launch_environment(&actor, Some(inherited.clone()));
        assert_eq!(
            env,
            BTreeMap::from([("PATH".into(), "controller-path".into())])
        );
        assert!(!inherit_process_path);
        actor.env.insert("PATH".into(), "member-path".into());
        let (env, inherit_process_path) = managed_launch_environment(&actor, Some(inherited));
        assert_eq!(env, actor.env);
        assert!(!inherit_process_path);
        actor.env.clear();
        let (env, inherit_process_path) = managed_launch_environment(&actor, Some(BTreeMap::new()));
        assert!(env.is_empty());
        assert!(!inherit_process_path);
        assert!(managed_launch_environment(&actor, None).1);
    }

    #[test]
    fn invalid_scope_directory_is_rejected() {
        let temp = tempfile::tempdir().expect("tempdir");
        let missing = temp.path().join("missing");
        let mut group =
            GroupStore::new(HomeLayout::from_path(temp.path().join("home")).expect("home"))
                .expect("store")
                .create("cwd", "")
                .expect("group");
        group.scopes.push(Scope {
            scope_key: "missing".into(),
            url: missing.to_string_lossy().into_owned(),
            label: "missing".into(),
            git_remote: String::new(),
        });
        group.active_scope_key = "missing".into();

        let error = working_directory(&group, &Actor::new("actor")).expect_err("invalid scope");

        assert!(
            error
                .to_string()
                .contains("project root path does not exist")
        );
    }

    #[cfg(unix)]
    #[test]
    fn an_older_codex_record_is_prechecked_with_the_program_the_launch_finds() {
        use std::os::unix::fs::PermissionsExt;
        let temp = tempfile::tempdir().expect("tempdir");
        let bin = temp.path().join("bin");
        std::fs::create_dir(&bin).expect("bin");
        let program = bin.join("codex");
        std::fs::write(&program, "#!/bin/sh\n").expect("program");
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))
            .expect("executable");
        let mut actor = Actor::new("peer1");
        actor.runtime = ActorRuntime::Codex;
        actor.command = ["codex", "-m", "gpt-a"].map(str::to_owned).to_vec();
        actor.normalize_runtime_constraints();
        let config = ActorLaunchConfig {
            member_environment: BTreeMap::new(),
            workdir: temp.path().to_path_buf(),
            group_id: "g_precheck".into(),
            actor_id: actor.id.clone(),
            runtime: ActorRuntime::Codex,
            runtime_mode: actor.runtime_mode,
            command: actor.command.clone(),
            environment: BTreeMap::from([("PATH".into(), bin.display().to_string())]),
        };
        let server = legacy_codex_server(&actor, &config, false).expect("server command");
        assert_eq!(server.first(), Some(&program.display().to_string()));
        assert!(
            server.ends_with(&["app-server", "--listen", "ws://127.0.0.1:0"].map(str::to_owned))
        );
        // Found only beside CCCC, the program is known only to the launch,
        // which then compares the record itself.
        let config = ActorLaunchConfig {
            environment: BTreeMap::from([(
                "PATH".into(),
                temp.path().join("none").display().to_string(),
            )]),
            ..config
        };
        assert_eq!(legacy_codex_server(&actor, &config, false), None);
    }
}
