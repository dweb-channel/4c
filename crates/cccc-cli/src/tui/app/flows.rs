//! Sessions, runtime setup, and self-update interactive TUI flows.

use super::*;

impl App {
    pub(in crate::tui) fn selected_source(&self) -> Option<&LocalSessionSource> {
        let selected = self.sessions_view.selected.as_deref()?;
        self.sessions
            .sources
            .iter()
            .find(|source| source.source_id == selected)
    }

    pub(super) fn sessions_key(&mut self, code: KeyCode, press: bool) {
        if is_back(code) {
            if self.sessions_view.details {
                self.sessions_view.details = false;
            } else {
                self.screen = Screen::Main;
            }
            return;
        }
        let code = match code {
            KeyCode::Char('j') => KeyCode::Down,
            KeyCode::Char('k') => KeyCode::Up,
            other => other,
        };
        if self.sessions_view.details {
            self.sessions_view.scroll.by(code);
            return;
        }
        if code == KeyCode::Enter && press && self.selected_source().is_some() {
            self.sessions_view.details = true;
            self.sessions_view.scroll = Scroll::default();
            return;
        }
        let count = self.sessions.sources.len();
        if count == 0 {
            return;
        }
        let current = self
            .sessions
            .sources
            .iter()
            .position(|source| Some(&source.source_id) == self.sessions_view.selected.as_ref());
        let page = usize::from(self.sessions_view.page.get().max(1));
        let Some(next) = selection_index(code, current, count, page) else {
            return;
        };
        self.sessions_view.selected = Some(self.sessions.sources[next].source_id.clone());
    }

    pub(super) fn open_setup(&mut self) -> Effect {
        self.generation += 1;
        self.flow = Some(SetupFlow {
            generation: self.generation,
            step: SetupStep::Select,
            confirm_choice: ConfirmChoice::Cancel,
            cursor: 0,
            picked: [false; RUNTIMES.len()],
            known: self
                .sessions
                .last_ok
                .is_some()
                .then(|| source_ids(&self.sessions)),
            install_sent: false,
            scroll: Scroll::default(),
        });
        self.screen = Screen::Setup;
        Effect::Setup(SetupCommand::Check {
            generation: self.generation,
        })
    }

    pub(super) fn setup_key(&mut self, code: KeyCode, press: bool) -> Option<Effect> {
        let step = self.flow.as_ref()?.step;
        let scroll_key = match step {
            SetupStep::Select => false,
            SetupStep::Confirm => matches!(
                code,
                KeyCode::PageUp | KeyCode::PageDown | KeyCode::Home | KeyCode::End
            ),
            SetupStep::Finish => true,
        };
        if scroll_key
            && let Some(flow) = &mut self.flow
            && flow.scroll.by(code)
        {
            return None;
        }
        match step {
            SetupStep::Select => self.select_key(code, press),
            SetupStep::Confirm => {
                if code == KeyCode::Enter && press {
                    if self.flow.as_ref()?.confirm_choice == ConfirmChoice::Cancel {
                        self.flow.as_mut()?.go(SetupStep::Select);
                        return None;
                    }
                    let runtimes = self.picked();
                    let flow = self.flow.as_mut()?;
                    flow.go(SetupStep::Finish);
                    flow.install_sent = true;
                    return Some(Effect::Setup(SetupCommand::Install {
                        generation: flow.generation,
                        runtimes,
                    }));
                }
                if is_back(code)
                    && let Some(flow) = &mut self.flow
                {
                    flow.go(SetupStep::Select);
                } else if let Some(flow) = &mut self.flow {
                    match code {
                        KeyCode::Up | KeyCode::Char('k') => {
                            flow.confirm_choice = ConfirmChoice::Cancel
                        }
                        KeyCode::Down | KeyCode::Char('j') => {
                            flow.confirm_choice = ConfirmChoice::Proceed
                        }
                        _ => {}
                    }
                }
                None
            }
            SetupStep::Finish => {
                if self.install_running() {
                    // The only way out of a running install is to cancel it.
                    return (is_back(code) && press).then_some(Effect::Setup(SetupCommand::Cancel));
                }
                if (is_back(code) || code == KeyCode::Enter) && press {
                    self.close_setup();
                }
                None
            }
        }
    }

    pub(super) fn select_key(&mut self, code: KeyCode, press: bool) -> Option<Effect> {
        if is_back(code) {
            self.close_setup();
            // Ends a check still running; nothing else can be running here.
            return Some(Effect::Setup(SetupCommand::Cancel));
        }
        let selectable: Vec<bool> = match self.checks() {
            Some(checks) => checks.iter().map(pickable).collect(),
            None => return None,
        };
        let flow = self.flow.as_mut()?;
        match code {
            KeyCode::Up => flow.cursor = flow.cursor.saturating_sub(1),
            KeyCode::Down => flow.cursor = (flow.cursor + 1).min(RUNTIMES.len()),
            KeyCode::Enter | KeyCode::Char(' ')
                if press && flow.cursor < RUNTIMES.len() && selectable[flow.cursor] =>
            {
                flow.picked[flow.cursor] = !flow.picked[flow.cursor];
                self.notice = None;
            }
            KeyCode::Enter if press && flow.cursor == RUNTIMES.len() => {
                if flow.picked.contains(&true) {
                    flow.go(SetupStep::Confirm);
                    self.notice = None;
                } else {
                    self.notice = Some(Notice::Info("Pick at least one app first.".into()));
                }
            }
            _ => {}
        }
        None
    }

    /// These commands explicitly ask for one release or local restart check.
    pub(super) fn open_update(&mut self, scope: UpdateCheckScope) -> Option<Effect> {
        let unavailable = match scope {
            UpdateCheckScope::Local if !self.context.local_restart => {
                Some("This CCCC cannot restart itself here.")
            }
            _ if self.context.update == UpdateOffer::Unavailable => {
                Some("This CCCC cannot check for updates here. Run `cccc update --check`.")
            }
            _ => None,
        };
        if let Some(message) = unavailable {
            self.notice = Some(Notice::Error(message.into()));
            return None;
        }
        self.generation += 1;
        self.update_flow = Some(UpdateFlow {
            generation: self.generation,
            scope,
            choice: UpdateChoice::Cancel,
            started: false,
        });
        self.screen = Screen::Update;
        Some(Effect::Update(UpdateCommand::Check {
            generation: self.generation,
            scope,
        }))
    }

    /// This visit's progress; nothing until the worker has taken it up.
    pub(in crate::tui) fn update_progress(&self) -> Option<&UpdateProgress> {
        let flow = self.update_flow.as_ref()?;
        (self.update.generation == flow.generation).then_some(&self.update)
    }

    /// What this visit's confirmation offers, in order, each with whether it
    /// can be chosen. Once the check settles, a usable local program or a
    /// newer release follows Cancel.
    pub(in crate::tui) fn update_options(&self) -> Vec<(UpdateChoice, bool)> {
        let mut options = Vec::new();
        if self.update_flow.as_ref().is_none_or(|flow| flow.started) {
            return options;
        }
        let Some(progress) = self.update_progress() else {
            return options;
        };
        if progress.checking
            || progress.preparing.is_some()
            || progress.handed_over
            || progress.rejected.is_some()
            || progress.given_up
        {
            return options;
        }
        let Some(check) = progress.check.as_ref() else {
            return options;
        };
        if let Some(candidate) = self.offered_local(check).and_then(LocalBuild::candidate) {
            options.push((UpdateChoice::KeepAgents, candidate.keep.allowed));
            options.push((UpdateChoice::RestartAgents, true));
        }
        if self.offered_release(check).is_some() {
            if self.context.release_keep {
                options.push((UpdateChoice::ReleaseKeep, true));
            }
            options.push((UpdateChoice::Release, true));
        }
        if !options.is_empty() {
            options.insert(0, (UpdateChoice::Cancel, true));
        }
        options
    }

    /// The program a restart would run, when this host offers one.
    pub(in crate::tui) fn offered_local<'a>(
        &self,
        check: &'a cccc_web::UpdateCheck,
    ) -> Option<&'a LocalBuild> {
        check.local.as_ref().filter(|local| {
            self.context.local_restart
                && self
                    .update_flow
                    .as_ref()
                    .is_some_and(|flow| flow.scope == UpdateCheckScope::Local)
                && local.candidate().is_some()
        })
    }

    /// The newer release an update would install, when this host offers one.
    pub(super) fn offered_release<'a>(&self, check: &'a cccc_web::UpdateCheck) -> Option<&'a str> {
        (self.context.update == UpdateOffer::InPlace
            && self
                .update_flow
                .as_ref()
                .is_some_and(|flow| flow.scope == UpdateCheckScope::Release)
            && matches!(check.status.as_deref(), Some("newer" | "channel_switch")))
        .then_some(check.latest.as_deref())
        .flatten()
    }

    /// What confirming `choice` asks the host for, and the version it names.
    pub(super) fn update_request(&self, choice: UpdateChoice) -> Option<(UpdateRequest, String)> {
        let check = self.update_progress()?.check.as_ref()?;
        let mode = match choice {
            UpdateChoice::Cancel => return None,
            UpdateChoice::Release | UpdateChoice::ReleaseKeep => {
                let version = self.offered_release(check)?.to_owned();
                let source = UpdateSource::Release {
                    version: version.clone(),
                };
                let mode = if choice == UpdateChoice::ReleaseKeep {
                    UpdateMode::Keep
                } else {
                    UpdateMode::Restart
                };
                return Some((UpdateRequest { source, mode }, version));
            }
            UpdateChoice::KeepAgents => UpdateMode::Keep,
            UpdateChoice::RestartAgents => UpdateMode::Restart,
        };
        let candidate = self.offered_local(check)?.candidate()?;
        let source = UpdateSource::Local {
            token: candidate.token.clone(),
            source_id: candidate.source_id.clone(),
        };
        Some((UpdateRequest { source, mode }, candidate.version.clone()))
    }

    pub(super) fn update_key(&mut self, code: KeyCode, press: bool) -> Option<Effect> {
        let progress = self.update_progress();
        if progress.is_some_and(|progress| progress.handed_over) {
            return None;
        }
        // Confirmed but not yet answered, as when the worker has not taken the
        // start up yet: nothing may replace this visit meanwhile.
        let started = self.update_flow.as_ref().is_some_and(|flow| flow.started)
            && !progress.is_some_and(|progress| progress.rejected.is_some() || progress.given_up);
        if started || progress.is_some_and(|progress| progress.preparing.is_some()) {
            // The only way out of a preparation is to give the update up.
            return (is_back(code) && press).then_some(Effect::Update(UpdateCommand::Cancel));
        }
        if is_back(code) {
            self.screen = Screen::Main;
            self.update_flow = None;
            // Ends a check still running; nothing else can be running here.
            return Some(Effect::Update(UpdateCommand::Cancel));
        }
        let checking = progress.is_none_or(|progress| progress.checking);
        if code == KeyCode::Char('r') && press && !checking {
            return self.open_update(self.update_flow.as_ref()?.scope);
        }
        let options = self.update_options();
        if options.is_empty() {
            return None;
        }
        let choice = self.update_flow.as_ref()?.choice;
        match code {
            KeyCode::Up | KeyCode::Char('k') => {
                self.update_flow.as_mut()?.choice = next_choice(&options, choice, false);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.update_flow.as_mut()?.choice = next_choice(&options, choice, true);
            }
            KeyCode::Enter if press => {
                if choice == UpdateChoice::Cancel {
                    self.screen = Screen::Main;
                    self.update_flow = None;
                    return None;
                }
                let (request, version) = self.update_request(choice)?;
                let flow = self.update_flow.as_mut()?;
                flow.started = true;
                return Some(Effect::Update(UpdateCommand::Start {
                    generation: flow.generation,
                    request,
                    version,
                }));
            }
            _ => {}
        }
        None
    }
}
