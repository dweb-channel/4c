use super::super::{AnalystEvent, MANAGED_AGENT_DISCONNECTED_METHOD};
use super::{
    control,
    jobs::{
        STOP_TIMEOUT, kill_and_confirm, observe_live_job, retryable_liveness_error,
        sustained_liveness_failure, unconfirmed_stop,
    },
    transcript,
    transcript_follower::TranscriptFollower,
};
use serde_json::json;
#[cfg(all(test, unix))]
use std::collections::BTreeMap;
use std::io;
#[cfg(all(test, unix))]
use std::path::Path;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;

const EVENT_CAPACITY: usize = 2048;
const COMMAND_CAPACITY: usize = 16;
const PROMPT_ACTIVITY_TIMEOUT: Duration = Duration::from_secs(30);
const PROMPT_SETTLED_CORRELATION_TIMEOUT: Duration = Duration::from_secs(10);

enum ClientCommand {
    Prompt {
        delegation_id: String,
        text: String,
        response: oneshot::Sender<io::Result<String>>,
    },
    Cancel {
        turn_id: String,
        response: oneshot::Sender<io::Result<()>>,
    },
    RegisterNativeInput {
        delegation_id: String,
        text: String,
        response: oneshot::Sender<io::Result<()>>,
    },
    ForgetNativeInput {
        delegation_id: String,
        response: oneshot::Sender<()>,
    },
    Close {
        response: oneshot::Sender<io::Result<()>>,
    },
}

struct PendingControl {
    delegation_id: String,
    text: String,
    turn_id: String,
    accepted_at: tokio::time::Instant,
    saw_activity: bool,
    quiescent_since: Option<tokio::time::Instant>,
}

pub(in super::super) struct ClaudeClient {
    commands: mpsc::Sender<ClientCommand>,
    pub(in super::super) events: broadcast::Sender<AnalystEvent>,
    running: Arc<AtomicBool>,
    task: Mutex<Option<JoinHandle<()>>>,
    endpoint: control::Endpoint,
    short: String,
}

impl ClaudeClient {
    #[allow(clippy::too_many_arguments)]
    pub(super) async fn new(
        endpoint: control::Endpoint,
        short: String,
        session_id: String,
        state_path: PathBuf,
        config_dir: PathBuf,
        generation: String,
        skip_existing_transcript: bool,
    ) -> io::Result<Self> {
        let (commands, receiver) = mpsc::channel(COMMAND_CAPACITY);
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let running = Arc::new(AtomicBool::new(true));
        let mut transcript = TranscriptFollower::new(
            state_path,
            config_dir,
            session_id.clone(),
            skip_existing_transcript,
        );
        transcript.initialize().await?;
        let task = tokio::spawn(run_client(
            receiver,
            endpoint.clone(),
            short.clone(),
            session_id,
            transcript,
            generation,
            events.clone(),
            Arc::clone(&running),
        ));
        Ok(Self {
            commands,
            events,
            running,
            task: Mutex::new(Some(task)),
            endpoint,
            short,
        })
    }

    pub(in super::super) fn running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    pub(in super::super) async fn start_prompt(
        &self,
        delegation_id: &str,
        text: &str,
    ) -> io::Result<String> {
        let (sender, receiver) = oneshot::channel();
        self.commands
            .send(ClientCommand::Prompt {
                delegation_id: delegation_id.to_owned(),
                text: text.to_owned(),
                response: sender,
            })
            .await
            .map_err(|_| closed_error())?;
        receiver.await.map_err(|_| closed_error())?
    }

    pub(in super::super) async fn register_native_input(
        &self,
        delegation_id: &str,
        text: &str,
    ) -> io::Result<()> {
        let (sender, receiver) = oneshot::channel();
        self.commands
            .send(ClientCommand::RegisterNativeInput {
                delegation_id: delegation_id.to_owned(),
                text: text.to_owned(),
                response: sender,
            })
            .await
            .map_err(|_| closed_error())?;
        receiver.await.map_err(|_| closed_error())?
    }

    pub(in super::super) async fn forget_native_input(
        &self,
        delegation_id: &str,
    ) -> io::Result<()> {
        let (sender, receiver) = oneshot::channel();
        self.commands
            .send(ClientCommand::ForgetNativeInput {
                delegation_id: delegation_id.to_owned(),
                response: sender,
            })
            .await
            .map_err(|_| closed_error())?;
        receiver.await.map_err(|_| closed_error())
    }

    pub(in super::super) async fn cancel(&self, turn_id: &str) -> io::Result<()> {
        let (sender, receiver) = oneshot::channel();
        self.commands
            .send(ClientCommand::Cancel {
                turn_id: turn_id.to_owned(),
                response: sender,
            })
            .await
            .map_err(|_| closed_error())?;
        receiver.await.map_err(|_| closed_error())?
    }

    pub(in super::super) async fn close(&self) -> io::Result<()> {
        let (sender, receiver) = oneshot::channel();
        if self
            .commands
            .send(ClientCommand::Close { response: sender })
            .await
            .is_ok()
        {
            tokio::time::timeout(STOP_TIMEOUT + Duration::from_secs(1), receiver)
                .await
                .map_err(|_| {
                    unconfirmed_stop(io::Error::new(
                        io::ErrorKind::TimedOut,
                        "stop confirmation timed out",
                    ))
                })?
                .map_err(|_| unconfirmed_stop(closed_error()))??;
        } else {
            kill_and_confirm(&self.endpoint, &self.short).await?;
        }
        let task = self.task.lock().ok().and_then(|mut task| task.take());
        if let Some(mut task) = task
            && tokio::time::timeout(STOP_TIMEOUT, &mut task).await.is_err()
        {
            task.abort();
            let _ = task.await;
        }
        self.running.store(false, Ordering::Release);
        Ok(())
    }
}

impl ClaudeClient {
    /// Request an exact-session stop without waiting for job disappearance.
    /// The launcher bounds this request separately during forced exit.
    pub(in super::super) async fn kill_request(&self) -> io::Result<()> {
        control::kill(&self.endpoint, &self.short).await
    }
}

impl Drop for ClaudeClient {
    fn drop(&mut self) {
        self.running.store(false, Ordering::Release);
        if let Ok(mut task) = self.task.lock()
            && let Some(task) = task.take()
        {
            task.abort();
        }
    }
}

#[cfg(all(test, unix))]
impl super::super::AnalystSession {
    /// A disconnected observer with a live provider job. Shutdown must still
    /// address that exact job and confirm its absence before retiring it.
    pub(crate) fn claude_for_shutdown_test(
        config_dir: &Path,
        short: &str,
        cleanup_paths: Vec<PathBuf>,
        observer_running: bool,
    ) -> Self {
        let (commands, receiver) = mpsc::channel(1);
        drop(receiver);
        let (events, _) = broadcast::channel(16);
        Self {
            binding: super::super::WorkspaceBinding {
                root: config_dir.into(),
            },
            generation: short.into(),
            runtime: cccc_contracts::ActorRuntime::Claude,
            endpoint: String::new(),
            thread_id: short.into(),
            remote_tui_prefix: Vec::new(),
            environment: BTreeMap::new(),
            protocol: super::super::ManagedProtocol::Claude(ClaudeClient {
                commands,
                events,
                running: Arc::new(AtomicBool::new(observer_running)),
                task: Mutex::new(None),
                endpoint: control::Endpoint::resolve(config_dir).expect("fixture endpoint"),
                short: short.into(),
            }),
            process: None,
            auxiliary_processes: Vec::new(),
            native_tui_command: None,
            cleanup_paths,
            thread_resumed: false,
            launch_mode: cccc_contracts::RuntimeMode::Default,
            delegations: tokio::sync::Mutex::new(Default::default()),
        }
    }
}

#[allow(clippy::too_many_arguments)]
async fn run_client(
    mut commands: mpsc::Receiver<ClientCommand>,
    endpoint: control::Endpoint,
    short: String,
    session_id: String,
    mut transcript: TranscriptFollower,
    generation: String,
    events: broadcast::Sender<AnalystEvent>,
    running: Arc<AtomicBool>,
) {
    let mut state =
        transcript::TranscriptState::new(generation.clone(), session_id.clone(), events.clone());
    let mut pending: Option<PendingControl> = None;
    let mut native_inputs = std::collections::VecDeque::new();
    let mut transcript_tick = tokio::time::interval(Duration::from_millis(50));
    transcript_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut liveness_tick = tokio::time::interval(Duration::from_secs(1));
    liveness_tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut terminal_error = None;
    let mut expected_close = false;
    let mut liveness_failure: Option<(tokio::time::Instant, String)> = None;
    let mut background_work_active = false;

    'client: loop {
        tokio::select! {
            command = commands.recv() => match command {
                Some(ClientCommand::Prompt { delegation_id, text, response }) => {
                    if pending.is_some() || state.active_turn_id().is_some() {
                        let _ = response.send(Err(io::Error::new(
                            io::ErrorKind::WouldBlock,
                            "Claude managed session already has an active or pending turn",
                        )));
                        continue;
                    }
                    match control::reply(&endpoint, &short, &text).await {
                        Ok(()) => {
                            let turn_id = format!("claude-{}", uuid::Uuid::new_v4().simple());
                            pending = Some(PendingControl {
                                delegation_id,
                                text,
                                turn_id: turn_id.clone(),
                                accepted_at: tokio::time::Instant::now(),
                                saw_activity: false,
                                quiescent_since: None,
                            });
                            let _ = response.send(Ok(turn_id));
                        }
                        Err(error) => {
                            let kind = error.kind();
                            let detail = error.to_string();
                            let _ = response.send(Err(io::Error::new(kind, detail.clone())));
                            if kind != io::ErrorKind::WouldBlock {
                                terminal_error = Some(detail);
                                break 'client;
                            }
                        }
                    }
                }
                Some(ClientCommand::Cancel { turn_id, response }) => {
                    let pending_matches = pending
                        .as_ref()
                        .is_some_and(|pending| pending.turn_id == turn_id);
                    let result = if state.active_turn_id() != Some(turn_id.as_str())
                        && !pending_matches
                    {
                        Err(io::Error::new(
                            io::ErrorKind::NotFound,
                            "Claude managed session has no matching active turn",
                        ))
                    } else {
                        control::interrupt(&endpoint, &short).await
                    };
                    let _ = response.send(result);
                }
                Some(ClientCommand::RegisterNativeInput { delegation_id, text, response }) => {
                    let _ = response.send(super::super::native_input::register(
                        &mut native_inputs,
                        delegation_id,
                        text,
                    ));
                }
                Some(ClientCommand::ForgetNativeInput { delegation_id, response }) => {
                    super::super::native_input::forget(&mut native_inputs, &delegation_id);
                    let _ = response.send(());
                }
                Some(ClientCommand::Close { response }) => {
                    match kill_and_confirm(&endpoint, &short).await {
                        Ok(()) => {
                            expected_close = true;
                            let _ = response.send(Ok(()));
                            break 'client;
                        }
                        Err(error) => {
                            let kind = error.kind();
                            let detail = error.to_string();
                            let _ = response.send(Err(io::Error::new(kind, detail)));
                        }
                    }
                }
                None => {
                    terminal_error = Some("Claude managed session client closed".into());
                    break 'client;
                }
            },
            _ = transcript_tick.tick() => {
                match transcript.poll().await {
                    Ok(records) => {
                        for record in records {
                            let result = {
                                let controlled = pending.as_ref().map(|pending| transcript::PendingPrompt {
                                    delegation_id: &pending.delegation_id,
                                    text: &pending.text,
                                    turn_id: &pending.turn_id,
                                });
                                let native = transcript::matching_native_input(&record, &native_inputs);
                                state.ingest_with_native(&record, controlled, native)
                            };
                            match result {
                                Ok(transcript::IngestOutcome::Controlled(turn_id)) => {
                                    debug_assert_eq!(
                                        pending.as_ref().map(|pending| pending.turn_id.as_str()),
                                        Some(turn_id.as_str())
                                    );
                                    pending = None;
                                }
                                Ok(transcript::IngestOutcome::Native(delegation_id)) => {
                                    debug_assert!(
                                        native_inputs.iter().any(|input| input.delegation_id == delegation_id)
                                    );
                                    super::super::native_input::forget(&mut native_inputs, &delegation_id);
                                }
                                Ok(transcript::IngestOutcome::None) => {}
                                Err(error) => {
                                    let detail = error.to_string();
                                    terminal_error = Some(detail);
                                    break 'client;
                                }
                            }
                        }
                        if state.active_turn_id().is_some() {
                            background_work_active = false;
                        }
                    }
                    Err(error) => {
                        terminal_error = Some(error.to_string());
                        break 'client;
                    }
                }
            },
            _ = liveness_tick.tick() => {
                let observation = observe_live_job(
                    control::list(&endpoint).await,
                    &short,
                    &session_id,
                );
                match observation {
                    Ok(active) => {
                        liveness_failure = None;
                        if let Some(pending) = pending.as_mut() {
                            let now = tokio::time::Instant::now();
                            if active {
                                pending.saw_activity = true;
                                pending.quiescent_since = None;
                            } else if pending.saw_activity {
                                let settled = pending.quiescent_since.get_or_insert(now);
                                if now.duration_since(*settled)
                                    >= PROMPT_SETTLED_CORRELATION_TIMEOUT
                                {
                                    terminal_error = Some("Claude completed a controlled prompt without publishing its transcript correlation".into());
                                    break 'client;
                                }
                            } else if now.duration_since(pending.accepted_at)
                                >= PROMPT_ACTIVITY_TIMEOUT
                            {
                                terminal_error = Some("Claude accepted a controlled prompt but neither started work nor published its transcript correlation".into());
                                break 'client;
                            }
                        } else if state.active_turn_id().is_none() {
                            if active && !background_work_active {
                                background_work_active = true;
                                let _ = events.send(AnalystEvent {
                                    generation: generation.clone(),
                                    message: json!({
                                        "method": "thread/status/changed",
                                        "params": {
                                            "threadId": session_id,
                                            "status": {
                                                "type": "active",
                                                "activeFlags": ["backgroundWork"]
                                            }
                                        }
                                    }),
                                    requested_delegation_id: None,
                                });
                            } else if !active && background_work_active {
                                background_work_active = false;
                                let _ = events.send(AnalystEvent {
                                    generation: generation.clone(),
                                    message: json!({
                                        "method": "thread/status/changed",
                                        "params": {
                                            "threadId": session_id,
                                            "status": {
                                                "type": "idle",
                                                "activeFlags": []
                                            }
                                        }
                                    }),
                                    requested_delegation_id: None,
                                });
                            }
                        } else {
                            background_work_active = false;
                        }
                    }
                    Err(error) if retryable_liveness_error(&error) => {
                        let now = tokio::time::Instant::now();
                        if let Some(reason) = sustained_liveness_failure(
                            &mut liveness_failure,
                            now,
                            &error,
                        ) {
                            terminal_error = Some(reason);
                            break 'client;
                        }
                    }
                    Err(error) => {
                        terminal_error = Some(error.to_string());
                        break 'client;
                    }
                }
            }
        }
    }
    running.store(false, Ordering::Release);
    // Receivers may own the client through their session. Always wake them,
    // including a normal close, or their own sender keeps recv() alive forever.
    let _ = events.send(AnalystEvent {
        generation,
        message: json!({
            "method":MANAGED_AGENT_DISCONNECTED_METHOD,
            "params":{"threadId":session_id,"reason":terminal_error,"expected":expected_close}
        }),
        requested_delegation_id: None,
    });
}

fn closed_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::BrokenPipe,
        "Claude managed session is closed",
    )
}
