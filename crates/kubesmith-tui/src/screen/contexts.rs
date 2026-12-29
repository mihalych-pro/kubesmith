//! Keep context actions and graph reads scoped to the selected revision.

mod graph;
pub(super) use graph::{Graph, Lane};

use super::actions::Field;
use super::cluster::{self, Command, Navigation, entry_dto, subject};
use super::*;
use kubesmith_app::{AppError, commands::*};
use kubesmith_core::{discovery::DEFAULT_SIZE_LIMIT, model::CurrentContext, schema};
use std::collections::BTreeMap;

pub(super) enum Pending {
    Detail(ContextPending<ContextDetailDto>),
    Suggest(ContextPending<ContextSuggestionDto>, Box<[EntryIdDto; 2]>),
    Apply(ContextPending<ContextApplyDto>),
    History(ContextPending<ContextHistoryDto>),
}

pub(super) enum Reply {
    Detail(Box<ContextDetailDto>),
    Suggest(Box<ContextSuggestionDto>, Box<[EntryIdDto; 2]>),
    Apply(ContextApplyDto),
    History(ContextHistoryDto),
}

impl Pending {
    pub fn poll(&mut self) -> Result<Option<Reply>, AppError> {
        Ok(match self {
            Self::Detail(pending) => pending.poll()?.map(|value| Reply::Detail(Box::new(value))),
            Self::Suggest(pending, pair) => pending
                .poll()?
                .map(|suggestion| Reply::Suggest(Box::new(suggestion), pair.clone())),
            Self::Apply(pending) => pending.poll()?.map(Reply::Apply),
            Self::History(pending) => pending.poll()?.map(Reply::History),
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Control {
    Name,
    Server,
    User,
    Namespace,
    Current,
    Apply,
    Cancel,
}

impl Control {
    pub fn key(self) -> &'static str {
        match self {
            Self::Name => "NamedContext.name",
            Self::Server => "Context.cluster",
            Self::User => "Context.user",
            Self::Namespace => "Context.namespace",
            Self::Current => "context-set-current",
            Self::Apply => "cluster-apply",
            Self::Cancel => "cluster-cancel",
        }
    }

    pub fn title(self, texts: Texts) -> &'static str {
        schema::help(self.key(), texts.0)
            .map_or_else(|| texts.label(self.key()), |help| &help.title)
    }

    pub fn help(self, texts: Texts) -> &'static str {
        schema::help(self.key(), texts.0).map_or_else(|| texts.help(self.key()), |help| &help.hint)
    }

    pub fn text(self) -> bool {
        matches!(self, Self::Name | Self::Namespace)
    }

    pub(super) fn from_field(field: ContextFieldDto) -> Self {
        match field {
            ContextFieldDto::Name => Self::Name,
            ContextFieldDto::Server => Self::Server,
            ContextFieldDto::User => Self::User,
            ContextFieldDto::Namespace => Self::Namespace,
            ContextFieldDto::Context | ContextFieldDto::Current => Self::Apply,
        }
    }
}

type Choices = Vec<(EntryIdDto, String)>;

pub(super) struct Form {
    pub subject: FileSubjectDto,
    pub detail: Option<ContextDetailDto>,
    pub focus: Control,
    pub stale: bool,
    pub error: Option<String>,
    pub reveal: bool,
    pub scroll: Help,
    pub linked: bool,
    pub current: bool,
    name: Field,
    namespace: Field,
    baseline_name: String,
    baseline_namespace: String,
    baseline: [Option<EntryIdDto>; 2],
    choices: [Choices; 2],
    selected: [Option<EntryIdDto>; 2],
}

impl Form {
    fn new(
        shell: &Shell,
        subject: FileSubjectDto,
        detail: Option<ContextDetailDto>,
        suggestion: Option<(String, [EntryIdDto; 2])>,
    ) -> Self {
        let linked = suggestion.is_some();
        let (name, selected) = if let Some((name, [server, user])) = suggestion {
            (name, [Some(server), Some(user)])
        } else if let Some(detail) = &detail {
            (
                detail.relation.entry.name.clone().unwrap_or_default(),
                [
                    resolved(&detail.relation.server).cloned(),
                    resolved(&detail.relation.user).cloned(),
                ],
            )
        } else {
            (String::new(), [None, None])
        };
        let namespace = detail
            .as_ref()
            .and_then(|item| item.relation.namespace.clone())
            .unwrap_or_default();
        let current = detail.as_ref().is_some_and(|item| {
            current_entry(shell).is_some_and(|id| entry_dto(id) == item.relation.entry.id)
        });
        Self {
            subject,
            detail,
            focus: Control::Name,
            stale: false,
            error: None,
            reveal: true,
            scroll: Help::default(),
            linked,
            current,
            name: Field::new(Control::Name.key(), name.clone()),
            namespace: Field::new(Control::Namespace.key(), namespace.clone()),
            baseline_name: name,
            baseline_namespace: namespace,
            baseline: selected.clone(),
            choices: [
                choices(shell, EntryKind::Cluster),
                choices(shell, EntryKind::User),
            ],
            selected,
        }
    }

    pub fn modified(&self) -> bool {
        self.name.value != self.baseline_name
            || self.namespace.value != self.baseline_namespace
            || self.selected != self.baseline
            || self.name.overflow
            || self.namespace.overflow
    }

    pub fn can_edit(&self) -> bool {
        self.detail.as_ref().is_none_or(|detail| detail.editable) && !self.stale
    }

    pub fn can_set_current(&self) -> bool {
        !self.stale
            && !self.modified()
            && !self.current
            && self
                .detail
                .as_ref()
                .is_some_and(|detail| detail.can_set_current)
    }

    pub fn controls(&self) -> Vec<Control> {
        let mut controls = vec![
            Control::Name,
            Control::Server,
            Control::User,
            Control::Namespace,
        ];
        if self.can_set_current() {
            controls.push(Control::Current);
        }
        if self.can_edit() {
            controls.push(Control::Apply);
        }
        controls.push(Control::Cancel);
        controls
    }

    fn select_control(&mut self, control: Control) {
        self.focus = control;
        self.reveal = true;
    }

    pub fn input(&self, control: Control) -> Option<&Field> {
        match control {
            Control::Name => Some(&self.name),
            Control::Namespace => Some(&self.namespace),
            _ => None,
        }
    }

    fn input_mut(&mut self) -> Option<&mut Field> {
        if !self.can_edit() {
            return None;
        }
        match self.focus {
            Control::Name => Some(&mut self.name),
            Control::Namespace
                if self
                    .detail
                    .as_ref()
                    .is_none_or(|item| item.namespace_available) =>
            {
                Some(&mut self.namespace)
            }
            _ => None,
        }
    }

    pub fn paste(&mut self, value: &str) -> bool {
        let Some(input) = self.input_mut() else {
            return false;
        };
        input.insert(value, DEFAULT_SIZE_LIMIT);
        self.reveal = true;
        self.error = None;
        true
    }

    pub fn reference(&self, texts: Texts, control: Control) -> (String, bool) {
        let side = usize::from(control == Control::User);
        if let Some(id) = &self.selected[side]
            && let Some((_, name)) = self.choices[side].iter().find(|(choice, _)| choice == id)
        {
            return (text::literal(name), false);
        }
        if let Some(detail) = &self.detail {
            let reference = if side == 0 {
                &detail.relation.server
            } else {
                &detail.relation.user
            };
            return reference_text(texts, reference);
        }
        (texts.label("cluster-unset").into(), false)
    }

    fn cycle(&mut self, forward: bool) {
        let side = usize::from(self.focus == Control::User);
        let choices = &self.choices[side];
        if choices.is_empty() || !self.can_edit() {
            return;
        }
        let current = choices
            .iter()
            .position(|(id, _)| Some(id) == self.selected[side].as_ref());
        let next = match (current, forward) {
            (Some(index), true) => (index + 1) % choices.len(),
            (Some(index), false) => (index + choices.len() - 1) % choices.len(),
            (None, true) => 0,
            (None, false) => choices.len() - 1,
        };
        self.selected[side] = Some(choices[next].0.clone());
        self.error = None;
        self.reveal = true;
    }

    fn args(&self) -> ContextApplyArgs {
        let existing = self.detail.is_some();
        ContextApplyArgs {
            subject: self.subject.clone(),
            target: self
                .detail
                .as_ref()
                .map_or(ContextTargetDto::New {}, |detail| {
                    ContextTargetDto::Existing {
                        entry: detail.relation.entry.id.clone(),
                    }
                }),
            draft: ContextDraftDto {
                name: (!existing || self.name.value != self.baseline_name)
                    .then(|| self.name.value.clone()),
                server: (!existing || self.selected[0] != self.baseline[0])
                    .then(|| self.selected[0].clone())
                    .flatten(),
                user: (!existing || self.selected[1] != self.baseline[1])
                    .then(|| self.selected[1].clone())
                    .flatten(),
                namespace: if self.namespace.value == self.baseline_namespace {
                    ContextNamespaceDto::Keep {}
                } else if self.namespace.value.is_empty() {
                    ContextNamespaceDto::Remove {}
                } else {
                    ContextNamespaceDto::Set {
                        value: self.namespace.value.clone(),
                    }
                },
            },
        }
    }
}

pub(super) fn resolved(reference: &ContextReferenceDto) -> Option<&EntryIdDto> {
    match &reference.state {
        ContextReferenceStateDto::Resolved { entry } => Some(entry),
        _ => None,
    }
}

pub(super) fn reference_text(texts: Texts, reference: &ContextReferenceDto) -> (String, bool) {
    let name = reference
        .name
        .as_deref()
        .map(text::literal)
        .unwrap_or_default();
    let status = match reference.state {
        ContextReferenceStateDto::Resolved { .. } => return (name, false),
        ContextReferenceStateDto::Missing => "linker-reference-missing",
        ContextReferenceStateDto::Ambiguous => "linker-reference-ambiguous",
        ContextReferenceStateDto::Unavailable => "linker-unavailable",
    };
    let status = texts.label(status);
    if name.is_empty() {
        (status.into(), true)
    } else {
        (format!("{status} · {name}"), true)
    }
}

pub(super) fn current_entry(shell: &Shell) -> Option<EntryId> {
    let CurrentContext::Set { name } = &shell.selected_document()?.current_context else {
        return None;
    };
    let Some(EntryCollection::Available { rows }) = shell.entries(EntryKind::Context) else {
        return None;
    };
    let mut matched = rows.iter().filter(|row| row.name.as_deref() == Some(name));
    let entry = matched.next()?;
    matched.next().is_none().then_some(entry.id)
}

fn choices(shell: &Shell, kind: EntryKind) -> Choices {
    let Some(EntryCollection::Available { rows }) = shell.entries(kind) else {
        return Vec::new();
    };
    let mut counts = BTreeMap::new();
    for name in rows.iter().filter_map(|row| row.name.as_deref()) {
        *counts.entry(name).or_insert(0usize) += 1;
    }
    rows.iter()
        .filter_map(|row| {
            let name = row.name.as_ref().filter(|name| !name.is_empty())?;
            (counts.get(name.as_str()) == Some(&1)).then(|| (entry_dto(row.id), name.clone()))
        })
        .collect()
}

pub(super) fn native_entry(shell: &Shell, id: &EntryIdDto) -> Option<EntryId> {
    let kind = match id.kind {
        EntryKindDto::Cluster => EntryKind::Cluster,
        EntryKindDto::Context => EntryKind::Context,
        EntryKindDto::User => EntryKind::User,
    };
    let Some(EntryCollection::Available { rows }) = shell.entries(kind) else {
        return None;
    };
    let entry = rows.get(id.index)?;
    (entry_dto(entry.id) == *id).then_some(entry.id)
}

impl Screen {
    fn submit_context(
        &mut self,
        command: impl FnOnce(&ContextEditorContext) -> Result<Pending, AppError>,
    ) {
        match self
            .actions
            .context()
            .and_then(|files| command(&ContextEditorContext::local(files)))
        {
            Ok(pending) => {
                self.editor.pending = Some(cluster::Pending::Context(Box::new(pending)));
                self.actions.notice = None;
            }
            Err(error) => self.cluster_error(error),
        }
    }

    pub(super) fn open_context(&mut self, subject: FileSubjectDto, entry: EntryIdDto) {
        self.submit_context(|context| {
            context_detail(context, ContextEntryArgs { subject, entry }).map(Pending::Detail)
        });
    }

    pub(super) fn create_context(
        &mut self,
        shell: &Shell,
        subject: FileSubjectDto,
        suggestion: Option<(String, [EntryIdDto; 2])>,
    ) {
        self.editor.context = Some(Box::new(Form::new(shell, subject, None, suggestion)));
        self.focus = Focus::Entries;
    }

    pub(super) fn context_history(&mut self, subject: FileSubjectDto, redo: bool) {
        self.submit_context(|context| {
            let args = ContextSubjectArgs { subject };
            if redo {
                context_redo(context, args)
            } else {
                context_undo(context, args)
            }
            .map(Pending::History)
        });
    }

    pub(super) fn receive_context(&mut self, shell: &mut Shell, reply: Reply) {
        match reply {
            Reply::Detail(detail) => {
                let entry = native_entry(shell, &detail.relation.entry.id);
                if self.tab == Tab::Contexts
                    && subject(shell).as_ref() == Some(&detail.subject)
                    && entry.is_some()
                    && entry == shell.selected_entry()
                {
                    self.editor.context = Some(Box::new(Form::new(
                        shell,
                        detail.subject.clone(),
                        Some(*detail),
                        None,
                    )));
                }
            }
            Reply::Suggest(suggestion, pair) => {
                if self.tab == Tab::Linker && subject(shell).as_ref() == Some(&suggestion.subject) {
                    self.create_context(shell, suggestion.subject, Some((suggestion.name, *pair)));
                }
            }
            Reply::Apply(ContextApplyDto::Applied { entry, .. }) => {
                self.editor.context = None;
                if self.tab == Tab::Contexts
                    && let Some(id) = native_entry(shell, &entry)
                {
                    self.open_entry(shell, id);
                }
            }
            Reply::Apply(ContextApplyDto::Refused { field, message, .. }) => {
                if let Some(form) = &mut self.editor.context {
                    form.error = Some(text::literal(&message));
                    let control = Control::from_field(field);
                    if form.controls().contains(&control) {
                        form.select_control(control);
                    }
                }
            }
            Reply::History(history) => {
                shell.clear_entry();
                if subject(shell).as_ref() != Some(&history.subject) {
                    self.actions.notice = Some(self.texts.label("cluster-invalidated").into());
                }
            }
        }
    }

    pub(super) fn context_key(&mut self, key: KeyEvent, shell: &mut Shell) -> Action {
        let Some(form) = &mut self.editor.context else {
            return Action::None;
        };
        let ctrl = key.modifiers == KeyModifiers::CONTROL;
        let save = ctrl && key.code == KeyCode::Char('s');
        if save
            || key.code == KeyCode::F(2)
            || (key.code == KeyCode::Char('f') && !form.focus.text())
        {
            return self.navigate(Navigation::Menu(save), shell);
        }
        if key.code == KeyCode::Char('q') && !form.focus.text() {
            return self.cluster_quit(shell);
        }
        match key.code {
            KeyCode::Esc => return self.navigate(Navigation::Back, shell),
            KeyCode::PageUp | KeyCode::PageDown => {
                form.reveal = false;
                return help_scroll(&mut form.scroll, key.code);
            }
            KeyCode::F(4) if key.kind == KeyEventKind::Press => {
                return self.command(Command::Apply, shell);
            }
            _ => {}
        }
        if let Some(input) = form.input_mut()
            && input.edit(key, DEFAULT_SIZE_LIMIT)
        {
            form.error = None;
            form.reveal = true;
            return Action::Redraw;
        }
        match key.code {
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Up | KeyCode::Down => {
                let controls = form.controls();
                let forward = matches!(key.code, KeyCode::Tab | KeyCode::Down)
                    && key.modifiers != KeyModifiers::SHIFT;
                let index = controls
                    .iter()
                    .position(|control| *control == form.focus)
                    .unwrap_or(0);
                let delta = if forward { 1 } else { controls.len() - 1 };
                form.select_control(controls[(index + delta) % controls.len()]);
            }
            KeyCode::Left | KeyCode::Right
                if matches!(form.focus, Control::Server | Control::User) =>
            {
                form.cycle(key.code == KeyCode::Right);
            }
            KeyCode::Enter | KeyCode::Char(' ') if key.kind == KeyEventKind::Press => {
                let control = form.focus;
                return self.activate_context(control, shell);
            }
            _ => return Action::None,
        }
        Action::Redraw
    }

    pub(super) fn activate_context(&mut self, control: Control, shell: &Shell) -> Action {
        let Some(form) = &mut self.editor.context else {
            return Action::None;
        };
        if !form.controls().contains(&control) {
            return Action::None;
        }
        let already_focused = control == form.focus;
        form.select_control(control);
        if control == Control::Cancel {
            self.editor.context = None;
        } else if subject(shell).as_ref() != Some(&form.subject) || shell.stale() {
            form.stale = true;
        } else {
            match control {
                Control::Current if form.can_set_current() => {
                    if let Some(detail) = &form.detail {
                        let args = ContextEntryArgs {
                            subject: form.subject.clone(),
                            entry: detail.relation.entry.id.clone(),
                        };
                        self.submit_context(|context| {
                            context_set_current(context, args).map(Pending::Apply)
                        });
                    }
                }
                Control::Apply if form.can_edit() => {
                    if form.name.overflow || form.namespace.overflow {
                        form.error = Some(self.texts.label("reason-too-large").into());
                        form.select_control(if form.name.overflow {
                            Control::Name
                        } else {
                            Control::Namespace
                        });
                    } else {
                        let args = form.args();
                        self.submit_context(|context| {
                            context_apply(context, args).map(Pending::Apply)
                        });
                    }
                }
                Control::Server | Control::User if already_focused => form.cycle(true),
                _ => {}
            }
        }
        Action::Redraw
    }
}
