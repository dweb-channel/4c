//! Claude Code's stream-json port (`claude -p`), for a member without a terminal.
//!
//! CCCC writes one user message at a time and names it with a UUID. Claude
//! repeats that UUID on the first reply and on the result of the turn that
//! answers it; a turn without one was not submitted here (a finished background
//! task, for example) and is only shown.
use super::{AnalystEvent, MANAGED_AGENT_DISCONNECTED_METHOD};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::io;
use std::process::{ChildStdin, ChildStdout};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::task::JoinHandle;

mod events;
mod framing;
mod interactions;
mod protocol_loop;
#[cfg(all(test, unix))]
mod tests;
pub(super) mod trust;

/// Echoes on every result of a submitted turn need this version.
pub(super) const MIN_VERSION: (u64, u64, u64) = (2, 1, 265);
const EVENT_CAPACITY: usize = 2048;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// MCP servers connect while Claude initializes.
const INITIALIZE_TIMEOUT: Duration = Duration::from_secs(60);
/// How long a stop waits for an interrupted turn to be saved.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(2);
/// How long Claude has to leave after its input closed.
const EXIT_TIMEOUT: Duration = Duration::from_secs(2);

type Reply<T> = oneshot::Sender<io::Result<T>>;
type Cards = Arc<Mutex<BTreeMap<String, Value>>>;

enum Command {
    Initialize {
        response: Reply<()>,
    },
    Prompt {
        delegation_id: String,
        text: String,
        response: Reply<String>,
    },
    Cancel {
        delegation_id: Option<String>,
        turn_id: Option<String>,
        response: Reply<bool>,
    },
    Interaction {
        request_id: String,
        reply: Value,
        response: Reply<()>,
    },
    Close,
}

/// What one session's events carry, and what its launch lends the protocol.
pub(super) struct StreamContext {
    pub(super) generation: String,
    pub(super) session_id: String,
    /// Values a confirmation card must not show.
    pub(super) private_values: Vec<String>,
    /// Saves the conversation Claude reports when it is not the launched one.
    pub(super) save_session: Box<dyn Fn(&str) + Send + Sync>,
}

pub(super) struct ClaudeStreamClient {
    commands: mpsc::Sender<Command>,
    pub(super) events: broadcast::Sender<AnalystEvent>,
    task: Mutex<Option<JoinHandle<()>>>,
    cards: Cards,
    running: Arc<AtomicBool>,
    /// A submitted input or a turn has not ended.
    busy: Arc<AtomicBool>,
    /// Claude accepted an input, so it has a conversation to resume.
    prompted: AtomicBool,
}

impl ClaudeStreamClient {
    pub(super) fn new(
        stdin: ChildStdin,
        stdout: ChildStdout,
        context: StreamContext,
    ) -> io::Result<Self> {
        let (commands, receiver) = mpsc::channel(32);
        let (frames, frame_receiver) = mpsc::channel(256);
        let (events, _) = broadcast::channel(EVENT_CAPACITY);
        let cards = Cards::default();
        let running = Arc::new(AtomicBool::new(true));
        let busy = Arc::new(AtomicBool::new(false));
        framing::spawn_reader(stdout, frames)?;
        let task = tokio::spawn(protocol_loop::run(
            stdin,
            receiver,
            frame_receiver,
            events.clone(),
            context,
            Arc::clone(&cards),
            Arc::clone(&running),
            Arc::clone(&busy),
        ));
        Ok(Self {
            commands,
            events,
            task: Mutex::new(Some(task)),
            cards,
            running,
            busy,
            prompted: AtomicBool::new(false),
        })
    }

    pub(super) fn subscribe(&self) -> broadcast::Receiver<AnalystEvent> {
        self.events.subscribe()
    }

    pub(super) fn running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }

    pub(super) fn has_open_prompt(&self) -> bool {
        self.busy.load(Ordering::Acquire)
    }

    pub(super) fn prompted(&self) -> bool {
        self.prompted.load(Ordering::Acquire)
    }

    async fn call<T>(
        &self,
        timeout: Duration,
        late: &'static str,
        command: impl FnOnce(Reply<T>) -> Command,
    ) -> io::Result<T> {
        let (response, receiver) = oneshot::channel();
        self.commands
            .send(command(response))
            .await
            .map_err(|_| closed_error())?;
        tokio::time::timeout(timeout, receiver)
            .await
            .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, late))?
            .map_err(|_| closed_error())?
    }

    pub(super) async fn initialize(&self) -> io::Result<()> {
        self.call(
            INITIALIZE_TIMEOUT,
            "Claude Code did not finish starting in time",
            |response| Command::Initialize { response },
        )
        .await
    }

    /// Answers once the input is written. Claude queues it, so the turn that
    /// answers it is announced on its own.
    pub(super) async fn start_prompt(&self, delegation_id: &str, text: &str) -> io::Result<String> {
        let turn = self
            .call(
                REQUEST_TIMEOUT,
                "Claude Code's input could not be confirmed; it was not sent again",
                |response| Command::Prompt {
                    delegation_id: delegation_id.into(),
                    text: text.into(),
                    response,
                },
            )
            .await?;
        self.prompted.store(true, Ordering::Release);
        Ok(turn)
    }

    /// Whether there was a turn or a submitted input to cancel.
    pub(super) async fn cancel(
        &self,
        delegation_id: Option<&str>,
        turn_id: Option<&str>,
    ) -> io::Result<bool> {
        self.call(
            REQUEST_TIMEOUT,
            "Claude Code did not confirm the cancellation",
            |response| Command::Cancel {
                delegation_id: delegation_id.map(str::to_owned),
                turn_id: turn_id.map(str::to_owned),
                response,
            },
        )
        .await
    }

    pub(super) fn permissions(&self) -> Vec<Value> {
        self.cards
            .lock()
            .map(|cards| cards.values().cloned().collect())
            .unwrap_or_default()
    }

    pub(super) async fn respond_permission(&self, request_id: &str, allow: bool) -> io::Result<()> {
        self.respond_interaction(request_id, json!({"allow":allow}))
            .await
    }

    pub(super) async fn respond_interaction(
        &self,
        request_id: &str,
        reply: Value,
    ) -> io::Result<()> {
        self.call(
            REQUEST_TIMEOUT,
            "Claude Code's answer could not be confirmed",
            |response| Command::Interaction {
                request_id: request_id.into(),
                reply,
                response,
            },
        )
        .await
    }

    /// Ending the process mid-turn leaves the turn unfinished in the saved
    /// conversation, so interrupt it first and let Claude leave by itself.
    pub(super) async fn close(&self) {
        if self.running() && self.has_open_prompt() {
            let _ = tokio::time::timeout(SETTLE_TIMEOUT, async {
                if self.cancel(None, None).await.is_ok() {
                    while self.running() && self.has_open_prompt() {
                        tokio::time::sleep(Duration::from_millis(10)).await;
                    }
                }
            })
            .await;
        }
        let _ = self.commands.try_send(Command::Close);
        let task = self.task.lock().ok().and_then(|mut task| task.take());
        if let Some(mut task) = task
            && tokio::time::timeout(EXIT_TIMEOUT + Duration::from_secs(1), &mut task)
                .await
                .is_err()
        {
            task.abort();
            let _ = task.await;
        }
        self.running.store(false, Ordering::Release);
        self.busy.store(false, Ordering::Release);
        if let Ok(mut cards) = self.cards.lock() {
            cards.clear();
        }
    }
}

impl Drop for ClaudeStreamClient {
    fn drop(&mut self) {
        if let Ok(mut task) = self.task.lock()
            && let Some(task) = task.take()
        {
            task.abort();
        }
        self.running.store(false, Ordering::Release);
    }
}

fn closed_error() -> io::Error {
    io::Error::new(
        io::ErrorKind::BrokenPipe,
        "the Claude Code session is closed",
    )
}
