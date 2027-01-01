//! Post-relay confirmation, agent/terminal observation, and status summaries.

use super::*;

/// After the relay: the daemon is ready and the Web listens on the new
/// program, so the previous files can go and ordinary starts may resume. The
/// result names the agents the update stopped or kept, as found now. An error
/// says what is left to do.
pub(crate) async fn confirm(
    home: &HomeLayout,
    transaction: &Transaction,
    record: &RelayRecord,
) -> Result<UpdateAgents, String> {
    let Some(install_dir) = record.source.release_dir() else {
        return confirm_local(home, transaction, record).await;
    };
    let context = UpdateContext::for_installation(home, install_dir.to_path_buf());
    let run = run_phase(&context, transaction, "confirm", None, PHASE_TIMEOUT).await;
    let confirmed = matches!(
        &run,
        Ok(run) if run.success && run.reported("CCCC_INSTALL_CONFIRMED", &record.to_version)
    );
    let problem = if !confirmed {
        let reason = match run {
            Ok(run) => run.problem(),
            Err(error) => format!("{error:#}"),
        };
        Some(format!(
            "CCCC {} is running, but the update could not be confirmed: {reason}. Recovery restores the previous version if its backup is available. Stop CCCC, then use the same CCCC_HOME to run `{}`.",
            record.to_version,
            recovery_command(home)
        ))
    } else if let Err(error) = attended_update::disarm(home, &transaction.id) {
        Some(format!(
            "CCCC {} is running. The installer confirmed this build and discarded the backup, but CCCC could not clear the update record: {error}. Stop CCCC, then use the same CCCC_HOME to run `{}`.",
            record.to_version,
            recovery_command(home)
        ))
    } else {
        None
    };
    if let Some(problem) = problem {
        cccc_runtime::diagnostic(format_args!("{problem}"));
        record_result(home, record, "unconfirmed", agents_not_observed());
        return Err(problem);
    }
    let observing = record_first(home, record, "installed");
    transaction.remove();
    cccc_runtime::diagnostic(format_args!(
        "[cccc] Updated CCCC {} to {}",
        record.from_version, record.to_version
    ));
    Ok(record_agents(home, record, "installed", observing).await)
}

/// A local restart replaced no files: once it runs, ordinary
/// starts may resume.
async fn confirm_local(
    home: &HomeLayout,
    transaction: &Transaction,
    record: &RelayRecord,
) -> Result<UpdateAgents, String> {
    if let Err(error) = attended_update::disarm(home, &transaction.id) {
        let problem = format!(
            "CCCC {} is running, but CCCC could not clear its restart record: {error}. Recovery leaves the program files in place. Stop CCCC, then use the same CCCC_HOME to run `{}`.",
            record.to_version,
            recovery_command(home)
        );
        cccc_runtime::diagnostic(format_args!("{problem}"));
        record_result(home, record, "unconfirmed", agents_not_observed());
        return Err(problem);
    }
    let observing = record_first(home, record, "restarted");
    transaction.remove();
    cccc_runtime::diagnostic(format_args!("[cccc] Restarted CCCC {}", record.to_version));
    Ok(record_agents(home, record, "restarted", observing).await)
}

/// Record the result at once. When its stop named agents, they are recorded
/// as not yet confirmed while the host looks for them.
fn record_first(home: &HomeLayout, record: &RelayRecord, result: &str) -> Option<Observing> {
    let Some(stopped) = &record.stopped else {
        record_result(home, record, result, agents_not_observed());
        return None;
    };
    let observing = Observing::start();
    let mut agents = named(home, first_look(stopped));
    agents.state = "observing".into();
    record_result(home, record, result, agents);
    Some(observing)
}

/// What a stop receipt alone says, recorded before anything is looked for, so that a host
/// that exits before looking still leaves every agent and Group terminal on the record: what
/// it kept is unconfirmed until seen again, and a Group terminal it stopped stays stopped.
pub(super) fn first_look(stopped: &ShutdownReport) -> Reconciled {
    let kept_terminals: &[GroupTerminalIdentity] = match stopped.mode {
        ShutdownMode::PreserveAgents => &stopped.retained_group_terminals,
        ShutdownMode::Stop => &[],
    };
    Reconciled {
        unconfirmed: expected(stopped)
            .iter()
            .chain(&stopped.unconfirmed)
            .cloned()
            .collect(),
        terminals_unconfirmed: kept_terminals
            .iter()
            .chain(&stopped.unconfirmed_group_terminals)
            .cloned()
            .collect(),
        terminals_not_back: stopped.stopped_group_terminals.clone(),
        ..Reconciled::default()
    }
}

/// Look for the agents of a result just recorded and record what was found,
/// unless a later update's result has replaced it meanwhile.
async fn record_agents(
    home: &HomeLayout,
    record: &RelayRecord,
    result: &str,
    observing: Option<Observing>,
) -> UpdateAgents {
    let (Some(_observing), Some(stopped)) = (observing, &record.stopped) else {
        return agents_not_observed();
    };
    let agents = observe_agents(home, stopped).await;
    let last: Option<LastResult> =
        cccc_core::fs::read_json(&home.root().join("update/last.json")).ok();
    if last.is_some_and(|last| last.transaction == record.transaction) {
        record_result(home, record, result, agents.clone());
    }
    agents
}

/// The agents a stop receipt says the update kept or stopped.
fn expected(stopped: &ShutdownReport) -> &[AgentIdentity] {
    match stopped.mode {
        ShutdownMode::PreserveAgents => &stopped.retained,
        ShutdownMode::Stop => &stopped.confirmed_stopped,
    }
}

/// Look for the agents the stop receipt names, for a few seconds after CCCC
/// is back: one kept running should be found with the same launch, one
/// stopped with a launch of its own. What one look proves stays proven.
async fn observe_agents(home: &HomeLayout, stopped: &ShutdownReport) -> UpdateAgents {
    let limit = Instant::now() + AGENTS_OBSERVE_LIMIT;
    let mut deadline = Instant::now() + AGENTS_OBSERVE_BUDGET;
    let mut titles = Titles::new(home);
    let retired: Vec<_> = stopped
        .confirmed_stopped
        .iter()
        .filter(|identity| {
            titles
                .member(
                    &identity.group_id,
                    &identity.actor_id,
                    Some(&identity.actor_created_at),
                )
                .is_some_and(|actor| {
                    if actor.profile_id.is_empty() {
                        actor.runtime.is_retired()
                    } else {
                        cccc_core::profiles::ProfileStore::configured_runtime(
                            home,
                            &actor.profile_id,
                            &actor.profile_scope,
                            &actor.profile_owner,
                        )
                        .ok()
                        .flatten()
                        .is_some_and(cccc_contracts::ActorRuntime::is_retired)
                    }
                })
        })
        .cloned()
        .collect();
    let mut found = Reconciled::default();
    loop {
        let budget = deadline
            .saturating_duration_since(Instant::now())
            .clamp(Duration::from_millis(500), Duration::from_secs(3));
        let observed = cccc_daemon::session_owner::observations(home, budget)
            .await
            .ok();
        let proven_before = found.proven();
        found = reconcile(stopped, observed.as_ref(), &found, &retired);
        if found.proven() > proven_before {
            deadline = observe_deadline(Instant::now(), limit);
        }
        if found.settled || Instant::now() >= deadline {
            return named(home, found);
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
}

/// When a look that just found another agent ends: a full wait from now,
/// never past the overall limit.
pub(super) fn observe_deadline(now: Instant, limit: Instant) -> Instant {
    (now + AGENTS_OBSERVE_BUDGET).min(limit)
}

/// The agents and Group terminals a stop receipt names, as one observation found them.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Reconciled {
    pub(super) reattached: Vec<AgentIdentity>,
    pub(super) restarted: Vec<AgentIdentity>,
    pub(super) not_back: Vec<AgentIdentity>,
    pub(super) unconfirmed: Vec<AgentIdentity>,
    /// Kept Group terminals whose same shell was found running.
    pub(super) terminals_retained: Vec<GroupTerminalIdentity>,
    pub(super) terminals_not_back: Vec<GroupTerminalIdentity>,
    pub(super) terminals_unconfirmed: Vec<GroupTerminalIdentity>,
    /// Every agent and Group terminal the update kept or stopped was found running.
    pub(super) settled: bool,
}

impl Reconciled {
    /// How many agents some look has found back. What one look proves stays
    /// proven, so this never falls between looks.
    pub(super) fn proven(&self) -> usize {
        self.reattached.len() + self.restarted.len()
    }
}

/// Each agent the receipt names, as this observation found it. One that an
/// `earlier` look found kept or started again stays so, with the launch then
/// found: a holder that does not answer now does not undo that.
pub(super) fn reconcile(
    stopped: &ShutdownReport,
    observed: Option<&AgentObservations>,
    earlier: &Reconciled,
    retired: &[AgentIdentity],
) -> Reconciled {
    let same_agent = |one: &AgentIdentity, other: &AgentIdentity| {
        one.group_id == other.group_id
            && one.actor_id == other.actor_id
            && one.actor_created_at == other.actor_created_at
    };
    let keep = stopped.mode == ShutdownMode::PreserveAgents;
    let mut found = Reconciled {
        settled: true,
        ..Reconciled::default()
    };
    for identity in expected(stopped) {
        let proven = |list: &[AgentIdentity]| {
            list.iter()
                .find(|proven| same_agent(proven, identity))
                .cloned()
        };
        if let Some(proven) = proven(&earlier.reattached) {
            found.reattached.push(proven);
            continue;
        }
        if let Some(proven) = proven(&earlier.restarted) {
            found.restarted.push(proven);
            continue;
        }
        let running = observed.and_then(|observed| {
            observed
                .running
                .iter()
                .find(|running| same_agent(running, identity))
        });
        // A launch without a known generation proves neither.
        let known = identity.generation.is_some();
        match running {
            // Kept: the same launch, with the holder that kept it.
            Some(running)
                if keep
                    && known
                    && identity.owner_id.is_some()
                    && running.generation == identity.generation
                    && running.owner_id == identity.owner_id =>
            {
                found.reattached.push(running.clone());
            }
            // Started again, with a launch of its own.
            Some(running)
                if known
                    && running.generation.is_some()
                    && running.generation != identity.generation =>
            {
                found.restarted.push(running.clone());
            }
            _ => {
                let unknown = running.is_some()
                    || observed.is_none_or(|observed| {
                        !observed.unavailable_owners.is_empty()
                            || observed
                                .unconfirmed
                                .iter()
                                .any(|other| same_agent(other, identity))
                    });
                // A retired member intentionally stopped for the update will
                // stay stopped. Confirm absence without calling it a restart.
                if !keep
                    && !unknown
                    && retired.iter().any(|other| same_agent(other, identity))
                    && observed.is_some_and(|observed| {
                        observed
                            .running
                            .iter()
                            .chain(&observed.unconfirmed)
                            .all(|other| {
                                other.group_id != identity.group_id
                                    || other.actor_id != identity.actor_id
                            })
                    })
                {
                    found.not_back.push(identity.clone());
                    continue;
                }
                found.settled = false;
                // Only a kept agent's absence is evidence: every holder answered
                // and none holds it. After a restart the daemon starts agents
                // again in the background, one by one, so one not seen yet may
                // still start.
                if unknown || !keep {
                    found.unconfirmed.push(identity.clone());
                } else {
                    found.not_back.push(identity.clone());
                }
            }
        }
    }
    // A kept Group terminal is back when the same shell runs under the same owner. One the
    // update stopped stays stopped (the next one opened is a new shell): it is reported as
    // not running at once, without being looked for.
    if keep {
        for terminal in &stopped.retained_group_terminals {
            if earlier.terminals_retained.contains(terminal)
                || observed
                    .is_some_and(|observed| observed.group_terminals.running.contains(terminal))
            {
                found.terminals_retained.push(terminal.clone());
                continue;
            }
            found.settled = false;
            // As for a kept agent, only absence with every holder answering is evidence.
            let unknown = observed.is_none_or(|observed| {
                !observed.unavailable_owners.is_empty()
                    || observed
                        .group_terminals
                        .unconfirmed
                        .iter()
                        .any(|other| other.group_id == terminal.group_id)
            });
            if unknown {
                found.terminals_unconfirmed.push(terminal.clone());
            } else {
                found.terminals_not_back.push(terminal.clone());
            }
        }
    }
    found
        .terminals_not_back
        .extend(stopped.stopped_group_terminals.iter().cloned());
    // What the stop itself could not confirm stays unconfirmed.
    found
        .unconfirmed
        .extend(stopped.unconfirmed.iter().cloned());
    found
        .terminals_unconfirmed
        .extend(stopped.unconfirmed_group_terminals.iter().cloned());
    found
}

/// Agents' current titles, each Group read once. The daemon names agents by
/// ID; the person reading a result knows them by title.
pub(super) struct Titles {
    store: Option<cccc_core::GroupStore>,
    groups: std::collections::BTreeMap<String, Option<cccc_core::GroupDoc>>,
}

impl Titles {
    fn new(home: &HomeLayout) -> Self {
        Self {
            store: cccc_core::GroupStore::new(home.clone()).ok(),
            groups: std::collections::BTreeMap::new(),
        }
    }

    /// The title of `actor_id`, while it is still the agent created at
    /// `created_at` when that is known.
    fn title(
        &mut self,
        group_id: &str,
        actor_id: &str,
        created_at: Option<&str>,
    ) -> Option<String> {
        self.member(group_id, actor_id, created_at)
            .map(|actor| actor.title.trim().to_owned())
            .filter(|title| !title.is_empty())
    }

    /// The Group's current title, when it has one.
    fn group_title(&mut self, group_id: &str) -> Option<String> {
        self.group(group_id)
            .map(|group| group.title.trim().to_owned())
            .filter(|title| !title.is_empty())
    }

    fn group(&mut self, group_id: &str) -> Option<&cccc_core::GroupDoc> {
        let store = self.store.as_ref();
        self.groups
            .entry(group_id.to_owned())
            .or_insert_with(|| store.and_then(|store| store.load(group_id).ok()))
            .as_ref()
    }

    fn member(
        &mut self,
        group_id: &str,
        actor_id: &str,
        created_at: Option<&str>,
    ) -> Option<&cccc_contracts::Actor> {
        self.group(group_id)?.actors.iter().find(|actor| {
            actor.id == actor_id && created_at.is_none_or(|created| actor.created_at == created)
        })
    }
}

/// Name each agent a refusal is about as "Group / agent" by current titles,
/// or by ID where there is none: agents in different Groups often share a name.
pub(crate) fn name_refusals(home: &HomeLayout, decision: &mut KeepDecision) {
    let mut titles = Titles::new(home);
    for refusal in &mut decision.refusals {
        if let (Some(group_id), Some(actor_id)) = (&refusal.group_id, &refusal.actor_id) {
            let group = titles
                .group_title(group_id)
                .unwrap_or_else(|| group_id.clone());
            let agent = titles
                .title(group_id, actor_id, None)
                .unwrap_or_else(|| actor_id.clone());
            refusal.display_name = Some(format!("{group} / {agent}"));
        }
    }
}

/// Name each agent by its current title, while it is still the same agent.
pub(super) fn named(home: &HomeLayout, found: Reconciled) -> UpdateAgents {
    let mut titles = Titles::new(home);
    let mut name = |identity: &AgentIdentity| UpdateAgent {
        group_id: identity.group_id.clone(),
        actor_id: identity.actor_id.clone(),
        actor_created_at: identity.actor_created_at.clone(),
        generation: identity.generation.clone(),
        owner_id: identity.owner_id.clone(),
        title: titles.title(
            &identity.group_id,
            &identity.actor_id,
            Some(&identity.actor_created_at),
        ),
    };
    let mut names = |list: Vec<AgentIdentity>| list.iter().map(&mut name).collect::<Vec<_>>();
    let unconfirmed = names(found.unconfirmed);
    let reattached = names(found.reattached);
    let restarted = names(found.restarted);
    let not_back = names(found.not_back);
    let mut terminal = |identity: GroupTerminalIdentity| UpdateGroupTerminal {
        title: titles.group_title(&identity.group_id),
        group_id: identity.group_id,
        generation: identity.generation,
        owner_id: identity.owner_id,
    };
    let group_terminals = UpdateGroupTerminals {
        retained: found
            .terminals_retained
            .into_iter()
            .map(&mut terminal)
            .collect(),
        not_back: found
            .terminals_not_back
            .into_iter()
            .map(&mut terminal)
            .collect(),
        unconfirmed: found
            .terminals_unconfirmed
            .into_iter()
            .map(&mut terminal)
            .collect(),
    };
    UpdateAgents {
        state: if unconfirmed.is_empty() && group_terminals.unconfirmed.is_empty() {
            "observed"
        } else {
            "unconfirmed"
        }
        .into(),
        reattached,
        restarted,
        not_back,
        unconfirmed,
        group_terminals,
    }
}

/// The agents a result names, for the terminal's one-line notice. Those not
/// found or not confirmed lead, so a narrow terminal still shows them.
pub(crate) fn agents_line(agents: &UpdateAgents) -> String {
    let names = |list: &[UpdateAgent]| {
        list.iter()
            .map(|agent| {
                agent
                    .title
                    .clone()
                    .unwrap_or_else(|| agent.actor_id.clone())
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let groups = |list: &[UpdateGroupTerminal]| {
        list.iter()
            .map(|terminal| {
                terminal
                    .title
                    .clone()
                    .unwrap_or_else(|| terminal.group_id.clone())
            })
            .collect::<Vec<_>>()
            .join(", ")
    };
    let terminals = &agents.group_terminals;
    [
        ("Not running", names(&agents.not_back)),
        ("Could not be confirmed", names(&agents.unconfirmed)),
        ("Group terminals not running", groups(&terminals.not_back)),
        (
            "Group terminals that could not be confirmed",
            groups(&terminals.unconfirmed),
        ),
        ("Kept running", names(&agents.reattached)),
        ("Restarted", names(&agents.restarted)),
        ("Group terminals kept running", groups(&terminals.retained)),
    ]
    .into_iter()
    .filter(|(_, list)| !list.is_empty())
    .map(|(label, list)| format!("{label}: {list}."))
    .collect::<Vec<_>>()
    .join(" ")
}
