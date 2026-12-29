use super::super::{
    Action, Command, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, Navigation, Screen, Shell,
    Target, help_scroll,
};
use super::credentials::Source;
use super::*;
use Control as C;

const LIMIT: u64 = 8 * 1024 * 1024;

impl UserForm {
    fn adjacent(&mut self, forward: bool) {
        let controls: Vec<_> = self
            .controls()
            .into_iter()
            .flatten()
            .filter(|c| !matches!(c,C::Choose(s) if self.section!=*s))
            .collect();
        let current = controls
            .iter()
            .position(|c| *c == self.focus)
            .unwrap_or_default();
        let len = controls.len();
        self.focus = controls[(current + if forward { 1 } else { len - 1 }) % len];
        self.reveal = true;
    }
    fn edit_slot(&mut self) -> Option<&mut Slot> {
        match self.focus {
            C::Scalar(f) => self.slot_mut(f),
            C::Cell(i, cell) => Some(self.row_mut(i)?.slot_mut(cell)),
            _ => None,
        }
    }
    fn edit_input(&mut self) -> Option<&mut Input> {
        match self.focus {
            C::Parameter(i) => self.parameters.get_mut(i),
            C::Path => Some(&mut self.path),
            _ => Some(&mut self.edit_slot()?.input),
        }
    }
    fn touched(&mut self) {
        self.error = None;
        self.reveal = true;
        match self.focus {
            C::Scalar(f) if EXEC_FIELDS.contains(&f) => self.clear_exec = false,
            C::Cell(
                Index {
                    field: ExecArguments | ExecEnvironment,
                    ..
                },
                _,
            ) => self.clear_exec = false,
            C::Scalar(ProviderName)
            | C::Cell(
                Index {
                    field: ProviderConfig,
                    ..
                },
                _,
            ) => self.clear_provider = false,
            _ => {}
        }
    }
    pub(in crate::screen::cluster) fn paste(&mut self, value: &str) -> bool {
        if self.stale || self.popup.is_some() {
            return false;
        }
        let data = matches!(self.focus, C::Scalar(ClientCertificateData | ClientKeyData));
        let Some(input) = self.edit_input() else {
            return false;
        };
        if data && value.contains(['\n', '\r']) {
            input.insert(&value.replace(['\n', '\r'], ""), LIMIT);
        } else {
            input.insert(value, LIMIT);
        }
        self.touched();
        true
    }
    pub(super) fn close_path(&mut self) {
        if let Some(field) = self.importing.take() {
            self.focus = C::Import(field);
        }
        self.path = Input::new("user-import-path", String::new());
        self.error = None;
        self.reveal = true;
    }
    fn choice(&mut self, forward: bool) {
        let next = |i: usize, n: usize| (i + if forward { 1 } else { n - 1 }) % n;
        match self.focus {
            C::Choose(s) => {
                let i = Section::ALL
                    .iter()
                    .position(|v| *v == s)
                    .unwrap_or_default();
                self.section = Section::ALL[next(i, Section::ALL.len())];
                self.focus = C::Choose(self.section);
            }
            C::Type(i) => {
                if let Some(row) = self.row_mut(i) {
                    let all = [Mode::Automatic, Mode::Text, Mode::Secret];
                    let i = all.iter().position(|v| *v == row.mode).unwrap_or_default();
                    row.mode = all[next(i, all.len())];
                    row.mode_changed = true;
                }
            }
            C::Info => {
                self.info_change = match (self.info_value(), forward) {
                    (None, v) => Set { value: v },
                    (Some(v), d) if v == d => Set { value: !v },
                    _ => Remove {},
                };
                self.clear_exec = false;
            }
            C::Preset => self.select_preset(forward),
            C::ReviewModes => self.review_modes = !self.review_modes,
            _ => {}
        }
        self.reveal = true;
    }
    fn reorder(&mut self, index: Index, down: bool) {
        let Some(table) = self.table_mut(index.field, index.parent) else {
            return;
        };
        let row = if down {
            index.row + 1
        } else {
            index.row.saturating_sub(1)
        };
        if row >= table.items.len() {
            return;
        }
        table.items.swap(row, index.row);
        table.changed = true;
        self.focus = C::Cell(
            Index { row, ..index },
            if index.field == ImpersonateExtra && index.parent.is_none() {
                Cell::Name
            } else {
                Cell::Value
            },
        );
    }
    fn clear(&mut self, field: Field) {
        match field {
            Exec | Provider => {
                let exec = field == Exec;
                if exec {
                    self.clear_exec = true;
                    self.info = Absent;
                    self.info_change = Keep {};
                    self.preset = None;
                    self.selection = self
                        .presets
                        .iter()
                        .position(|p| p.id == UserPresetIdDto::Custom)
                        .unwrap_or_default();
                    self.parameters.clear();
                    self.review_modes = false;
                } else {
                    self.clear_provider = true;
                }
                for (f, s) in &mut self.fields {
                    if (exec && EXEC_FIELDS.contains(f)) || (!exec && *f == ProviderName) {
                        *s = Slot::new(Absent);
                    }
                }
                for table in &mut self.tables {
                    if (exec && table.exec()) || (!exec && table.field == ProviderConfig) {
                        table.items.clear();
                        table.changed = false;
                        table.invalid = false;
                    }
                }
            }
            _ => {
                if let Some(t) = self.table_mut(field, None) {
                    t.items.clear();
                    t.changed = true;
                    t.invalid = false;
                    self.focus = C::Add(field, None);
                }
            }
        }
    }
    fn shortcut(&self, reveal: bool) -> Option<Control> {
        let row = self
            .controls()
            .into_iter()
            .find(|r| r.contains(&self.focus))?;
        row.into_iter().find(|c| {
            if reveal {
                matches!(c, C::Reveal(..))
            } else {
                matches!(c, C::Jwt(_))
            }
        })
    }
}

impl Screen {
    pub(in crate::screen::cluster) fn user_key(
        &mut self,
        key: KeyEvent,
        shell: &mut Shell,
    ) -> Action {
        let Some(form) = &mut self.editor.user else {
            return Action::None;
        };
        let ctrl = key.modifiers == KeyModifiers::CONTROL;
        let focus = form.focus;
        let save = ctrl && key.code == KeyCode::Char('s');
        if save || key.code == KeyCode::F(2) || key.code == KeyCode::Char('f') && !focus.text() {
            return self.navigate(Navigation::Menu(save), shell);
        }
        if key.code == KeyCode::Char('q') && !focus.text() {
            return self.cluster_quit(shell);
        }
        if key.code == KeyCode::Esc {
            if form.importing.is_some() && !form.stale {
                form.close_path();
                return Action::Redraw;
            }
            return self.navigate(Navigation::Back, shell);
        }
        if matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) {
            form.reveal = false;
            return help_scroll(&mut form.scroll, key.code);
        }
        if form.stale {
            return Action::None;
        }
        if let Some(input) = form.edit_input()
            && input.edit(key, LIMIT)
        {
            if input.changed || input.overflow {
                form.touched();
            } else {
                form.reveal = true;
            }
            return Action::Redraw;
        }
        if form.importing.is_some() {
            if key.code == KeyCode::Enter && key.kind == KeyEventKind::Press {
                self.import_user();
                return Action::Redraw;
            }
            return Action::None;
        }
        match key.code {
            KeyCode::F(4) if key.kind == KeyEventKind::Press => self.submit_user_draft(None),
            KeyCode::Char('k' | 'x') if ctrl => {
                return self.user_command(
                    if key.code == KeyCode::Char('k') {
                        Command::Keep
                    } else {
                        Command::Clear
                    },
                    shell,
                );
            }
            KeyCode::Char('d' | 'r') if ctrl && key.kind == KeyEventKind::Press => {
                if let Some(control) = form.shortcut(key.code == KeyCode::Char('r')) {
                    let action = self.activate_user(control, shell);
                    if let Some(form) = &mut self.editor.user {
                        form.focus = focus;
                    }
                    return action;
                }
            }
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Up | KeyCode::Down => form.adjacent(
                key.code == KeyCode::Down
                    || key.code == KeyCode::Tab && key.modifiers != KeyModifiers::SHIFT,
            ),
            KeyCode::Left | KeyCode::Right => form.choice(key.code == KeyCode::Right),
            KeyCode::Char(' ') | KeyCode::Enter if key.kind == KeyEventKind::Press => {
                if !form.reveal
                    && !self
                        .targets
                        .hits
                        .iter()
                        .any(|(_, t)| *t == Target::User(focus))
                {
                    form.reveal = true;
                    return Action::Redraw;
                }
                if focus.text() {
                    form.adjacent(true);
                } else if matches!(focus, C::Choose(_)) {
                    form.choice(true);
                } else {
                    return self.activate_user(focus, shell);
                }
            }
            _ => return Action::None,
        }
        Action::Redraw
    }

    pub(in crate::screen::cluster) fn user_command(
        &mut self,
        command: Command,
        shell: &mut Shell,
    ) -> Action {
        if command == Command::Back {
            return self.navigate(Navigation::Back, shell);
        }
        let Some(form) = self.editor.user.as_mut().filter(|u| !u.stale) else {
            return Action::None;
        };
        form.reveal = true;
        form.error = None;
        match command {
            Command::Apply => self.submit_user_draft(None),
            Command::Keep | Command::Clear => {
                if let Some(slot) = form.edit_slot() {
                    if command == Command::Keep {
                        slot.reset();
                    } else {
                        slot.clear();
                    }
                } else if form.focus == C::Info {
                    form.info_change = if command == Command::Keep {
                        Keep {}
                    } else {
                        Remove {}
                    };
                }
            }
            Command::Replace => {
                if let Some(input) = form.edit_input() {
                    input.edit(
                        KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
                        LIMIT,
                    );
                }
            }
            _ => return Action::None,
        }
        Action::Redraw
    }

    pub(in crate::screen::cluster) fn activate_user(
        &mut self,
        c: Control,
        shell: &mut Shell,
    ) -> Action {
        let Some(form) = self.editor.user.as_mut().filter(|u| !u.stale) else {
            return Action::None;
        };
        if form.importing.is_some() {
            if let C::Import(f) = c
                && Some(f) == form.importing
            {
                self.import_user();
            }
            if c == C::Cancel
                && let Some(form) = &mut self.editor.user
            {
                form.close_path();
            }
            return Action::Redraw;
        }
        if !form.controls().iter().any(|r| r.contains(&c)) {
            return Action::None;
        }
        form.focus = c;
        form.error = None;
        form.reveal = true;
        match c {
            C::Choose(section) => form.section = section,
            C::Info | C::Type(_) | C::Preset | C::ReviewModes => form.choice(true),
            C::Impersonation => form.impersonation = !form.impersonation,
            C::ExtensionList => form.extensions = !form.extensions,
            C::Import(field) => {
                form.importing = Some(field);
                form.focus = C::Path;
            }
            C::Inspect => match form.new_credentials() {
                Ok(Some(value)) => form.popup = Some(Popup::credential(self.texts, value)),
                Ok(None) => self.inspect_user(UserInspectionDto::Credentials {}),
                Err(key) => form.error = Some(self.texts.label(key).into()),
            },
            C::Add(f, parent) => {
                if let Some(t) = form.table_mut(f, parent) {
                    form.focus = t.add(parent);
                    form.touched();
                }
            }
            C::Up(i) | C::Down(i) => form.reorder(i, c == C::Down(i)),
            C::Delete(i) => {
                if let Some(t) = form.table_mut(i.field, i.parent) {
                    t.items.remove(i.row);
                    t.changed = true;
                    form.focus = C::Add(i.field, i.parent);
                }
            }
            C::Reveal(field, i) => self.reveal_user(field, i),
            C::Jwt(i) => self.inspect_token(i),
            C::Clear(field) => form.clear(field),
            C::Preview => {
                form.popup = Some(Popup::note(
                    "user-exec-preview",
                    form.preview(&self.patterns)
                        .lines()
                        .map(String::from)
                        .collect(),
                ))
            }
            C::Propose => self.preset_preview(),
            C::Apply => return self.user_command(Command::Apply, shell),
            C::Cancel => self.editor.user = None,
            _ => {}
        }
        Action::Redraw
    }

    pub(in crate::screen::cluster) fn user_popup_key(&mut self, key: KeyEvent) -> Action {
        match key.code {
            KeyCode::Esc => self.popup_click(C::Close),
            KeyCode::Enter | KeyCode::Char(' ') if key.kind == KeyEventKind::Press => {
                self.popup_click(C::Proceed)
            }
            _ => self
                .editor
                .user
                .as_mut()
                .and_then(|u| u.popup.as_mut())
                .map_or(Action::None, |p| help_scroll(&mut p.scroll, key.code)),
        }
    }

    pub(in crate::screen::cluster) fn popup_click(&mut self, c: Control) -> Action {
        let Some(form) = &mut self.editor.user else {
            return Action::None;
        };
        let Some(mut popup) = form.popup.take() else {
            return Action::None;
        };
        form.reveal = true;
        if c == C::Proceed {
            match popup.view {
                View::Preset(value) => form.install(value.0, value.1),
                View::Jwt {
                    ref mut payload, ..
                } if payload.is_some() => {
                    *payload = None;
                    popup.scroll = Help::default();
                    form.popup = Some(popup);
                }
                View::Jwt {
                    source: Source::Stored(field),
                    ..
                } => {
                    form.popup = Some(popup);
                    self.inspect_user(UserInspectionDto::JwtPayload { field });
                }
                View::Jwt {
                    source: Source::Local(ref value),
                    ..
                } => match credentials::payload(self.texts, value) {
                    Ok(payload) => {
                        popup.set_payload(self.texts, payload);
                        form.popup = Some(popup);
                    }
                    Err(key) => form.error = Some(self.texts.label(key).into()),
                },
                View::Note => {}
            }
        }
        Action::Redraw
    }
}
