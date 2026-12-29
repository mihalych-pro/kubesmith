use super::*;

impl Screen {
    pub(in crate::screen) fn cluster_paste(&mut self, value: &str) -> bool {
        if self.editor.busy() || self.editor.modal.is_some() {
            return false;
        }
        if let Some(user) = &mut self.editor.user {
            return user.paste(value);
        }
        if let Some(form) = &mut self.editor.context {
            return form.paste(value);
        }
        let Some(form) = self.editor.form.as_mut().filter(|f| !f.stale) else {
            return false;
        };
        let Some(input) = &mut form.input else {
            return false;
        };
        if form.focus == Control::Field(Data) && value.contains(['\n', '\r']) {
            input.insert(&value.replace(['\n', '\r'], ""), form.focus.limit());
        } else {
            input.insert(value, form.focus.limit());
        }
        form.reveal = true;
        form.error = None;
        true
    }

    pub(in crate::screen) fn cluster_quit(&mut self, shell: &mut Shell) -> Action {
        if self.editor.busy() {
            self.editor.quit_after = true;
            return Action::Redraw;
        }
        if self.editor.modal.is_some() {
            self.answer(false, shell);
        }
        self.navigate(Navigation::Quit, shell)
    }

    pub(in crate::screen) fn cluster_key(
        &mut self,
        key: KeyEvent,
        shell: &mut Shell,
    ) -> Option<Action> {
        if self.editor.busy() {
            return Some(Action::None);
        }
        if let Some(modal) = &mut self.editor.modal {
            let yes = modal.accept;
            match key.code {
                KeyCode::PageUp | KeyCode::PageDown | KeyCode::Home | KeyCode::End => {
                    return Some(help_scroll(&mut modal.scroll, key.code));
                }
                KeyCode::Esc => return Some(self.answer(false, shell)),
                KeyCode::Enter | KeyCode::Char(' ') if key.kind == KeyEventKind::Press => {
                    return Some(self.answer(yes, shell));
                }
                KeyCode::Tab
                | KeyCode::BackTab
                | KeyCode::Left
                | KeyCode::Right
                | KeyCode::Up
                | KeyCode::Down => modal.accept = !yes,
                _ => return Some(Action::None),
            }
            return Some(Action::Redraw);
        }
        if self.editor.user.as_ref().is_some_and(|u| u.popup.is_some()) {
            return Some(self.user_popup_key(key));
        }
        let ctrl = key.modifiers == KeyModifiers::CONTROL;
        if let Some(command) = match key.code {
            KeyCode::F(3) if self.tab == Tab::Linker => Some(Command::Link),
            KeyCode::F(3) => Some(Command::Add),
            KeyCode::F(5) => Some(Command::Undo),
            KeyCode::F(6) => Some(Command::Redo),
            _ => None,
        } {
            return Some(self.command(command, shell));
        }
        if self.editor.user.is_some() {
            return Some(self.user_key(key, shell));
        }
        if self.editor.context.is_some() {
            return Some(self.context_key(key, shell));
        }
        if self.tab == Tab::Linker && self.focus == Focus::Entries && !self.actions.busy() {
            return self.link_key(key, shell);
        }
        let Some(form) = &mut self.editor.form else {
            if self.editable(shell)
                && self.focus == Focus::Entries
                && key.code == KeyCode::Enter
                && !self.actions.busy()
                && let Some(id) = shell.selected_entry()
            {
                self.open_entry(shell, id);
                return Some(Action::Redraw);
            }
            return None;
        };
        let focus = form.focus;
        let save = ctrl && key.code == KeyCode::Char('s');
        if save || key.code == KeyCode::F(2) || (key.code == KeyCode::Char('f') && !focus.text()) {
            return Some(self.navigate(Navigation::Menu(save), shell));
        }
        if key.code == KeyCode::Char('q') && !focus.text() {
            return Some(self.cluster_quit(shell));
        }
        if key.code == KeyCode::Esc {
            if focus == Control::ImportPath && !form.stale {
                form.focus(Control::Import);
                form.error = None;
                return Some(Action::Redraw);
            }
            return Some(self.navigate(Navigation::Back, shell));
        }
        if focus == Control::ImportPath
            && !form.stale
            && key.code == KeyCode::Enter
            && key.kind == KeyEventKind::Press
        {
            return Some(self.import_input());
        }
        if matches!(key.code, KeyCode::PageUp | KeyCode::PageDown) {
            form.reveal = false;
            return Some(help_scroll(&mut form.scroll, key.code));
        }
        if form.stale {
            return Some(Action::None);
        }
        if matches!(key.code, KeyCode::Char('x' | 'k')) && ctrl {
            let command = if key.code == KeyCode::Char('x') {
                Command::Clear
            } else {
                Command::Keep
            };
            return Some(self.command(command, shell));
        }
        if let Some(input) = &mut form.input
            && input.edit(key, focus.limit())
        {
            form.error = None;
            form.reveal = true;
            return Some(Action::Redraw);
        }
        let next = match key.code {
            KeyCode::F(4) if key.kind == KeyEventKind::Press => {
                return Some(self.command(Command::Apply, shell));
            }
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Up | KeyCode::Down => form.adjacent(
                key.code == KeyCode::Down
                    || (key.code == KeyCode::Tab && key.modifiers != KeyModifiers::SHIFT),
            ),
            KeyCode::Char(' ') | KeyCode::Enter if key.kind == KeyEventKind::Press => {
                if !form.reveal
                    && !self
                        .targets
                        .hits
                        .iter()
                        .any(|(_, t)| *t == Target::Server(focus))
                {
                    form.reveal = true;
                    return Some(Action::Redraw);
                }
                if !focus.text() || focus == Control::ImportPath {
                    return Some(self.activate_server(focus, shell));
                }
                form.adjacent(true)
            }
            _ => return Some(Action::None),
        };
        self.finish_input(next);
        Some(Action::Redraw)
    }

    fn import_input(&mut self) -> Action {
        if let Some(input) = self.editor.form.as_ref().and_then(|f| f.input.as_ref())
            && !input.value.is_empty()
            && !input.overflow
        {
            self.import(input.value.clone());
        }
        Action::Redraw
    }

    // Stop at a review. Do not execute a second action after a confirmation.
    fn finish_input(&mut self, next: Control) -> bool {
        let Some(form) = &mut self.editor.form else {
            return false;
        };
        let Some(input) = &mut form.input else {
            form.focus(next);
            return true;
        };
        if input.overflow {
            form.reveal = true;
            return false;
        }
        if !input.changed {
            form.focus(next);
            return true;
        }
        let Control::Field(field) = form.focus else {
            if input.value.is_empty() {
                form.focus(next);
                return true;
            }
            form.reveal = true;
            return false;
        };
        let value = std::mem::take(&mut input.value);
        if form.text(field) == Some(&value)
            || (value.is_empty() && form.state(field) == "cluster-unset")
        {
            form.focus(next);
            return true;
        }
        let edit = if value.is_empty() {
            Edit::Clear(field)
        } else {
            Edit::Text(field, value)
        };
        form.input = None;
        self.propose(edit, next);
        self.editor.modal.is_none()
    }

    pub(super) fn propose(&mut self, edit: Edit, next: Control) {
        let Some(form) = &mut self.editor.form else {
            return;
        };
        let fields = edit.effects(form);
        if fields.is_empty() {
            edit.commit(form, &fields);
            form.focus(next);
        } else {
            let effects = fields
                .iter()
                .map(|&field| {
                    let replace = matches!(edit, Edit::Pem(_) | Edit::Text(Data, _))
                        && field == Data
                        || matches!(edit, Edit::Text(f,_) if f == field);
                    effect(self.texts, field, replace)
                })
                .collect();
            self.review(effects, Decision::Edit(edit, fields, next));
        }
    }

    pub(super) fn review(&mut self, effects: Vec<String>, decision: Decision) {
        self.editor.modal = Some(Modal {
            title: "cluster-review",
            buttons: ["cluster-cancel", "cluster-confirm"],
            effects,
            decision,
            accept: false,
            scroll: Help::default(),
        });
    }

    pub(in crate::screen) fn navigate(&mut self, action: Navigation, shell: &mut Shell) -> Action {
        // A pending disclosure can finish after a quit request.
        if let Some(user) = &mut self.editor.user {
            user.popup = None;
        }
        if self
            .editor
            .form
            .as_ref()
            .is_some_and(|f| f.modified() || f.stale)
            || self
                .editor
                .user
                .as_ref()
                .is_some_and(|u| u.modified() || u.stale)
            || self
                .editor
                .context
                .as_ref()
                .is_some_and(|f| f.modified() || f.stale)
        {
            self.editor.modal = Some(Modal {
                title: "cluster-leave",
                buttons: ["cluster-stay", "cluster-discard"],
                effects: vec![self.texts.help("cluster-leave").into()],
                decision: Decision::Leave(action),
                accept: false,
                scroll: Help::default(),
            });
            return Action::Redraw;
        }
        self.editor.form = None;
        self.editor.user = None;
        self.editor.context = None;
        match action {
            Navigation::Quit => return Action::Quit,
            Navigation::Back => self.focus = Focus::Entries,
            Navigation::Menu(save) => self.actions.menu(shell, save),
            Navigation::Select(Target::Entry(id)) => self.open_entry(shell, id),
            Navigation::Select(target) => return self.click(target, shell),
            Navigation::History(subject, redo) => {
                if self.tab == Tab::Contexts || self.tab == Tab::Linker {
                    self.context_history(subject, redo);
                    return Action::Redraw;
                }
                self.submit_cluster(|ctx| {
                    let args = ClusterHistoryArgs { subject };
                    if redo {
                        cluster_redo(ctx, args)
                    } else {
                        cluster_undo(ctx, args)
                    }
                    .map(Pending::History)
                });
            }
        }
        Action::Redraw
    }

    fn answer(&mut self, accept: bool, shell: &mut Shell) -> Action {
        let Some(modal) = self.editor.modal.take() else {
            return Action::None;
        };
        match modal.decision {
            Decision::Leave(action) if accept => {
                self.editor.form = None;
                self.editor.user = None;
                self.editor.context = None;
                return self.navigate(action, shell);
            }
            Decision::UserSubmit(token) if accept => self.submit_user_draft(Some(token)),
            Decision::Edit(edit, fields, next) => {
                let Some(form) = &mut self.editor.form else {
                    return Action::None;
                };
                if accept {
                    edit.commit(form, &fields);
                    form.focus(next);
                } else {
                    form.focus(form.focus);
                }
            }
            Decision::Submit(confirmation) if accept => self.submit_draft(Some(confirmation)),
            _ => {}
        }
        Action::Redraw
    }

    pub(in crate::screen) fn command(&mut self, command: Command, shell: &mut Shell) -> Action {
        if self.actions.busy() {
            return Action::None;
        }
        if self.editor_commands(shell).contains(&command)
            && let Some(subject) = subject(shell)
        {
            if command == Command::Link {
                return self.create_link(shell);
            }
            if command == Command::Add {
                shell.clear_entry();
                self.focus = Focus::Entries;
                self.actions.notice = None;
                if self.tab == Tab::Contexts {
                    self.create_context(shell, subject, None);
                } else if self.tab == Tab::Users {
                    self.editor.user = Some(Box::new(user::UserForm::new(subject, None)));
                } else {
                    self.editor.form = Some(Form::new(subject, None));
                }
                return Action::Redraw;
            }
            return self.navigate(
                Navigation::History(subject, command == Command::Redo),
                shell,
            );
        }
        if self.editor.user.is_some() {
            return self.user_command(command, shell);
        }
        if self.editor.context.is_some() && command == Command::Apply {
            return self.activate_context(contexts::Control::Apply, shell);
        }
        if command == Command::Back {
            return self.navigate(Navigation::Back, shell);
        }
        let Some(form) = self.editor.form.as_mut().filter(|f| !f.stale) else {
            return Action::None;
        };
        let focus = form.focus;
        match command {
            Command::Apply => {
                if self.finish_input(Control::Apply) {
                    self.submit_draft(None);
                }
            }
            Command::Replace => {
                if let Some(input) = &mut form.input {
                    input.edit(
                        KeyEvent::new(KeyCode::Char('u'), KeyModifiers::CONTROL),
                        focus.limit(),
                    );
                    form.reveal = true;
                }
            }
            Command::Keep | Command::Clear => {
                if let Control::Field(field) = focus {
                    let edit = if command == Command::Keep {
                        Edit::Restore(field)
                    } else {
                        Edit::Clear(field)
                    };
                    self.propose(edit, focus);
                }
            }
            _ => return Action::None,
        }
        Action::Redraw
    }

    fn activate_server(&mut self, control: Control, shell: &mut Shell) -> Action {
        if control == Control::Cancel {
            self.editor.form = None;
            return Action::Redraw;
        }
        let Some(form) = self.editor.form.as_mut().filter(|f| !f.stale) else {
            return Action::None;
        };
        if form.focus == Control::ImportPath && control == Control::Import {
            return self.import_input();
        }
        if form.focus != control && !self.finish_input(control) {
            return Action::Redraw;
        }
        match control {
            Control::Verify => self.propose(Edit::Toggle(Skip), Control::Field(Skip)),
            Control::RemoveCa => self.propose(Edit::RemoveCa, Control::Field(Skip)),
            Control::Field(field @ (Skip | DisableCompression)) => {
                self.propose(Edit::Toggle(field), control)
            }
            Control::Import => {
                if let Some(form) = &mut self.editor.form {
                    form.focus(Control::ImportPath);
                }
            }
            Control::ImportPath => {}
            Control::Apply => return self.command(Command::Apply, shell),
            _ => {}
        }
        Action::Redraw
    }

    pub(in crate::screen) fn cluster_mouse(
        &mut self,
        mouse: MouseEvent,
        point: Position,
        target: Option<Target>,
        shell: &mut Shell,
    ) -> Option<Action> {
        if self.editor.busy() {
            return Some(Action::None);
        }
        let click = mouse.kind == MouseEventKind::Down(MouseButton::Left);
        if let Some(modal) = &mut self.editor.modal {
            if let Some(key) = wheel(mouse) {
                return Some(help_scroll(&mut modal.scroll, key));
            }
            if click && let Some(Target::Answer(yes)) = target {
                return Some(self.answer(yes, shell));
            }
            return Some(Action::None);
        }
        if let Some(user) = &mut self.editor.user {
            if let Some(popup) = &mut user.popup {
                if let Some(key) = wheel(mouse) {
                    return Some(help_scroll(&mut popup.scroll, key));
                }
                if click && let Some(Target::User(c)) = target {
                    return Some(self.popup_click(c));
                }
                return Some(Action::None);
            }
            if self.targets.form.contains(point)
                && let Some(key) = wheel(mouse)
            {
                user.reveal = false;
                return Some(help_scroll(&mut user.scroll, key));
            }
        }
        if let Some(form) = &mut self.editor.context
            && self.targets.form.contains(point)
            && let Some(key) = wheel(mouse)
        {
            form.reveal = false;
            return Some(help_scroll(&mut form.scroll, key));
        }
        if click {
            match target {
                Some(Target::Context(control)) => {
                    return Some(self.activate_context(control, shell));
                }
                Some(Target::LinkNode(id)) if !self.editor.active() => {
                    return Some(self.click_link(shell, id));
                }
                Some(Target::User(c)) => return Some(self.activate_user(c, shell)),
                Some(Target::Command(command)) => return Some(self.command(command, shell)),
                Some(Target::Server(control)) => return Some(self.activate_server(control, shell)),
                Some(target) if self.editor.active() => {
                    return Some(self.navigate(Navigation::Select(target), shell));
                }
                Some(Target::Entry(id)) if self.editable(shell) && !self.actions.busy() => {
                    self.open_entry(shell, id);
                    return Some(Action::Redraw);
                }
                _ => {}
            }
        }
        if self.tab == Tab::Linker
            && !self.editor.active()
            && self.targets.entries.contains(point)
            && let Some(key) = wheel(mouse)
        {
            return self.scroll_links(shell, target, key);
        }
        if let Some(form) = &mut self.editor.form
            && self.targets.form.contains(point)
        {
            let key = match mouse.kind {
                MouseEventKind::ScrollUp => KeyCode::Up,
                MouseEventKind::ScrollDown => KeyCode::Down,
                _ => return Some(Action::None),
            };
            form.reveal = false;
            return Some(help_scroll(&mut form.scroll, key));
        }
        None
    }
}

fn wheel(mouse: MouseEvent) -> Option<KeyCode> {
    match mouse.kind {
        MouseEventKind::ScrollUp => Some(KeyCode::Up),
        MouseEventKind::ScrollDown => Some(KeyCode::Down),
        _ => None,
    }
}
