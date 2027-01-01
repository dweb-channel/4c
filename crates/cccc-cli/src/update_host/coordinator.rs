//! Preparation coordinator, cancellation, and Web `UpdateHost` hook.

use super::*;

pub(super) enum Slot {
    Idle,
    /// A preparation or its cleanup is running. `abandoned` asks it to undo.
    Busy {
        id: String,
        abandoned: bool,
    },
    Prepared(Box<Prepared>),
}

/// The host's one attended update, shared with the Web as its update hook.
#[derive(Clone)]
pub(crate) struct Coordinator {
    pub(super) inner: Arc<Inner>,
}

pub(super) struct Inner {
    pub(super) context: UpdateContext,
    /// The program this host was started from, as it was then, on a host that
    /// can restart in place.
    pub(super) launch: Option<LaunchProgram>,
    pub(super) slot: Mutex<Slot>,
    /// Bumped whenever a preparation or cleanup settles.
    pub(super) settled: watch::Sender<u64>,
    /// Wakes the running preparation once it is abandoned.
    pub(super) cancel: tokio::sync::Notify,
}

impl Coordinator {
    pub(crate) fn new(context: UpdateContext, launch: Option<LaunchProgram>) -> Self {
        Self {
            inner: Arc::new(Inner {
                context,
                launch,
                slot: Mutex::new(Slot::Idle),
                settled: watch::channel(0).0,
                cancel: tokio::sync::Notify::new(),
            }),
        }
    }

    pub(crate) fn context(&self) -> &UpdateContext {
        &self.inner.context
    }

    pub(crate) fn hook(&self) -> cccc_web::UpdateHook {
        Arc::new(self.clone())
    }

    /// The update the Web handed over, if it is prepared.
    pub(crate) fn take_prepared(&self) -> Option<Prepared> {
        let mut slot = self.inner.lock();
        match std::mem::replace(&mut *slot, Slot::Idle) {
            Slot::Prepared(prepared) => {
                *slot = Slot::Busy {
                    id: prepared.transaction.id.clone(),
                    abandoned: false,
                };
                Some(*prepared)
            }
            other => {
                *slot = other;
                None
            }
        }
    }

    /// Undo whatever update is reserved and wait until nothing is left: the
    /// Web closed without handing it over, or the host is stopping.
    pub(crate) async fn close(&self) {
        let mut settled = self.inner.settled.subscribe();
        loop {
            let prepared = {
                let mut slot = self.inner.lock();
                match &mut *slot {
                    Slot::Idle => return,
                    Slot::Busy { abandoned, .. } => {
                        *abandoned = true;
                        None
                    }
                    Slot::Prepared(prepared) => {
                        let id = prepared.transaction.id.clone();
                        match std::mem::replace(
                            &mut *slot,
                            Slot::Busy {
                                id,
                                abandoned: true,
                            },
                        ) {
                            Slot::Prepared(prepared) => Some(*prepared),
                            _ => unreachable!("the slot was just matched as prepared"),
                        }
                    }
                }
            };
            match prepared {
                Some(prepared) => {
                    self.undo(prepared).await;
                    return;
                }
                None => {
                    // A preparation stops at once; a cleanup runs to its end.
                    self.inner.cancel.notify_waiters();
                    if settled.changed().await.is_err() {
                        return;
                    }
                }
            }
        }
    }

    /// Undo a prepared update that will not be applied, then open the slot
    /// again. A cleanup that cannot be confirmed keeps its files, says how to
    /// finish it, and those files hold off the next update until then.
    pub(crate) async fn undo(&self, prepared: Prepared) {
        let context = &self.inner.context;
        if let Err(error) = undo(context, &prepared.transaction).await {
            cccc_runtime::diagnostic(format_args!(
                "[cccc] {}",
                cleanup_failure(context, &prepared.transaction, &error)
            ));
        }
        self.inner.release(&prepared.transaction.id);
    }

    /// Give up an update whose intent could not be withdrawn: its record stays
    /// for the recovery command, and no update starts while the intent stands.
    pub(crate) fn keep_for_recovery(&self, prepared: Prepared) {
        self.inner.release(&prepared.transaction.id);
    }
}

impl Inner {
    pub(super) fn lock(&self) -> std::sync::MutexGuard<'_, Slot> {
        self.slot.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn settle(&self) {
        self.settled
            .send_modify(|count| *count = count.wrapping_add(1));
    }

    /// Whether the preparation of update `id` is still wanted.
    fn wants(&self, id: &str) -> bool {
        matches!(&*self.lock(), Slot::Busy { id: current, abandoned: false } if current == id)
    }

    /// Open the slot again if update `id` still holds it, and wake whoever
    /// waits for it to settle.
    fn release(&self, id: &str) {
        {
            let mut slot = self.lock();
            if matches!(&*slot, Slot::Busy { id: current, .. } if current == id) {
                *slot = Slot::Idle;
            }
        }
        self.settle();
    }
}

impl cccc_web::UpdateHost for Coordinator {
    fn begin(&self, request: UpdateRequest) -> Result<UpdatePreparation, UpdateRejection> {
        let requested = match request.source {
            UpdateSource::Release { version } => {
                if self.inner.context.install_dir.is_none() {
                    return Err(rejection(
                        "update_unavailable",
                        "this CCCC was not installed by the CCCC installer; update it the way it was installed",
                    ));
                }
                Requested::Release {
                    version: release_version(&version)?,
                }
            }
            UpdateSource::Local { token, source_id } => {
                let Some(launch) = self.inner.launch.clone() else {
                    return Err(rejection(
                        "local_not_supported",
                        "this CCCC cannot restart itself",
                    ));
                };
                Requested::Local {
                    launch,
                    token,
                    source_id,
                }
            }
        };
        if request.mode == UpdateMode::Keep
            && matches!(requested, Requested::Release { .. })
            && !self.release_keep()
        {
            return Err(rejection(
                "keep_not_supported",
                "this CCCC cannot keep agents running through an update; choose restart",
            ));
        }
        refuse_active_intent(&self.inner.context.home)?;
        let offered_id = match &requested {
            Requested::Local { launch, token, .. } => launch.current_transaction(token),
            Requested::Release { .. } => None,
        };
        let id = offered_id
            .map(str::to_owned)
            .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string());
        {
            let mut slot = self.inner.lock();
            if !matches!(*slot, Slot::Idle) {
                return Err(rejection(
                    "update_in_progress",
                    "another update of this CCCC is already in progress",
                ));
            }
            if offered_id.is_some()
                && cccc_core::fs::read_json::<LastResult>(
                    &self.inner.context.home.root().join("update/last.json"),
                )
                .is_ok_and(|last| last.transaction == id)
            {
                return Err(rejection(
                    "local_changed",
                    "this restart offer was used. Check again.",
                ));
            }
            refuse_unfinished_cleanup(&self.inner.context)?;
            *slot = Slot::Busy {
                id: id.clone(),
                abandoned: false,
            };
        }
        let (sender, receiver) = oneshot::channel();
        let inner = Arc::clone(&self.inner);
        let transaction = id.clone();
        let mode = request.mode;
        tokio::spawn(async move {
            let result = prepare_unless_abandoned(&inner, &id, &requested, mode).await;
            let outcome = settle_preparation(&inner, &id, result).await;
            let _ = sender.send(outcome);
        });
        Ok(UpdatePreparation {
            transaction,
            ready: Box::pin(async move {
                receiver.await.unwrap_or_else(|_| {
                    Err(rejection(
                        "update_failed",
                        "the update preparation ended unexpectedly; nothing was changed",
                    ))
                })
            }),
        })
    }

    fn release_in_place(&self) -> bool {
        self.inner.context.install_dir.is_some()
    }

    fn local_restart(&self) -> bool {
        self.inner.launch.is_some()
    }

    /// A host that replaces its installation, running a build that takes
    /// agents over, offers to keep them; the release is checked once staged.
    fn release_keep(&self) -> bool {
        self.release_in_place() && this_build().preserve_agents
    }

    fn keeps_group_terminals(&self) -> bool {
        cccc_daemon::session_owner::group_terminal_preservation_supported()
    }

    fn abandon(&self, transaction: &str) {
        let mut preparing = false;
        let prepared = {
            let mut slot = self.inner.lock();
            match &mut *slot {
                Slot::Busy { id, abandoned } if id == transaction => {
                    *abandoned = true;
                    preparing = true;
                    None
                }
                Slot::Prepared(prepared) if prepared.transaction.id == transaction => {
                    let id = prepared.transaction.id.clone();
                    match std::mem::replace(
                        &mut *slot,
                        Slot::Busy {
                            id,
                            abandoned: true,
                        },
                    ) {
                        Slot::Prepared(prepared) => Some(*prepared),
                        _ => unreachable!("the slot was just matched as prepared"),
                    }
                }
                _ => None,
            }
        };
        if preparing {
            self.inner.cancel.notify_waiters();
        }
        if let Some(prepared) = prepared {
            let coordinator = self.clone();
            tokio::spawn(async move { coordinator.undo(prepared).await });
        }
    }
}

/// What a start asked for, once the host accepted that it can do it.
enum Requested {
    Release {
        version: String,
    },
    Local {
        launch: LaunchProgram,
        token: String,
        source_id: String,
    },
}

/// Prepare until done or abandoned. An abandoned preparation is dropped at
/// once, which stops its download and kills its installer's process group;
/// what it left behind is then undone like any failed preparation.
async fn prepare_unless_abandoned(
    inner: &Inner,
    id: &str,
    requested: &Requested,
    mode: UpdateMode,
) -> Result<Prepared, PrepareFailure> {
    match requested {
        Requested::Release { version } => {
            unless_abandoned(inner, id, prepare(&inner.context, id, version, mode)).await
        }
        Requested::Local {
            launch,
            token,
            source_id,
        } => {
            let preparation = prepare_local(&inner.context, launch, id, token, source_id, mode);
            unless_abandoned(inner, id, preparation).await
        }
    }
}

pub(super) async fn unless_abandoned(
    inner: &Inner,
    id: &str,
    preparation: impl std::future::Future<Output = Result<Prepared, PrepareFailure>>,
) -> Result<Prepared, PrepareFailure> {
    {
        tokio::pin!(preparation);
        loop {
            let cancelled = inner.cancel.notified();
            tokio::pin!(cancelled);
            // Listen before looking, so an abandon in between is not missed.
            cancelled.as_mut().enable();
            if !inner.wants(id) {
                break;
            }
            tokio::select! {
                result = &mut preparation => return result,
                () = &mut cancelled => {}
            }
        }
    }
    let dir = inner.context.home.root().join("update").join(id);
    let transaction = if dir.is_dir() {
        Transaction::open(&inner.context.home, &dir).ok()
    } else {
        None
    };
    Err((
        transaction,
        rejection(
            "update_abandoned",
            "the update was cancelled before it started; the installed CCCC was not changed",
        ),
    ))
}

/// Record the preparation's result in the slot. An abandoned or failed
/// preparation is undone before the slot opens again.
pub(super) async fn settle_preparation(
    inner: &Inner,
    id: &str,
    result: Result<Prepared, (Option<Transaction>, UpdateRejection)>,
) -> Result<(), UpdateRejection> {
    let outcome = match result {
        Ok(prepared) => {
            // Check and publish under one lock, so an abandon cannot slip in
            // between and be lost.
            let unpublished = {
                let mut slot = inner.lock();
                if matches!(&*slot, Slot::Busy { id: current, abandoned: false } if current == id) {
                    *slot = Slot::Prepared(Box::new(prepared));
                    None
                } else {
                    Some(prepared)
                }
            };
            let Some(prepared) = unpublished else {
                inner.settle();
                return Ok(());
            };
            Err(with_cleanup(
                &inner.context,
                &prepared.transaction,
                rejection(
                    "update_abandoned",
                    "the update was cancelled before it started; the installed CCCC was not changed",
                ),
            )
            .await)
        }
        Err((Some(transaction), rejection)) => {
            Err(with_cleanup(&inner.context, &transaction, rejection).await)
        }
        Err((None, rejection)) => Err(rejection),
    };
    inner.release(id);
    outcome
}

/// Undo a preparation that will not be used. When its cleanup cannot be
/// confirmed, the rejection says so and how to finish it.
pub(super) async fn with_cleanup(
    context: &UpdateContext,
    transaction: &Transaction,
    mut rejection: UpdateRejection,
) -> UpdateRejection {
    if let Err(error) = undo(context, transaction).await {
        rejection.message = format!(
            "{}; {}",
            rejection.message,
            cleanup_failure(context, transaction, &error)
        );
    }
    rejection
}

pub(super) fn cleanup_failure(
    context: &UpdateContext,
    transaction: &Transaction,
    error: &anyhow::Error,
) -> String {
    format!(
        "the cleanup of update {} could not be confirmed ({error:#}); its files are kept in {}; stop CCCC, then finish it with `{}`",
        transaction.id,
        transaction.dir.display(),
        cleanup_command(context, transaction)
    )
}

pub(super) fn cleanup_command(context: &UpdateContext, transaction: &Transaction) -> String {
    let quote = |path: &Path| shell_words::quote(&path.to_string_lossy()).into_owned();
    format!(
        "{} update --recover {}",
        quote(&context.executable),
        quote(&transaction.dir)
    )
}

/// A transaction directory outlives its update only when the cleanup was not
/// confirmed or the host stopped halfway, possibly still holding the install
/// lock. The next update waits until that is finished.
pub(super) fn refuse_unfinished_cleanup(context: &UpdateContext) -> Result<(), UpdateRejection> {
    let entries = match std::fs::read_dir(context.home.root().join("update")) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(()),
        Err(error) => {
            return Err(rejection(
                "update_state_unreadable",
                format!("could not read this CCCC home's update state: {error}"),
            ));
        }
    };
    for entry in entries.flatten() {
        let Some(id) = entry
            .file_name()
            .to_str()
            .filter(|name| uuid::Uuid::parse_str(name).is_ok_and(|id| !id.is_nil()))
            .map(str::to_owned)
        else {
            continue;
        };
        if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
            let transaction = Transaction {
                id,
                dir: entry.path(),
            };
            // Its creator, such as this very host after a failed cleanup, must
            // stop before the cleanup may run.
            let action = if transaction
                .record()
                .is_ok_and(|record| record.creator.alive())
            {
                "stop CCCC, then finish it with"
            } else {
                "finish it with"
            };
            return Err(rejection(
                "update_cleanup_pending",
                format!(
                    "an earlier update left its files in {}; {action} `{}`",
                    transaction.dir.display(),
                    cleanup_command(context, &transaction)
                ),
            ));
        }
    }
    Ok(())
}

pub(super) fn rejection(code: &str, message: impl Into<String>) -> UpdateRejection {
    UpdateRejection {
        code: code.into(),
        message: message.into(),
    }
}

pub(super) fn release_version(value: &str) -> Result<String, UpdateRejection> {
    let value = value.trim();
    if value.len() > 64 || semver::Version::parse(value).is_err() {
        return Err(rejection(
            "invalid_version",
            "the update version must be a release version such as 0.4.59",
        ));
    }
    Ok(value.to_owned())
}

fn refuse_active_intent(home: &HomeLayout) -> Result<(), UpdateRejection> {
    match attended_update::active(home) {
        Ok(None) => Ok(()),
        Ok(Some(intent)) => Err(rejection(
            "update_in_progress",
            format!(
                "update {} holds this CCCC home: if it is still running, wait for it; if it was interrupted, recover it with `{}`",
                intent.transaction_id,
                intent.recovery_command()
            ),
        )),
        Err(error) => Err(rejection(
            "update_state_unreadable",
            format!("could not read this CCCC home's update state: {error}"),
        )),
    }
}

/// A forced exit can cut short an update that already holds this home. Name the
/// command that finishes it, or why the update state could not be read.
pub(crate) fn forced_exit_update_hint(home: &HomeLayout) -> Option<String> {
    match attended_update::active(home) {
        Ok(None) => None,
        Ok(Some(intent)) => Some(format!(
            "An update was in progress. To recover, run `{}`.",
            intent.recovery_command()
        )),
        Err(error) => Some(format!(
            "could not read this CCCC home's update state: {error}"
        )),
    }
}
