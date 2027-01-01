//! Groups, pending replies, and tasks TUI view interactions.

use super::*;

impl App {
    pub(super) fn open_groups(&mut self) {
        // A group that left the list while this screen was closed is not
        // worth landing on; one that leaves while it is open stays selected,
        // shown as gone, so no action can fall to its neighbour.
        if self.selected_group().is_none() {
            self.groups_view.selected = self
                .groups
                .groups
                .first()
                .map(|group| group.group_id.clone());
        }
        self.groups_view.confirm = None;
        self.groups_view.confirm_choice = ConfirmChoice::Cancel;
        self.groups_view.choice = GroupChoice::Tasks;
        self.screen = Screen::Groups;
    }

    pub(super) fn groups_key(&mut self, code: KeyCode, press: bool) -> Option<Effect> {
        if let Some(confirm) = self.groups_view.confirm.clone() {
            if code == KeyCode::Enter && press {
                self.groups_view.confirm = None;
                return if self.groups_view.confirm_choice == ConfirmChoice::Proceed {
                    self.send(confirm)
                } else {
                    None
                };
            }
            if is_back(code) {
                self.groups_view.confirm = None;
            } else {
                match code {
                    KeyCode::Up | KeyCode::Char('k') => {
                        self.groups_view.confirm_choice = ConfirmChoice::Cancel
                    }
                    KeyCode::Down | KeyCode::Char('j') => {
                        self.groups_view.confirm_choice = ConfirmChoice::Proceed
                    }
                    _ => {}
                }
            }
            return None;
        }
        match code {
            code if is_back(code) => self.screen = Screen::Main,
            KeyCode::Up | KeyCode::Down | KeyCode::Char('j') | KeyCode::Char('k') => {
                let choices = self.group_choices();
                if let Some(index) = choices
                    .iter()
                    .position(|choice| *choice == self.groups_view.choice)
                {
                    let next = match code {
                        KeyCode::Up | KeyCode::Char('k') => index.saturating_sub(1),
                        _ => (index + 1).min(choices.len() - 1),
                    };
                    self.groups_view.choice = choices[next];
                }
            }
            KeyCode::Enter if press => match self.groups_view.choice {
                GroupChoice::Tasks => self.open_tasks(),
                GroupChoice::Start => self.ask(GroupAction::Start { resume: false }),
                GroupChoice::Resume => self.ask(GroupAction::Start { resume: true }),
                GroupChoice::Stop => self.ask(GroupAction::Stop),
                GroupChoice::Pending => self.open_pending(),
            },
            _ => {}
        }
        None
    }

    pub(super) fn open_pending(&mut self) {
        let Some(group) = self.selected_group() else {
            return;
        };
        self.pending_view = PendingView {
            group_id: group.group_id.clone(),
            group_name: group.name().to_owned(),
            cursors: vec![None],
            ..PendingView::default()
        };
        self.screen = Screen::Pending;
        self.notice = None;
    }

    pub(super) fn pending_key(&mut self, key: KeyEvent, press: bool) -> Option<Effect> {
        let code = key.code;
        if self.pending_view.editing {
            let row = self.pending_view.detail.as_ref()?;
            let draft = self
                .reply_drafts
                .entry((self.pending_view.group_id.clone(), row.event.id.clone()))
                .or_default();
            match code {
                KeyCode::Esc | KeyCode::Enter if press => self.pending_view.editing = false,
                KeyCode::Backspace if draft.input_cursor > 0 => {
                    let previous = draft.text[..draft.input_cursor]
                        .char_indices()
                        .next_back()
                        .map_or(0, |(index, _)| index);
                    draft.text.drain(previous..draft.input_cursor);
                    draft.input_cursor = previous;
                }
                KeyCode::Delete if draft.input_cursor < draft.text.len() => {
                    let next = draft.input_cursor
                        + draft.text[draft.input_cursor..]
                            .chars()
                            .next()
                            .expect("cursor precedes character")
                            .len_utf8();
                    draft.text.drain(draft.input_cursor..next);
                }
                KeyCode::Left => {
                    draft.input_cursor = draft.text[..draft.input_cursor]
                        .char_indices()
                        .next_back()
                        .map_or(0, |(index, _)| index);
                }
                KeyCode::Right if draft.input_cursor < draft.text.len() => {
                    draft.input_cursor += draft.text[draft.input_cursor..]
                        .chars()
                        .next()
                        .expect("cursor precedes character")
                        .len_utf8();
                }
                KeyCode::Home => draft.input_cursor = 0,
                KeyCode::End => draft.input_cursor = draft.text.len(),
                KeyCode::Char(ch)
                    if !key.modifiers.contains(KeyModifiers::CONTROL)
                        || key.modifiers.contains(KeyModifiers::ALT) =>
                {
                    draft.text.insert(draft.input_cursor, ch);
                    draft.input_cursor += ch.len_utf8();
                }
                _ => {}
            }
            return None;
        }
        if self.pending_view.detail.is_some() {
            if is_back(code) && press {
                self.pending_view.detail = None;
                self.pending_view.scroll = Scroll::default();
                return None;
            }
            if matches!(
                code,
                KeyCode::PageUp | KeyCode::PageDown | KeyCode::Home | KeyCode::End
            ) {
                self.pending_view.scroll.by(code);
                return None;
            }
            let row = self.pending_view.detail.as_ref()?;
            let key = (self.pending_view.group_id.clone(), row.event.id.clone());
            let draft = self.reply_drafts.get(&key);
            let status = draft.and_then(|draft| draft.closed).unwrap_or(row.status);
            if status != ReplyStatus::Pending
                && !draft.is_some_and(|draft| draft.uncertain || draft.sending)
            {
                self.pending_view.scroll.by(code);
                return None;
            }
            let option_count = row
                .question
                .as_ref()
                .map_or(0, |question| question.options.len());
            let last = option_count + 1; // Other, then Send.
            match code {
                KeyCode::Up => {
                    self.pending_view.cursor = self.pending_view.cursor.saturating_sub(1)
                }
                KeyCode::Down => {
                    self.pending_view.cursor = self.pending_view.cursor.saturating_add(1).min(last)
                }
                KeyCode::Enter if press => {
                    if self.pending_view.cursor == last
                        && self.reply_drafts.values().any(|draft| draft.sending)
                    {
                        self.notice = Some(Notice::Info(
                            "Wait for the current answer to finish.".into(),
                        ));
                        return None;
                    }
                    let draft = self.reply_drafts.entry(key).or_default();
                    if draft.sending || draft.closed.is_some() {
                        return None;
                    }
                    if draft.uncertain {
                        if self.pending_view.cursor == last
                            && let Some(command) = draft.attempt.clone()
                        {
                            draft.sending = true;
                            draft.error = None;
                            return Some(Effect::Reply(Box::new(command)));
                        }
                        return None;
                    }
                    if row.status != ReplyStatus::Pending {
                        return None;
                    }
                    if self.pending_view.cursor < option_count {
                        let id = row.question.as_ref()?.options[self.pending_view.cursor]
                            .id
                            .clone();
                        draft.selection = Some(ReplySelection::Option(id));
                        draft.error = None;
                    } else if self.pending_view.cursor == option_count {
                        draft.selection = Some(ReplySelection::Other);
                        draft.error = None;
                        self.pending_view.editing = true;
                    } else {
                        let answer = match &draft.selection {
                            Some(ReplySelection::Option(id)) => Answer {
                                v: 1,
                                option_id: Some(id.clone()),
                                text: None,
                                note: None,
                            },
                            Some(ReplySelection::Other)
                                if !draft.text.trim().is_empty()
                                    && draft.text.chars().count() <= MAX_ANSWER_CHARS =>
                            {
                                Answer {
                                    v: 1,
                                    option_id: None,
                                    text: Some(draft.text.clone()),
                                    note: None,
                                }
                            }
                            Some(ReplySelection::Other)
                                if draft.text.chars().count() > MAX_ANSWER_CHARS =>
                            {
                                draft.error = Some(format!(
                                    "Answer is longer than {MAX_ANSWER_CHARS} characters; text kept."
                                ));
                                return None;
                            }
                            _ => {
                                draft.error =
                                    Some("Choose an option or enter an answer first.".into());
                                return None;
                            }
                        };
                        let command = ReplyCommand {
                            group_id: self.pending_view.group_id.clone(),
                            event_id: row.event.id.clone(),
                            recipient: row.event.by.clone(),
                            client_id: uuid::Uuid::new_v4().to_string(),
                            answer,
                            question: row.question.clone(),
                        };
                        draft.attempt = Some(command.clone());
                        draft.sending = true;
                        draft.error = None;
                        return Some(Effect::Reply(Box::new(command)));
                    }
                }
                _ => {}
            }
            return None;
        }
        if is_back(code) && press {
            self.screen = Screen::Groups;
            if !self.group_choices().contains(&self.groups_view.choice) {
                self.groups_view.choice = GroupChoice::Tasks;
            }
            self.notice = None;
            return None;
        }
        if code == KeyCode::PageUp && press && self.pending_view.cursors.len() > 1 {
            self.pending_view.cursors.pop();
            self.pending_view.selected = None;
            return None;
        }
        let page = self
            .selected_pending()
            .and_then(|snapshot| snapshot.page.as_ref())?;
        if code == KeyCode::PageDown && press && page.has_more {
            if let Some(before) = &page.before {
                self.pending_view.cursors.push(Some(before.clone()));
                self.pending_view.selected = None;
            }
            return None;
        }
        let selected = page
            .rows
            .iter()
            .position(|row| Some(row.event.id.as_str()) == self.pending_view.selected.as_deref());
        if code == KeyCode::Enter
            && press
            && let Some(index) = selected
        {
            self.pending_view.detail = Some(page.rows[index].clone());
            self.pending_view.cursor = 0;
            self.pending_view.scroll = Scroll::default();
            return None;
        }
        if page.rows.is_empty() {
            return None;
        }
        let index = selected.unwrap_or(0);
        let next = match code {
            KeyCode::Up => index.saturating_sub(1),
            KeyCode::Down => index.saturating_add(1).min(page.rows.len() - 1),
            KeyCode::Home => 0,
            KeyCode::End => page.rows.len() - 1,
            _ => return None,
        };
        self.pending_view.selected = Some(page.rows[next].event.id.clone());
        None
    }

    pub(super) fn open_tasks(&mut self) {
        let Some(group) = self.selected_group() else {
            self.notice = Some(Notice::Info(
                "Choose a listed Group before reading its tasks.".into(),
            ));
            return;
        };
        self.tasks_view = TasksView {
            group_id: group.group_id.clone(),
            group_name: group.name().to_owned(),
            ..TasksView::default()
        };
        self.screen = Screen::Tasks;
        self.notice = None;
        // The summary may already have this exact page.
        self.set_tasks(self.tasks.clone());
    }

    pub(super) fn tasks_key(&mut self, code: KeyCode, press: bool) -> Option<Effect> {
        if self.tasks_view.details {
            if is_back(code) && press {
                self.tasks_view.details = false;
                self.tasks_view.scroll = Scroll::default();
            } else {
                self.tasks_view.scroll.by(code);
            }
            return None;
        }
        if is_back(code) && press {
            self.screen = Screen::Groups;
            self.notice = None;
            return None;
        }
        let done = match code {
            KeyCode::Left if press => Some(false),
            KeyCode::Right if press => Some(true),
            KeyCode::Tab if press => Some(!self.tasks_view.done),
            _ => None,
        };
        if let Some(done) = done {
            if done != self.tasks_view.done {
                self.tasks_view.done = done;
                self.tasks_view.page = 0;
                self.tasks_view.selected = None;
            }
            return None;
        }
        if code == KeyCode::PageUp && press && self.tasks_view.page > 0 {
            self.tasks_view.page -= 1;
            self.tasks_view.selected = None;
            return None;
        }
        let page = self.selected_tasks().and_then(TaskSnapshot::page)?;
        if code == KeyCode::PageDown && press && page.has_more {
            self.tasks_view.page = self.tasks_view.page.saturating_add(1);
            self.tasks_view.selected = None;
            return None;
        }
        let selected = page
            .tasks
            .iter()
            .position(|task| Some(task.id.as_str()) == self.tasks_view.selected.as_deref());
        if code == KeyCode::Enter && press && selected.is_some() {
            self.tasks_view.details = true;
            self.tasks_view.scroll = Scroll::default();
            return None;
        }
        let len = page.tasks.len();
        if len == 0 {
            return None;
        }
        let index = selected.unwrap_or(0);
        let index = match code {
            KeyCode::Up | KeyCode::Char('k') => index.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => index.saturating_add(1).min(len - 1),
            KeyCode::Home => 0,
            KeyCode::End => len - 1,
            _ => return None,
        };
        self.tasks_view.selected = Some(page.tasks[index].id.clone());
        None
    }

    // Opens the confirmation for the selected group; nothing is sent yet.
    pub(super) fn ask(&mut self, action: GroupAction) {
        if let Some(busy) = self.busy_action() {
            self.notice = Some(Notice::Info(format!(
                "Wait for {} {} to finish.",
                busy.action.doing().to_lowercase(),
                text::fit(&text::one_line(&busy.name), 32)
            )));
            return;
        }
        let Some(group) = self.selected_group() else {
            let reason = if self.groups_view.selected.is_some() {
                "The selected group is no longer listed."
            } else if self.groups.last_ok.is_none() {
                "Groups are still being read."
            } else {
                "There is no group to start or stop."
            };
            self.notice = Some(Notice::Error(reason.into()));
            return;
        };
        let command = GroupCommand {
            serial: self.serial + 1,
            group_id: group.group_id.clone(),
            name: group.name().to_owned(),
            action,
        };
        self.serial = command.serial;
        self.groups_view.confirm = Some(command);
        self.groups_view.confirm_choice = ConfirmChoice::Cancel;
        self.notice = None;
    }

    pub(super) fn send(&mut self, command: GroupCommand) -> Option<Effect> {
        if self.busy_action().is_some() {
            return None;
        }
        if self.groups.find(&command.group_id).is_none() {
            self.notice = Some(Notice::Error(format!(
                "{} is no longer listed; nothing was sent.",
                text::fit(&text::one_line(&command.name), 32)
            )));
            return None;
        }
        self.notice = None;
        self.sent = Some(command.clone());
        Some(Effect::Group(command))
    }

    pub(super) fn move_selection(&mut self, code: KeyCode) {
        let count = self.groups.groups.len();
        if count == 0 {
            return;
        }
        let page = usize::from(self.groups_view.page.get().max(1));
        let current = self
            .groups_view
            .selected
            .as_deref()
            .and_then(|group_id| self.groups.position(group_id));
        let Some(next) = selection_index(code, current, count, page) else {
            return;
        };
        self.groups_view.selected = Some(self.groups.groups[next].group_id.clone());
    }

    pub(super) fn close_setup(&mut self) {
        self.flow = None;
        self.screen = Screen::Main;
        self.notice = None;
    }
}
