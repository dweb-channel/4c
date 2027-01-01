//! Top-level terminal event dispatch, command-line editing, completion, and submission.

use super::*;

impl App {
    pub(in crate::tui) fn handle(&mut self, event: Event) -> Option<Effect> {
        match event {
            Event::Key(key) => self.key(key),
            Event::Paste(pasted) => {
                if !self.stopping() && self.screen == Screen::Main {
                    self.insert(&text::one_line(&pasted));
                } else if !self.stopping()
                    && self.screen == Screen::Pending
                    && self.pending_view.editing
                    && let Some(row) = self.pending_view.detail.as_ref()
                {
                    let draft = self
                        .reply_drafts
                        .entry((self.pending_view.group_id.clone(), row.event.id.clone()))
                        .or_default();
                    draft.text.insert_str(draft.input_cursor, &pasted);
                    draft.input_cursor += pasted.len();
                }
                None
            }
            _ => None,
        }
    }

    pub(super) fn key(&mut self, key: KeyEvent) -> Option<Effect> {
        // Windows reports releases too. Holding a key repeats it, which is
        // fine for typing and moving but must not repeat an action.
        let press = match key.kind {
            KeyEventKind::Press => true,
            KeyEventKind::Repeat => false,
            KeyEventKind::Release => return None,
        };
        if let Some(effect) = self.control_key(key, press) {
            return effect;
        }
        if self.stopping() {
            return None;
        }
        match self.screen {
            Screen::Help => {
                if is_back(key.code) || key.code == KeyCode::Char('q') {
                    self.screen = Screen::Main;
                } else {
                    self.help.by(key.code);
                }
                None
            }
            Screen::Setup => self.setup_key(key.code, press),
            Screen::Groups => self.groups_key(key.code, press),
            Screen::Tasks => self.tasks_key(key.code, press),
            Screen::Pending => self.pending_key(key, press),
            Screen::Sessions => {
                self.sessions_key(key.code, press);
                None
            }
            Screen::Update => self.update_key(key.code, press),
            Screen::Main => self.command_line_key(key, press),
        }
    }

    // `Some` when the key was a control chord, handled or deliberately not.
    pub(super) fn control_key(&mut self, key: KeyEvent, press: bool) -> Option<Option<Effect>> {
        let control = key.modifiers.contains(KeyModifiers::CONTROL);
        // AltGr arrives as Control+Alt on Windows and types characters that
        // some layouts need; it is text, not a chord.
        if !control || key.modifiers.contains(KeyModifiers::ALT) {
            return None;
        }
        let KeyCode::Char(letter) = key.code else {
            return Some(None);
        };
        Some(match letter.to_ascii_lowercase() {
            'c' if press => {
                self.interrupts = self.interrupts.saturating_add(1);
                Some(Effect::Host(HostIntent::Interrupt))
            }
            'z' if press => {
                self.notice = Some(Notice::Info(
                    "Suspend is not supported here; use /quit.".into(),
                ));
                None
            }
            'l' if press => Some(Effect::Repaint),
            'u' if !self.stopping() && self.screen == Screen::Main => {
                self.clear_input();
                None
            }
            'j' if !self.stopping()
                && self.screen == Screen::Pending
                && self.pending_view.editing =>
            {
                if let Some(row) = self.pending_view.detail.as_ref() {
                    let draft = self
                        .reply_drafts
                        .entry((self.pending_view.group_id.clone(), row.event.id.clone()))
                        .or_default();
                    draft.text.insert(draft.input_cursor, '\n');
                    draft.input_cursor += 1;
                }
                None
            }
            'a' if self.screen == Screen::Main => {
                self.input_cursor = 0;
                None
            }
            'e' if self.screen == Screen::Main => {
                self.input_cursor = self.input.len();
                None
            }
            _ => None,
        })
    }

    pub(super) fn command_line_key(&mut self, key: KeyEvent, press: bool) -> Option<Effect> {
        match key.code {
            KeyCode::Enter if press => return self.submit(),
            KeyCode::Char(ch) => self.insert(&ch.to_string()),
            KeyCode::Backspace if self.input_cursor > 0 => {
                let previous = self.input[..self.input_cursor]
                    .char_indices()
                    .next_back()
                    .map_or(0, |(i, _)| i);
                self.input.drain(previous..self.input_cursor);
                self.input_cursor = previous;
                self.edited();
            }
            KeyCode::Delete if self.input_cursor < self.input.len() => {
                let next = self.input_cursor
                    + self.input[self.input_cursor..]
                        .chars()
                        .next()
                        .expect("cursor precedes a character")
                        .len_utf8();
                self.input.drain(self.input_cursor..next);
                self.edited();
            }
            KeyCode::Left => {
                self.input_cursor = self.input[..self.input_cursor]
                    .char_indices()
                    .next_back()
                    .map_or(0, |(i, _)| i)
            }
            KeyCode::Right => {
                if let Some(ch) = self.input[self.input_cursor..].chars().next() {
                    self.input_cursor += ch.len_utf8();
                }
            }
            KeyCode::Home => self.input_cursor = 0,
            KeyCode::End => self.input_cursor = self.input.len(),
            KeyCode::Up | KeyCode::Down | KeyCode::PageUp | KeyCode::PageDown
                if self.input.is_empty() =>
            {
                self.move_selection(key.code)
            }
            KeyCode::Up | KeyCode::Down => {
                let count = self.candidates().len();
                if count > 0 {
                    self.completion = if key.code == KeyCode::Up {
                        (self.completion + count - 1) % count
                    } else {
                        (self.completion + 1) % count
                    };
                }
            }
            KeyCode::Esc => {
                if press && let Some(release) = self.release_notice() {
                    return Some(Effect::Update(UpdateCommand::Dismiss {
                        version: release.version.clone(),
                    }));
                }
                if self.input == "/" {
                    self.clear_input();
                } else if !self.candidates().is_empty() {
                    self.completion_hidden = true;
                } else {
                    self.clear_input();
                }
                self.notice = None;
            }
            KeyCode::Tab if self.input.is_empty() && press => self.insert("/"),
            KeyCode::Tab => self.complete(),
            _ => {}
        }
        None
    }

    pub(in crate::tui) fn release_notice(&self) -> Option<&cccc_web::ReleaseNotice> {
        if self.screen == Screen::Main
            && self.input.is_empty()
            && self.notice.is_none()
            && !matches!(self.host.web, WebState::Error { .. })
            && !matches!(self.host.phase, HostPhase::Updating { .. })
            && !self.stopping()
            && self.busy_action().is_none()
        {
            self.scheduled_release.as_ref()
        } else {
            None
        }
    }

    pub(super) fn edited(&mut self) {
        self.completion = 0;
        self.completion_hidden = false;
    }

    pub(super) fn clear_input(&mut self) {
        self.input.clear();
        self.input_cursor = 0;
        self.edited();
    }

    pub(super) fn insert(&mut self, typed: &str) {
        let room = INPUT_LIMIT.saturating_sub(self.input.chars().count());
        let typed: String = text::one_line(typed).chars().take(room).collect();
        self.input.insert_str(self.input_cursor, &typed);
        self.input_cursor += typed.len();
        self.edited();
    }

    pub(in crate::tui) fn command_available(&self, name: &str) -> bool {
        name != "/restart" || self.context.local_restart
    }

    /// Only a single slash token can be completed. In particular a pasted
    /// multi-command string must never execute its first command.
    pub(in crate::tui) fn candidates(&self) -> Vec<usize> {
        if self.completion_hidden
            || !self.input.starts_with('/')
            || self.input.chars().any(char::is_whitespace)
        {
            return Vec::new();
        }
        let prefix = self.input.to_ascii_lowercase();
        COMMANDS
            .iter()
            .enumerate()
            .filter_map(|(index, (name, _))| {
                (name.starts_with(&prefix) && self.command_available(name)).then_some(index)
            })
            .collect()
    }

    pub(in crate::tui) fn completion_index(&self) -> usize {
        self.completion
            .min(self.candidates().len().saturating_sub(1))
    }

    pub(super) fn complete(&mut self) {
        // Tab may reopen a dismissed menu, but never starts work.
        self.completion_hidden = false;
        if let Some(index) = self.candidates().get(self.completion_index()) {
            self.input = COMMANDS[*index].0.to_owned();
            self.input_cursor = self.input.len();
            self.completion = 0;
        }
    }

    pub(super) fn submit(&mut self) -> Option<Effect> {
        if self.input.is_empty() {
            self.notice = None;
            if self.selected_group().is_some() {
                self.open_groups();
            } else if self.groups_view.selected.is_some() {
                self.notice = Some(Notice::Info(
                    "The selected group is no longer listed. Choose another with Up/Down.".into(),
                ));
            }
            return None;
        }
        let command = self
            .candidates()
            .get(self.completion_index())
            .map(|index| COMMANDS[*index].0.to_owned())
            .unwrap_or_else(|| self.input.trim().to_ascii_lowercase());
        self.clear_input();
        self.notice = None;
        match command.as_str() {
            "/quit" | "/exit" => {
                self.quit_requested = true;
                Some(Effect::Host(HostIntent::Quit))
            }
            "/help" => {
                self.help = Scroll::default();
                self.screen = Screen::Help;
                None
            }
            "/setup" => Some(self.open_setup()),
            "/update" => self.open_update(UpdateCheckScope::Release),
            "/restart" => self.open_update(UpdateCheckScope::Local),
            "/groups" => {
                self.open_groups();
                None
            }
            "/sessions" => {
                if self.selected_source().is_none() {
                    self.sessions_view.selected = self
                        .sessions
                        .sources
                        .first()
                        .map(|source| source.source_id.clone());
                }
                self.sessions_view.details = false;
                self.screen = Screen::Sessions;
                None
            }
            other if other.starts_with('/') => {
                self.notice = Some(Notice::Error(format!(
                    "Unknown command {}. Try /help.",
                    text::fit(other, 24)
                )));
                None
            }
            _ => {
                self.notice = Some(Notice::Error("Commands start with /. Try /help.".into()));
                None
            }
        }
    }
}
