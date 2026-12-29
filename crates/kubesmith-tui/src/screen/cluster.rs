//! Submit editor commands once. Poll the reply between input events.

mod form;
mod input;

use super::*;
use ClusterChange::{Keep, Remove, Set};
pub(super) use ClusterFieldDto::{
    self as Field, CertificateAuthority as Path, CertificateAuthorityData as Data,
    InsecureSkipTlsVerify as Skip, *,
};
use ClusterValue::{Invalid, Present, Protected};
use form::Edit;
pub(super) use form::{Control, Form};
use kubesmith_app::{
    AppError, AppErrorKind,
    commands::*,
    workspace::{FileSubject, WorkspaceCache},
};
use std::io::Read;
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Default)]
pub(super) struct Editor {
    pub form: Option<Form>,
    pub user: Option<Box<user::UserForm>>,
    pub context: Option<Box<contexts::Form>>,
    pub(super) pending: Option<Pending>,
    pub modal: Option<Modal>,
    quit_after: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Command {
    Add,
    Undo,
    Redo,
    Apply,
    Back,
    Keep,
    Clear,
    Replace,
    Link,
}

impl Command {
    pub fn label_for(self, tab: Tab) -> (&'static str, &'static str) {
        match (tab, self) {
            (Tab::Contexts, Self::Add) => ("F3", "context-add"),
            (Tab::Users, Self::Add) => ("F3", "user-add"),
            (Tab::Users, Self::Back) => ("Esc", "user-back"),
            _ => self.label(),
        }
    }

    pub fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Add => ("F3", "cluster-add"),
            Self::Undo => ("F5", "cluster-undo"),
            Self::Redo => ("F6", "cluster-redo"),
            Self::Apply => ("F4", "cluster-apply"),
            Self::Back => ("Esc", "cluster-back"),
            Self::Keep => ("^K", "cluster-keep"),
            Self::Clear => ("^X", "cluster-clear"),
            Self::Replace => ("^U", "cluster-replace"),
            Self::Link => ("F3", "linker-link"),
        }
    }
}

pub(super) enum Navigation {
    Back,
    Menu(bool),
    Quit,
    Select(Target),
    History(FileSubjectDto, bool),
}

pub(super) struct Modal {
    pub title: &'static str,
    pub buttons: [&'static str; 2],
    pub effects: Vec<String>,
    pub accept: bool,
    pub scroll: Help,
    decision: Decision,
}

enum Decision {
    Leave(Navigation),
    Edit(Edit, Vec<Field>, Control),
    Submit(ClusterConfirmationDto),
    UserSubmit(UserConfirmationDto),
}

type Import = Result<String, &'static str>;

pub(super) enum Pending {
    Context(Box<contexts::Pending>),
    User(user::Pending),
    Detail(ClusterPending<ClusterDetailDto>),
    Apply(ClusterPending<ClusterApplyDto>),
    History(ClusterPending<ClusterHistoryDto>),
    Import(Receiver<Import>),
}

enum Reply {
    Context(Box<contexts::Reply>),
    User(Box<user::Reply>),
    Detail(Box<ClusterDetailDto>),
    Apply(ClusterApplyDto),
    History(ClusterHistoryDto),
    Import(Import),
}

macro_rules! masked_debug {
    ($($name:ty),+) => {
        $(impl std::fmt::Debug for $name {
            fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                formatter.write_str(concat!(stringify!($name), "(<masked>)"))
            }
        })+
    };
}

pub(super) mod user;

masked_debug!(Editor, Modal, Decision, Form, Edit, Pending, Reply);

impl Pending {
    fn poll(&mut self) -> Result<Option<Reply>, AppError> {
        Ok(match self {
            Self::Context(p) => p.poll()?.map(Box::new).map(Reply::Context),
            Self::User(p) => p.poll()?.map(Box::new).map(Reply::User),
            Self::Detail(p) => p.poll()?.map(Box::new).map(Reply::Detail),
            Self::Apply(p) => p.poll()?.map(Reply::Apply),
            Self::History(p) => p.poll()?.map(Reply::History),
            Self::Import(rx) => match rx.try_recv() {
                Ok(result) => Some(Reply::Import(result)),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Reply::Import(Err("cluster-ca-error"))),
            },
        })
    }
}

impl Editor {
    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn active(&self) -> bool {
        self.form.is_some() || self.user.is_some() || self.context.is_some()
    }
    pub fn entering(&self) -> bool {
        self.modal.is_none()
            && (self.context.as_ref().is_some_and(|form| form.focus.text())
                || self.form.as_ref().is_some_and(|f| f.input.is_some())
                || self
                    .user
                    .as_ref()
                    .is_some_and(|f| f.focus.text() && f.popup.is_none()))
    }
}

pub(super) fn subject(shell: &Shell) -> Option<FileSubjectDto> {
    let doc = shell.selected_document()?;
    Some(
        FileSubject {
            id: doc.id,
            revision: doc.revision,
        }
        .into(),
    )
}

pub(super) fn entry_dto(id: EntryId) -> EntryIdDto {
    EntryIdDto {
        workspace_id: id.workspace.token(),
        document_id: id.document.into(),
        revision: id.revision.value().to_string(),
        kind: id.kind.into(),
        index: id.index,
    }
}

impl Screen {
    pub(super) fn editable(&self, shell: &Shell) -> bool {
        matches!(self.tab, Tab::Servers | Tab::Users | Tab::Contexts)
            && self.actions.context().is_ok()
            && matches!(
                self.collection(shell),
                Some(EntryCollection::Available { .. })
            )
            && !shell.stale()
    }

    pub(super) fn editor_commands(&self, shell: &Shell) -> Vec<Command> {
        let mut commands = Vec::new();
        if self.tab == Tab::Linker && self.links.pair(shell).is_some() && !self.editor.active() {
            commands.push(Command::Link);
        }
        if self.editable(shell)
            && !self.editor.form.as_ref().is_some_and(|f| f.stale)
            && !self.editor.user.as_ref().is_some_and(|f| f.stale)
            && !self.editor.context.as_ref().is_some_and(|f| f.stale)
            && let Some(doc) = shell.selected_document()
        {
            if !self.editor.active() {
                commands.push(Command::Add);
            }
            if doc.can_undo {
                commands.push(Command::Undo);
            }
            if doc.can_redo {
                commands.push(Command::Redo);
            }
        }
        commands
    }

    fn submit_cluster(
        &mut self,
        command: impl FnOnce(&ClusterContext) -> Result<Pending, AppError>,
    ) {
        match self
            .actions
            .context()
            .and_then(|files| command(&ClusterContext::local(files)))
        {
            Ok(pending) => {
                self.editor.pending = Some(pending);
                self.actions.notice = None;
            }
            Err(error) => self.cluster_error(error),
        }
    }

    pub(super) fn cluster_error(&mut self, error: AppError) {
        let message = text::literal(error.message());
        if let Some(form) = &mut self.editor.form {
            form.error = Some(message);
        } else if let Some(form) = &mut self.editor.user {
            form.popup = None;
            form.error = Some(message);
        } else if let Some(form) = &mut self.editor.context {
            form.error = Some(message);
        } else {
            self.actions.notice = Some(message);
        }
    }

    pub(super) fn open_entry(&mut self, shell: &mut Shell, id: EntryId) {
        if !self.editable(shell) || !shell.select_entry(id) {
            return;
        }
        let Some(subject) = subject(shell) else {
            return;
        };
        self.focus = Focus::Entries;
        if self.tab == Tab::Contexts {
            self.open_context(subject, entry_dto(id));
            return;
        }
        if self.tab == Tab::Users {
            self.open_user(subject, entry_dto(id));
            return;
        }
        let args = ClusterDetailArgs {
            subject,
            entry: entry_dto(id),
        };
        self.submit_cluster(|ctx| cluster_detail(ctx, args).map(Pending::Detail));
    }

    fn submit_draft(&mut self, confirmation: Option<ClusterConfirmationDto>) {
        if let Some(form) = &self.editor.form
            && !form.stale
        {
            let args = form.apply_args(confirmation);
            self.submit_cluster(|ctx| cluster_apply(ctx, args).map(Pending::Apply));
        }
    }

    pub(crate) fn poll_editor(&mut self, shell: &mut Shell, cache: &WorkspaceCache) -> bool {
        let Some(pending) = &mut self.editor.pending else {
            return false;
        };
        let reply = pending.poll();
        if matches!(reply, Ok(None)) {
            return false;
        }
        let mutation = match pending {
            Pending::Context(inner) => {
                matches!(
                    **inner,
                    contexts::Pending::Apply(_) | contexts::Pending::History(_)
                )
            }
            _ => matches!(
                pending,
                Pending::Apply(_) | Pending::History(_) | Pending::User(user::Pending::Apply(_))
            ),
        };
        self.editor.pending = None;
        shell.retry(cache);
        match reply {
            Ok(Some(reply)) => self.receive(shell, reply),
            Err(error) if mutation && error.kind() == AppErrorKind::Internal => {
                self.editor = Editor::default();
                self.actions.notice = Some(self.texts.label("cluster-uncertain").into());
                shell.clear_entry();
            }
            Err(error) => self.cluster_error(error),
            Ok(None) => {}
        }
        self.sync_editor(shell);
        if !self.editor.busy() && std::mem::take(&mut self.editor.quit_after) {
            self.editor.modal = None;
            if self.navigate(Navigation::Quit, shell) == Action::Quit {
                self.actions.quit(shell);
            }
        }
        true
    }

    pub(super) fn sync_editor(&mut self, shell: &Shell) {
        let current = subject(shell);
        let (original, stale) = if let Some(form) = &mut self.editor.form {
            (&form.subject, &mut form.stale)
        } else if let Some(user) = &mut self.editor.user {
            (&user.subject, &mut user.stale)
        } else if let Some(form) = &mut self.editor.context {
            (&form.subject, &mut form.stale)
        } else {
            return;
        };
        if current.as_ref().is_none_or(|s| s.id != original.id) {
            self.editor = Editor::default();
            self.actions.notice = Some(self.texts.label("cluster-invalidated").into());
            self.help = None;
        } else if (current.as_ref() != Some(original) || shell.stale())
            && !self
                .editor
                .pending
                .as_ref()
                .is_some_and(|pending| match pending {
                    Pending::Context(inner) => matches!(**inner, contexts::Pending::Apply(_)),
                    _ => matches!(
                        pending,
                        Pending::Apply(_) | Pending::User(user::Pending::Apply(_))
                    ),
                })
            && !*stale
        {
            *stale = true;
            if let Some(user) = &mut self.editor.user {
                user.popup = None;
            }
            self.editor.modal = None;
            self.editor.pending = None;
        }
    }

    fn current_entry(&self, shell: &Shell, entry: &EntryIdDto) -> Option<EntryId> {
        let id = self.entry_rows(shell).get(entry.index)?.id;
        (entry_dto(id) == *entry).then_some(id)
    }

    fn receive(&mut self, shell: &mut Shell, reply: Reply) {
        match reply {
            Reply::Context(reply) => self.receive_context(shell, *reply),
            Reply::User(reply) => self.receive_user(shell, *reply),
            Reply::Detail(detail) => {
                if let Some(subject) = subject(shell)
                    && self
                        .current_entry(shell, &detail.entry)
                        .is_some_and(|id| Some(id) == shell.selected_entry())
                {
                    self.editor.form = Some(Form::new(subject, Some(*detail)));
                } else {
                    self.actions.notice = Some(self.texts.label("cluster-invalidated").into());
                }
            }
            Reply::Apply(ClusterApplyDto::Applied { entry, .. }) => {
                self.editor.form = None;
                if let Some(id) = self.current_entry(shell, &entry) {
                    self.open_entry(shell, id);
                } else {
                    self.actions.notice = Some(self.texts.label("cluster-invalidated").into());
                }
            }
            Reply::Apply(ClusterApplyDto::Refused { field, message, .. }) => {
                if let Some(form) = &mut self.editor.form {
                    form.focus(if field == Cluster {
                        Control::Apply
                    } else {
                        Control::Field(field)
                    });
                    form.error = Some(text::literal(&message));
                }
            }
            Reply::Apply(ClusterApplyDto::Review { confirmation }) => {
                if let Some(form) = &self.editor.form {
                    let effects = confirmation
                        .effects
                        .iter()
                        .map(|&field| {
                            let replace = form.state(field) == "cluster-replace";
                            effect(self.texts, field, replace)
                        })
                        .collect();
                    self.review(effects, Decision::Submit(confirmation));
                }
            }
            Reply::History(history) => {
                shell.clear_entry();
                if subject(shell).as_ref() != Some(&history.subject) {
                    self.actions.notice = Some(self.texts.label("cluster-invalidated").into());
                }
            }
            Reply::Import(result) => {
                self.sync_editor(shell);
                if let Some(form) = &mut self.editor.form
                    && !form.stale
                {
                    match result {
                        Ok(data) => self.propose(Edit::Pem(data), Control::Field(Data)),
                        Err(key) => form.error = Some(self.texts.label(key).into()),
                    }
                }
            }
        }
    }

    fn import(&mut self, path: String) {
        let (send, receive) = mpsc::sync_channel(1);
        let spawn = std::thread::Builder::new().spawn(move || {
            let _ = send.send(read_pem(&path));
        });
        if spawn.is_ok() {
            self.editor.pending = Some(Pending::Import(receive));
        } else if let Some(form) = &mut self.editor.form {
            form.error = Some(self.texts.label("cluster-ca-error").into());
        }
    }
}

fn read_pem(path: &str) -> Import {
    const ERROR: &str = "cluster-ca-error";
    const LIMIT: u64 = kubesmith_core::cluster_editor::MAX_PEM_BYTES as u64;
    let metadata = std::fs::metadata(path).map_err(|_| ERROR)?;
    if !metadata.is_file() {
        return Err(ERROR);
    }
    let file = std::fs::File::open(path).map_err(|_| ERROR)?;
    let mut bytes = vec![];
    if file
        .take(LIMIT + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ERROR)? as u64
        > LIMIT
    {
        return Err("cluster-ca-limit");
    }
    kubesmith_core::cluster_editor::validate_pem(&bytes).map_err(|_| ERROR)?;
    String::from_utf8(bytes).map_err(|_| ERROR)
}

fn effect(t: Texts, field: Field, replace: bool) -> String {
    match field {
        Skip => t.label("cluster-disable-skip").into(),
        Path if !replace => t.label("cluster-clear-path").into(),
        Data if !replace => t.label("cluster-clear-data").into(),
        _ => t.named(
            if replace {
                "cluster-replace-protected"
            } else {
                "cluster-clear-protected"
            },
            "field",
            Control::Field(field).title(t),
        ),
    }
}
