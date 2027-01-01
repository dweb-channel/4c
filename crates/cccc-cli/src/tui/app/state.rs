//! `App` construction, daemon snapshot updates, and state selectors.

use super::*;

impl App {
    pub(in crate::tui) fn new(context: Context, host: HostState) -> Self {
        let notice = host.update.as_ref().map(update_notice);
        Self {
            context,
            host,
            sessions: SessionList::default(),
            groups: GroupList::default(),
            members: MemberList::default(),
            action: ActionProgress::default(),
            groups_view: GroupsView::default(),
            sessions_view: SessionsView::default(),
            tasks: TaskSnapshot::default(),
            tasks_view: TasksView::default(),
            pending_summary: pending::Summary::default(),
            pending: pending::Snapshot::default(),
            pending_view: PendingView::default(),
            reply_drafts: HashMap::new(),
            help: Scroll::default(),
            setup: SetupProgress::default(),
            flow: None,
            update: UpdateProgress::default(),
            scheduled_release: None,
            update_flow: None,
            screen: Screen::Main,
            input: String::new(),
            input_cursor: 0,
            completion: 0,
            completion_hidden: false,
            notice,
            interrupts: 0,
            quit_requested: false,
            generation: 0,
            sent: None,
            serial: 0,
            nonce: 0,
        }
    }

    /// Takes the host's latest state. An update result the host has just
    /// learned is shown once, as a notice.
    pub(in crate::tui) fn set_host(&mut self, host: HostState) {
        if host.update != self.host.update
            && let Some(result) = &host.update
        {
            self.notice = Some(update_notice(result));
            // A handover the host could not carry out ends here: the screen
            // that waited for it gives way to the main screen and the result.
            if self
                .update_progress()
                .is_some_and(|progress| progress.handed_over)
            {
                self.update_flow = None;
                if self.screen == Screen::Update {
                    self.screen = Screen::Main;
                }
            }
        }
        self.host = host;
    }

    /// Whether this process is on its way out, whoever asked first.
    pub(in crate::tui) fn stopping(&self) -> bool {
        self.quit_requested || self.interrupts > 0 || self.host.phase != HostPhase::Running
    }

    /// The input loop must paint a newly opened confirmation before it
    /// handles any later input already waiting in the terminal queue.
    pub(in crate::tui) fn confirming(&self) -> bool {
        match self.screen {
            Screen::Groups => self.groups_view.confirm.is_some(),
            Screen::Setup => self
                .flow
                .as_ref()
                .is_some_and(|flow| flow.step == SetupStep::Confirm),
            Screen::Pending => self.pending_view.detail.is_some(),
            Screen::Update => !self.update_options().is_empty(),
            _ => false,
        }
    }

    /// What to read: only what a screen shows. Setup counts for sessions,
    /// since its last step lists the ones that appear.
    pub(in crate::tui) fn want(&self) -> Want {
        let shown = |screens: &[Screen]| !self.stopping() && screens.contains(&self.screen);
        Want {
            sessions: shown(&[Screen::Main, Screen::Setup, Screen::Sessions]),
            groups: shown(&[Screen::Main, Screen::Groups]),
            // Not for a selected group that has left the list.
            members: shown(&[Screen::Groups])
                .then(|| self.selected_group().map(|group| group.group_id.clone()))
                .flatten(),
            tasks: self.task_request(),
            pending_summary: shown(&[Screen::Main, Screen::Groups, Screen::Pending]),
            pending: self.pending_request(),
            nonce: self.nonce,
        }
    }

    pub(super) fn pending_request(&self) -> Option<pending::Request> {
        if self.stopping() || self.screen != Screen::Pending {
            return None;
        }
        Some(pending::Request {
            group_id: self.pending_view.group_id.clone(),
            before: self.pending_view.cursors.last().cloned().flatten(),
            detail: self
                .pending_view
                .detail
                .as_ref()
                .map(|row| row.event.id.clone()),
        })
    }
    pub(in crate::tui) fn selected_pending(&self) -> Option<&pending::Snapshot> {
        (self.pending.request == self.pending_request())
            .then_some(&self.pending)
            .filter(|snapshot| snapshot.request.is_some())
    }
    pub(in crate::tui) fn set_pending(&mut self, snapshot: pending::Snapshot) {
        let matches = snapshot.request == self.pending_request();
        if matches
            && snapshot
                .error
                .as_deref()
                .is_some_and(|error| error.starts_with("cursor_stale:"))
        {
            self.pending_view.cursors = vec![None];
            self.pending_view.selected = None;
            self.notice = Some(Notice::Info(
                "Requests changed; showing the latest page.".into(),
            ));
            self.nonce = self.nonce.wrapping_add(1);
        }
        if matches && let Some(row) = self.pending_view.detail.as_mut() {
            row.update(
                snapshot
                    .page
                    .as_ref()
                    .and_then(|page| page.detail_status.as_ref()),
            );
        }
        self.pending = snapshot;
        if matches
            && self.pending_view.detail.is_none()
            && let Some(page) = self.pending.page.as_ref()
        {
            let selected = self.pending_view.selected.as_deref();
            self.pending_view.selected = page
                .rows
                .iter()
                .find(|row| Some(row.event.id.as_str()) == selected)
                .or_else(|| page.rows.first())
                .map(|row| row.event.id.clone());
        }
    }

    pub(in crate::tui) fn set_pending_summary(&mut self, summary: pending::Summary) {
        self.pending_summary = summary;
        if self.screen == Screen::Groups && !self.group_choices().contains(&self.groups_view.choice)
        {
            self.groups_view.choice = GroupChoice::Tasks;
        }
    }
    pub(in crate::tui) fn current_reply_draft(&self) -> Option<&ReplyDraft> {
        let row = self.pending_view.detail.as_ref()?;
        self.reply_drafts
            .get(&(self.pending_view.group_id.clone(), row.event.id.clone()))
    }
    pub(in crate::tui) fn set_reply_progress(&mut self, progress: pending::Progress) {
        let Some((command, outcome)) = progress.last else {
            return;
        };
        let key = (command.group_id.clone(), command.event_id.clone());
        let Some(draft) = self.reply_drafts.get_mut(&key) else {
            return;
        };
        if draft.attempt.as_ref() != Some(&command) || !draft.sending {
            return;
        }
        draft.sending = false;
        match outcome {
            ReplyOutcome::Recorded => {
                draft.closed = Some(ReplyStatus::Answered);
                draft.confirmed = true;
                draft.attempt = None;
                draft.uncertain = false;
            }
            ReplyOutcome::Closed(state) => {
                draft.closed = Some(state);
                draft.confirmed = false;
                draft.attempt = None;
                draft.uncertain = false;
            }
            ReplyOutcome::Rejected(code)
                if !draft.uncertain || pending::after_idempotency_lookup(&code) =>
            {
                draft.error = Some(code);
                draft.attempt = None;
                draft.uncertain = false;
            }
            ReplyOutcome::Rejected(_) | ReplyOutcome::Uncertain => {
                draft.uncertain = true;
                draft.error = Some("Answer outcome unknown; retry the same answer.".into());
            }
        }
        self.nonce = self.nonce.wrapping_add(1);
    }

    pub(super) fn task_request(&self) -> Option<TaskRequest> {
        if self.stopping() {
            return None;
        }
        match self.screen {
            Screen::Groups if self.groups_view.confirm.is_none() => self
                .selected_group()
                .map(|group| TaskRequest::open(group.group_id.clone())),
            Screen::Tasks => Some(self.tasks_view.request()),
            _ => None,
        }
    }

    pub(in crate::tui) fn selected_tasks(&self) -> Option<&TaskSnapshot> {
        (self.tasks.request == self.task_request())
            .then_some(&self.tasks)
            .filter(|snapshot| snapshot.request.is_some())
    }

    pub(in crate::tui) fn set_tasks(&mut self, tasks: TaskSnapshot) {
        self.tasks = tasks;
        if self.screen == Screen::Tasks && !self.tasks_view.details {
            let selection = self
                .selected_tasks()
                .and_then(TaskSnapshot::page)
                .and_then(|page| {
                    let selected = self.tasks_view.selected.as_deref();
                    page.tasks
                        .iter()
                        .find(|task| Some(task.id.as_str()) == selected)
                        .or_else(|| page.tasks.first())
                        .map(|task| task.id.clone())
                });
            if self.selected_tasks().and_then(TaskSnapshot::page).is_some() {
                self.tasks_view.selected = selection;
            }
        }
    }

    pub(in crate::tui) fn set_groups(&mut self, groups: GroupList) {
        self.groups = groups;
        if self.groups_view.selected.is_none() {
            self.groups_view.selected = self
                .groups
                .groups
                .first()
                .map(|group| group.group_id.clone());
        }
        if self.screen == Screen::Groups && !self.group_choices().contains(&self.groups_view.choice)
        {
            self.groups_view.choice = GroupChoice::Tasks;
        }
    }

    /// The selected group, unless it has left the list.
    pub(in crate::tui) fn selected_group(&self) -> Option<&GroupSummary> {
        self.groups.find(self.groups_view.selected.as_deref()?)
    }

    pub(in crate::tui) fn group_choices(&self) -> Vec<GroupChoice> {
        let Some(group) = self.selected_group() else {
            return Vec::new();
        };
        let mut choices = match group.status {
            // A stopped Group whose agents may still run keeps Stop.
            GroupStatus::Stopped if group.running_actors != Some(0) => {
                vec![GroupChoice::Tasks, GroupChoice::Start, GroupChoice::Stop]
            }
            GroupStatus::Stopped => vec![GroupChoice::Tasks, GroupChoice::Start],
            GroupStatus::Paused => vec![GroupChoice::Tasks, GroupChoice::Resume, GroupChoice::Stop],
            GroupStatus::Offline
            | GroupStatus::Running
            | GroupStatus::Idle
            | GroupStatus::Unknown => {
                vec![GroupChoice::Tasks, GroupChoice::Start, GroupChoice::Stop]
            }
        };
        if self
            .pending_summary
            .count(&group.group_id)
            .is_some_and(|count| !matches!(count, ReplyCount::Fresh(0)))
        {
            choices.push(GroupChoice::Pending);
        }
        choices
    }

    /// The selected group's members, once read for that group.
    pub(in crate::tui) fn selected_members(&self) -> Option<&MemberList> {
        (self.groups_view.selected.as_deref() == Some(self.members.group_id.as_str()))
            .then_some(&self.members)
    }

    /// Take the action task's progress, and report an action that ended.
    pub(in crate::tui) fn set_action(&mut self, progress: ActionProgress) {
        let serial = |last: &Option<(GroupCommand, Outcome)>| {
            last.as_ref().map(|(command, _)| command.serial)
        };
        if serial(&progress.last) != serial(&self.action.last)
            && let Some((command, outcome)) = &progress.last
        {
            let name = text::fit(&text::one_line(&command.name), 32);
            let verb = command.action.verb();
            self.notice = Some(match outcome {
                Outcome::Done => Notice::Info(format!("{name}: {verb} done.")),
                Outcome::Failed(error) => Notice::Error(format!(
                    "Could not {verb} {name}: {}",
                    text::one_line(error)
                )),
                Outcome::Unknown(error) => Notice::Error(format!(
                    "{name}: {verb} not confirmed ({}); check its state.",
                    text::one_line(error)
                )),
            });
            if self
                .sent
                .as_ref()
                .is_some_and(|sent| sent.serial == command.serial)
            {
                self.sent = None;
            }
            // Whatever happened, show what the daemon has now.
            self.nonce += 1;
        }
        self.action = progress;
    }

    /// The action on its way to the daemon or waiting for its answer.
    pub(in crate::tui) fn busy_action(&self) -> Option<&GroupCommand> {
        self.action.running.as_ref().or(self.sent.as_ref())
    }

    pub(in crate::tui) fn set_sessions(&mut self, sessions: SessionList) {
        if let Some(flow) = &mut self.flow
            && flow.known.is_none()
            && sessions.last_ok.is_some()
        {
            flow.known = Some(source_ids(&sessions));
        }
        self.sessions = sessions;
        if self.sessions_view.selected.is_none() {
            self.sessions_view.selected = self
                .sessions
                .sources
                .first()
                .map(|source| source.source_id.clone());
        }
    }

    /// The current visit's checks, once they are all in.
    pub(in crate::tui) fn checks(&self) -> Option<&[SetupInspection]> {
        let flow = self.flow.as_ref()?;
        (self.setup.generation == flow.generation
            && !self.setup.checking
            && self.setup.checks.len() == RUNTIMES.len())
        .then_some(self.setup.checks.as_slice())
    }

    /// The current visit's install rows, once the install has started.
    pub(in crate::tui) fn installs(&self) -> Option<&[(LocalSessionRuntime, InstallState)]> {
        let flow = self.flow.as_ref()?;
        (flow.install_sent
            && self.setup.generation == flow.generation
            && !self.setup.installs.is_empty())
        .then_some(self.setup.installs.as_slice())
    }

    /// From the moment install is asked for until every app has an outcome.
    pub(in crate::tui) fn install_running(&self) -> bool {
        self.flow.as_ref().is_some_and(|flow| flow.install_sent)
            && self.installs().is_none_or(|_| self.setup.installing())
    }

    /// Sessions that appeared after the flow started.
    pub(in crate::tui) fn new_sessions(&self) -> Vec<&LocalSessionSource> {
        let Some(known) = self.flow.as_ref().and_then(|flow| flow.known.as_ref()) else {
            return Vec::new();
        };
        self.sessions
            .sources
            .iter()
            .filter(|source| !known.contains(&source.source_id))
            .collect()
    }

    pub(in crate::tui) fn picked(&self) -> Vec<LocalSessionRuntime> {
        let Some(flow) = &self.flow else {
            return Vec::new();
        };
        RUNTIMES
            .iter()
            .zip(flow.picked)
            .filter_map(|(runtime, picked)| picked.then_some(*runtime))
            .collect()
    }
}
