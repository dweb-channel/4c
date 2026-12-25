//! A Claude member or voice role in `structured` mode: `claude -p` over
//! stream-json. A member and Chet go on with the conversation the terminal had,
//! and the other way.
use super::claude_stream::{self, ClaudeStreamClient, StreamContext};
use super::*;
use cccc_core::GroupStore;
use cccc_core::claude_pty_session::session_file_exists;
use cccc_core::claude_pty_session::{self, ObservedClaudeSession};
use cccc_core::voice_notifications::ORIGIN_ENV;
use serde_json::json;
use std::io::Read;
use std::process::ChildStderr;
use std::time::Duration;

/// Set by a Claude Code that this process may itself run in.
const NESTED: [&str; 3] = [
    "CLAUDECODE",
    "CLAUDE_CODE_ENTRYPOINT",
    "CLAUDE_CODE_SSE_PORT",
];
const BYPASS: &str = "--dangerously-skip-permissions";
const ERROR_TAIL: usize = 4096;

/// Whose conversation this is.
pub(super) enum StreamOwner<'a> {
    Member(ManagedActorLaunch<'a>),
    /// Chet, whose caller keeps the conversation to resume.
    Chet {
        own_environment: BTreeMap<String, String>,
        private_values: Vec<String>,
        resume: Option<String>,
    },
    /// The Secretary, which keeps no conversation and none of the host's values.
    Secretary {
        own_environment: BTreeMap<String, String>,
    },
}

impl AnalystSession {
    pub(super) async fn launch_claude_stream(
        home: &HomeLayout,
        binding: WorkspaceBinding,
        command: Vec<String>,
        mut environment: BTreeMap<String, String>,
        owner: StreamOwner<'_>,
    ) -> io::Result<Self> {
        let purpose = match &owner {
            StreamOwner::Member(_) => SessionPurpose::Actor,
            StreamOwner::Chet { .. } => SessionPurpose::VoiceAnalyst,
            StreamOwner::Secretary { .. } => SessionPurpose::VoiceSecretary,
        };
        let secretary = purpose == SessionPurpose::VoiceSecretary;
        let (actor, own_environment, private_values, requested) = match owner {
            StreamOwner::Member(actor) => (
                Some(actor),
                actor.member_environment.clone(),
                actor.diagnostic_values.to_vec(),
                None,
            ),
            StreamOwner::Chet {
                own_environment,
                private_values,
                resume,
            } => (None, own_environment, private_values, resume),
            StreamOwner::Secretary { own_environment } => {
                let private_values = nonempty_environment_values(&own_environment);
                (None, own_environment, private_values, None)
            }
        };
        let (group_id, actor_id) = actor.map_or(("", "user"), |actor| actor.ids);
        if claude_pty_session::command_selects_session(&command) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "CCCC chooses the conversation of a structured Claude session; remove the session options from its command",
            ));
        }
        // A member's requests reach the user here, so only its own command skips
        // them. Voice roles also work while nobody watches, and never asked.
        let skips_permissions =
            actor.is_none() || command.is_empty() || command.iter().any(|arg| arg == BYPASS);
        let generation = uuid::Uuid::new_v4().simple().to_string();
        let preferred = super::launch_command::preferred_dedicated_executable(
            actor,
            ActorRuntime::Claude,
            &command,
            &environment,
        );
        let cccc = super::super::codex_mcp::configure_actor_cli(home, &mut environment)?
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::NotFound,
                    "CCCC executable is unavailable for Claude MCP binding",
                )
            })?;
        let preferred = preferred.or_else(|| {
            super::launch_command::fallback_dedicated_executable(
                ActorRuntime::Claude,
                &command,
                &environment,
                &cccc,
            )
        });
        for (key, value) in [
            ("CCCC_HOME", home.root().to_string_lossy().into_owned()),
            ("CCCC_GROUP_ID", group_id.to_owned()),
            ("CCCC_ACTOR_ID", actor_id.to_owned()),
        ] {
            environment.insert(key.into(), value);
        }
        for key in NESTED {
            if !own_environment.contains_key(key) {
                environment.remove(key);
            }
        }
        let mut mcp_environment = json!({
            "CCCC_HOME":environment["CCCC_HOME"],
            "CCCC_GROUP_ID":group_id,
            "CCCC_ACTOR_ID":actor_id,
        });
        // Launches outside the session owner leave the host's values to the process.
        let mut inherited = BTreeMap::new();
        if actor.is_some() {
            mcp_environment[cccc_contracts::group_terminal::MEMBER_INSTANCE_ENV] =
                json!(generation);
            if let Some(file) = crate::session_owner::mcp_binding_file(group_id, actor_id) {
                mcp_environment[cccc_core::owned_mcp::BINDING_FILE_ENV] = json!(file);
            }
        } else {
            if let Some(profile) = task_tool_profile(purpose, Some("full")) {
                environment.insert("CCCC_MCP_TOOL_PROFILE".into(), profile.into());
            }
            for key in [
                "CCCC_MCP_TOOL_PROFILE",
                ORIGIN_ENV,
                cccc_contracts::group_terminal::CHET_INSTANCE_ENV,
                "CCCC_SECRETARY_TASK_TOKEN_FILE",
            ] {
                if let Some(value) = environment.get(key) {
                    mcp_environment[key] = json!(value);
                }
            }
            inherited.extend(cccc_runtime::unicode_environment());
        }
        inherited.extend(environment.clone());
        // The settings file keeps what the user set, never the host's own values.
        let mut settings_environment = own_environment;
        settings_environment.extend(
            environment
                .iter()
                .filter(|(key, _)| key.starts_with("CCCC_") || key.as_str() == "PATH")
                .map(|(key, value)| (key.clone(), value.clone())),
        );
        // One Secretary runs at a time. Its file holds the task grant, so it
        // goes with the session.
        let settings_owner = match (&actor, secretary) {
            (Some(_), _) => format!("actor:{group_id}:{actor_id}"),
            (None, true) => "voice-secretary".into(),
            (None, false) => claude::analyst_settings_owner(home),
        };
        let mut private_settings = PrivateSettings(
            secretary
                .then(|| claude::settings_path(home, &settings_owner))
                .into_iter()
                .collect(),
        );
        let prepared = claude::prepare_with_host(
            home,
            &command,
            &settings_environment,
            &binding.root,
            &settings_owner,
            purpose,
            json!({"command":cccc,"args":["mcp"],"env":mcp_environment}),
            // The process gets all of it, so its settings directory is found from the same.
            &inherited,
            preferred.as_deref(),
        )?;
        prepared.require_trusted(&binding.root)?;
        prepared
            .require_version(&binding.root, claude_stream::MIN_VERSION)
            .await?;

        let conversation =
            actor.map(|actor| Conversation::new(home, actor.ids, &binding, prepared.config_dir()));
        let resumed = match &conversation {
            Some(conversation) => conversation.saved(),
            None => requested,
        };
        // Claude would only say so once the first input arrives.
        if conversation.is_none()
            && let Some(id) = &resumed
            && !session_file_exists(prepared.config_dir(), id, None)
        {
            return Err(io::Error::new(
                io::ErrorKind::NotFound,
                "Claude Code no longer has this conversation",
            ));
        }
        let session_id = resumed
            .clone()
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        let mut arguments = vec![prepared.executable().to_owned()];
        arguments.extend(
            prepared
                .arguments()
                .iter()
                .filter(|arg| skips_permissions || *arg != BYPASS)
                .cloned(),
        );
        arguments.extend(
            [
                "-p",
                "--input-format",
                "stream-json",
                "--output-format",
                "stream-json",
                "--verbose",
                "--include-partial-messages",
                "--permission-prompt-tool",
                "stdio",
                if resumed.is_some() {
                    "--resume"
                } else {
                    "--session-id"
                },
                &session_id,
            ]
            .map(str::to_owned),
        );
        for (key, value) in prepared.launch_environment() {
            environment
                .entry(key.clone())
                .or_insert_with(|| value.clone());
        }
        let command = cccc_runtime::prepare_pty_command(&arguments, &environment);
        let (owner, stdin, stdout, stderr) =
            process::spawn_piped_with_errors(&command, &binding.root, &environment, secretary)?;
        let owner = Arc::new(owner);
        let errors = read_errors(stderr);
        let protocol = match ClaudeStreamClient::new(
            stdin,
            stdout,
            StreamContext {
                generation: generation.clone(),
                session_id: session_id.clone(),
                private_values: private_values.clone(),
                save_session: Box::new({
                    let conversation = conversation.clone();
                    move |id| {
                        if let Some(conversation) = &conversation {
                            conversation.save(id);
                        }
                    }
                }),
            },
        ) {
            Ok(protocol) => protocol,
            Err(error) => return Err(PendingManagedStartup::stop_after_failure(&owner, error)),
        };
        if let Err(error) = protocol.initialize().await {
            protocol.close().await;
            // Claude explains a start it gave up only here.
            let detail = tokio::time::timeout(Duration::from_secs(1), errors)
                .await
                .ok()
                .and_then(Result::ok)
                .map(|text| sanitize_multiline_diagnostic(text.trim(), &private_values))
                .filter(|text| !text.is_empty());
            let error = match detail {
                Some(detail) => {
                    io::Error::new(error.kind(), format!("Claude Code did not start: {detail}"))
                }
                None => error,
            };
            return Err(PendingManagedStartup::stop_after_failure(&owner, error));
        }
        if let Some(conversation) = &conversation {
            conversation.save(&session_id);
        }
        Ok(Self {
            #[cfg(test)]
            binding,
            generation,
            runtime: ActorRuntime::Claude,
            endpoint: String::new(),
            thread_id: session_id,
            remote_tui_prefix: Vec::new(),
            environment,
            protocol: ManagedProtocol::ClaudeStream(protocol),
            process: Some(owner),
            auxiliary_processes: Vec::new(),
            native_tui_command: None,
            cleanup_paths: std::mem::take(&mut private_settings.0),
            thread_resumed: resumed.is_some(),
            launch_mode: RuntimeMode::Structured,
            delegations: tokio::sync::Mutex::new(HashMap::new()),
        })
    }
}

/// Removes a file with a task grant when the start fails.
struct PrivateSettings(Vec<PathBuf>);

impl Drop for PrivateSettings {
    fn drop(&mut self) {
        for path in &self.0 {
            if let Err(error) = std::fs::remove_file(path)
                && error.kind() != io::ErrorKind::NotFound
            {
                tracing::warn!(%error, "a stopped Secretary's settings file could not be removed");
            }
        }
    }
}

/// The conversation one member has in Claude, whichever mode it runs in.
#[derive(Clone)]
struct Conversation {
    home: HomeLayout,
    group_id: String,
    actor_id: String,
    workspace: PathBuf,
    config_dir: PathBuf,
}

impl Conversation {
    fn new(
        home: &HomeLayout,
        (group_id, actor_id): (&str, &str),
        binding: &WorkspaceBinding,
        config_dir: &Path,
    ) -> Self {
        Self {
            home: home.clone(),
            group_id: group_id.into(),
            actor_id: actor_id.into(),
            workspace: binding.root.clone(),
            config_dir: config_dir.to_path_buf(),
        }
    }

    fn generation(&self) -> String {
        GroupStore::new(self.home.clone())
            .and_then(|store| store.load(&self.group_id))
            .ok()
            .and_then(|group| {
                cccc_core::actors::find(&group, &self.actor_id)
                    .map(cccc_core::actors::generation_identity)
            })
            .unwrap_or_default()
    }

    fn saved(&self) -> Option<String> {
        let saved = super::super::terminal_resume::claude_of(
            &self.home,
            &self.group_id,
            &self.actor_id,
            &self.generation(),
        )?;
        super::super::terminal_resume::claude_opens(&saved, &self.workspace, &self.config_dir)
            .then_some(saved.session_id)
    }

    fn save(&self, session_id: &str) {
        let observed = ObservedClaudeSession {
            session_id: session_id.into(),
            cwd: claude_pty_session::normalize_path(&self.workspace),
            config_dir: claude_pty_session::normalize_path(&self.config_dir),
            transcript_path: None,
        };
        if !claude_pty_session::is_valid_session_id(session_id) {
            return;
        }
        if let Err(error) = claude_pty_session::record(
            &self.home,
            &self.group_id,
            &self.actor_id,
            &self.generation(),
            observed,
        ) {
            tracing::warn!(%error, group_id = %self.group_id, actor_id = %self.actor_id,
                "the member's conversation is not recorded; its next start opens a new one");
        }
    }
}

/// The last part of what Claude writes besides the protocol. It is read to the
/// end, so a full pipe never stalls Claude, and shown only if the start fails.
fn read_errors(mut stderr: ChildStderr) -> tokio::task::JoinHandle<String> {
    tokio::task::spawn_blocking(move || {
        let mut tail = Vec::new();
        let mut chunk = [0_u8; 1024];
        while let Ok(read) = stderr.read(&mut chunk)
            && read > 0
        {
            tail.extend_from_slice(&chunk[..read]);
            let excess = tail.len().saturating_sub(ERROR_TAIL);
            tail.drain(..excess);
        }
        String::from_utf8_lossy(&tail).into_owned()
    })
}
