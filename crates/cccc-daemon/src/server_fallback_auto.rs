//! Non-blocking background scheduler for automatic fallback switching and
//! quota-recovery reminders.
//!
//! Invoked alongside the daemon's 5-second automation interval without sharing
//! `AutomationScheduler`'s single-task gate, so waiting for an old process to
//! stop during a switch never stalls Group maintenance or other Groups.
use cccc_core::HomeLayout;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::task::{JoinHandle, JoinSet};

use crate::dispatch_concurrency::DispatchLocks;
use crate::dispatch_timing::Work;
use crate::ops::fallback_auto::{self, PendingAction};

const SHUTDOWN_TIMEOUT: Duration = Duration::from_millis(250);

pub struct FallbackAutoScheduler {
    scan_task: Option<JoinHandle<()>>,
    workers: Arc<tokio::sync::Mutex<JoinSet<()>>>,
    cancelled: Arc<AtomicBool>,
}

impl FallbackAutoScheduler {
    pub fn new() -> Self {
        Self {
            scan_task: None,
            workers: Arc::new(tokio::sync::Mutex::new(JoinSet::new())),
            cancelled: Arc::new(AtomicBool::new(false)),
        }
    }

    pub fn trigger(&mut self, home: HomeLayout, locks: DispatchLocks) {
        if self
            .scan_task
            .as_ref()
            .is_some_and(|task| !task.is_finished())
        {
            return;
        }
        self.scan_task.take();
        let workers = Arc::clone(&self.workers);
        let cancelled = Arc::clone(&self.cancelled);
        self.scan_task = Some(tokio::spawn(async move {
            // Reap any completed switch workers before spawning new ones.
            if let Ok(mut set) = workers.try_lock() {
                while set.try_join_next().is_some() {}
            }
            if cancelled.load(Ordering::Acquire) {
                return;
            }
            let scan_home = home.clone();
            let actions =
                tokio::task::spawn_blocking(move || fallback_auto::scan_actions(&scan_home))
                    .await
                    .unwrap_or_default();
            if cancelled.load(Ordering::Acquire) || actions.is_empty() {
                return;
            }
            for action in actions {
                if cancelled.load(Ordering::Acquire) {
                    break;
                }
                match action {
                    PendingAction::AutoSwitch {
                        ref group_id,
                        ref actor_id,
                        ..
                    } => {
                        let Some(guard) = fallback_auto::try_claim_in_flight(group_id, actor_id)
                        else {
                            continue;
                        };
                        let worker_home = home.clone();
                        let worker_locks = locks.clone();
                        let worker_cancelled = Arc::clone(&cancelled);
                        let gid = group_id.clone();
                        let mut set = workers.lock().await;
                        set.spawn(async move {
                            let _guard = guard;
                            if worker_cancelled.load(Ordering::Acquire) {
                                return;
                            }
                            let started = Instant::now();
                            // Non-blocking try avoids queuing a global writer behind an Actor
                            // startup that needs a read permit for MCP discovery; retries next tick.
                            let Some(permit) = worker_locks.try_global_write() else {
                                return;
                            };
                            let lock = permit.timed(started);
                            if worker_cancelled.load(Ordering::Acquire) {
                                return;
                            }
                            let _ = tokio::task::spawn_blocking(move || {
                                lock.run(Work::Maintenance("fallback_auto_switch", &gid), || {
                                    fallback_auto::execute_auto_switch(&worker_home, action);
                                });
                            })
                            .await;
                        });
                    }
                    PendingAction::NotifySwitched { ref group_id, .. }
                    | PendingAction::NotifyRecovered { ref group_id, .. }
                    | PendingAction::NotifyAmbiguousRateLimit { ref group_id, .. }
                    | PendingAction::NotifyWaitingConfirmation { ref group_id, .. } => {
                        let worker_home = home.clone();
                        let worker_locks = locks.clone();
                        let worker_cancelled = Arc::clone(&cancelled);
                        let gid = group_id.clone();
                        let mut set = workers.lock().await;
                        set.spawn(async move {
                            if worker_cancelled.load(Ordering::Acquire) {
                                return;
                            }
                            let started = Instant::now();
                            let lock = worker_locks.group_write(&gid).await.timed(started);
                            if worker_cancelled.load(Ordering::Acquire) {
                                return;
                            }
                            let _ = tokio::task::spawn_blocking(move || {
                                lock.run(Work::Maintenance("fallback_auto_notice", &gid), || {
                                    fallback_auto::execute_notice(&worker_home, action);
                                });
                            })
                            .await;
                        });
                    }
                }
            }
        }));
    }

    pub async fn finish(&mut self) {
        self.cancelled.store(true, Ordering::Release);
        if let Some(mut task) = self.scan_task.take()
            && tokio::time::timeout(SHUTDOWN_TIMEOUT, &mut task)
                .await
                .is_err()
        {
            task.abort();
            let _ = task.await;
        }
        let mut set = self.workers.lock().await;
        let drain = async { while set.join_next().await.is_some() {} };
        if tokio::time::timeout(SHUTDOWN_TIMEOUT, drain).await.is_err() {
            set.abort_all();
            while set.join_next().await.is_some() {}
        }
    }
}
