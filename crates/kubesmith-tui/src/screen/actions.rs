//! Terminal file commands. Only the workspace owner reads or writes a file.

mod form;
mod review;

use super::{
    Shell, Texts,
    text::{literal, monitor},
};
use FileSelectionPurpose as Purpose;
use form::Press;
pub(super) use form::{Field, Prompt};
use kubesmith_app::{
    AppError,
    commands::*,
    workspace::{FileSubject, MonitorState, RowId, StartupState, WorkspaceCache},
};
use std::path::PathBuf;

struct Batch {
    review: String,
    files: Vec<FilePreviewDto>,
    folder: Option<FileSelectionDto>,
    names: Vec<Option<String>>,
}

struct Pending {
    ticket: FileTicket,
    selection: u64,
    exit: bool,
}

pub(crate) struct Actions {
    texts: Texts,
    context: Option<FileActionContext>,
    limit: u64,
    pending: Option<Pending>,
    batch: Option<Batch>,
    generation: Option<u64>,
    quit_after: bool,
    writing: Option<DocumentIdDto>,
    pub(super) exit_pending: bool,
    underneath: Option<Prompt>,
    pub(super) prompt: Option<Prompt>,
    pub notice: Option<String>,
}

impl Actions {
    pub(super) fn new(texts: Texts) -> Self {
        Self {
            texts,
            context: None,
            limit: 0,
            pending: None,
            batch: None,
            generation: None,
            quit_after: false,
            writing: None,
            exit_pending: false,
            underneath: None,
            prompt: None,
            notice: None,
        }
    }
    pub fn attach(&mut self, context: FileActionContext, limit: u64) {
        self.context = Some(context);
        self.limit = limit;
    }
    pub(super) fn context(&self) -> Result<&FileActionContext, AppError> {
        self.context.as_ref().ok_or_else(|| {
            AppError::new(
                kubesmith_app::AppErrorKind::Internal,
                self.texts.label("work-stopped"),
            )
        })
    }
    fn read_only(shell: &Shell) -> bool {
        shell
            .snapshot()
            .and_then(|s| s.settings.as_ref())
            .is_none_or(|s| s.read_only.value)
    }
    pub fn busy(&self) -> bool {
        self.pending.is_some() || self.generation.is_some()
    }
    pub fn menu(&mut self, shell: &Shell, save: bool) {
        if self.busy() {
            return;
        }
        self.notice = None;
        let mut menu = Prompt::new(self.texts.label("file-action-menu"));
        menu.button("file-action-open-file", Press::Open);
        menu.button("file-action-open-folder", Press::Folder);
        menu.button("file-action-paste-yaml", Press::Paste);
        menu.button("file-action-new-kubeconfig", Press::New);
        if Self::read_only(shell) {
            menu.details
                .push(self.texts.help("file-storage-read-only").into());
        }
        if let Some(doc) = shell.selected_document() {
            let subject: FileSubjectDto = FileSubject {
                id: doc.id,
                revision: doc.revision,
            }
            .into();
            let save_as = || Press::Destination {
                subject: subject.clone(),
                export: false,
                previous: None,
            };
            let ordinary = if doc.target.is_none() {
                save_as()
            } else {
                Press::Save(subject.clone())
            };
            if save {
                if let Err(e) = self.press(ordinary, std::iter::empty(), shell) {
                    self.fail(e);
                }
                return;
            }
            menu.details.push(literal(&doc.display_name));
            menu.button("file-action-save", ordinary);
            menu.button("file-action-save-as", save_as());
            menu.button(
                "file-action-export",
                Press::Destination {
                    subject: subject.clone(),
                    export: true,
                    previous: None,
                },
            );
            if doc.target.is_some() {
                menu.button(
                    "file-action-compare",
                    Press::Command(FileCommand::Compare {
                        subject: subject.clone(),
                    }),
                );
                menu.button(
                    "file-action-reload",
                    Press::Command(FileCommand::Reload {
                        subject: subject.clone(),
                    }),
                );
            }
            menu.button(
                "file-action-close",
                Press::Command(FileCommand::Close { subject }),
            );
        } else if let Some(RowId::Source(id)) = shell.selected_row() {
            menu.button(
                "file-action-reopen",
                Press::Command(FileCommand::Reopen { source: id.into() }),
            );
        }
        if !save {
            menu.cancel();
            self.prompt = Some(menu);
        }
    }

    fn fail(&mut self, error: AppError) {
        self.quit_after = false;
        self.batch = None;
        self.exit_pending = false;
        let mut p = Prompt::new(self.texts.label("file-error-action"));
        p.details.push(literal(error.message()));
        if error.message() == self.texts.label("file-error-batch-limit") {
            p.details
                .push(self.texts.help("file-error-batch-limit").into());
        }
        p.button("action-close", Press::Dismiss);
        self.prompt = Some(p);
    }

    fn submit(&mut self, action: FileCommand, shell: &Shell) -> Result<(), AppError> {
        if let FileCommand::Save { subject }
        | FileCommand::SaveAs { subject, .. }
        | FileCommand::Compare { subject } = &action
        {
            self.writing = Some(subject.id.clone());
        }
        let ctx = self.context()?;
        let workspace_id = shell
            .snapshot()
            .ok_or_else(|| file_invalid_input(ctx))?
            .workspace_id()
            .token();
        let ticket = file_submit(
            ctx,
            FileSubmitArgs {
                workspace_id,
                action,
            },
        )?;
        self.pending = Some(Pending {
            ticket,
            selection: shell.intent,
            exit: self.exit_pending,
        });
        Ok(())
    }

    fn press(
        &mut self,
        press: Press,
        mut values: impl ExactSizeIterator<Item = String>,
        shell: &Shell,
    ) -> Result<(), AppError> {
        let t = self.texts;
        let ctx = self.context()?;
        let form =
            |title: &'static str, field: &'static str, button: &'static str, action: Press| {
                let mut p = Prompt::new(t.label(title));
                p.field(field, String::new());
                p.button(button, action);
                p.cancel();
                p
            };
        match press {
            Press::Dismiss => {
                self.prompt = self.underneath.take();
            }
            Press::Cancel => {
                if let Some(batch) = self.batch.take() {
                    self.submit(
                        FileCommand::Cancel {
                            review: batch.review,
                        },
                        shell,
                    )?;
                }
            }
            Press::Command(command) => self.submit(command, shell)?,
            Press::Open if values.len() == 0 => {
                let mut p = form(
                    "file-action-open-file",
                    "file-path",
                    "file-action-preview",
                    Press::Open,
                );
                p.buttons
                    .insert(1, ("file-action-add-path", Press::AddPath));
                p.buttons
                    .insert(2, ("file-action-remove-path", Press::RemovePath));
                p.details.push(t.native("help-file-paths").into());
                self.prompt = Some(p);
            }
            Press::Open => {
                let selection = ctx
                    .select(Purpose::OpenFiles {}, values.map(PathBuf::from).collect())?
                    .handle;
                self.submit(FileCommand::Preview { selection }, shell)?;
            }
            Press::Folder => {
                if let Some(value) = values.next() {
                    let selection = ctx
                        .select(Purpose::AddFolder {}, vec![value.into()])?
                        .handle;
                    self.submit(FileCommand::AddFolder { selection }, shell)?;
                } else {
                    self.prompt = Some(form(
                        "file-action-open-folder",
                        "file-review-folder",
                        "file-action-open-folder",
                        Press::Folder,
                    ));
                }
            }
            Press::New | Press::Paste => {
                if let Some(name) = values.next() {
                    let command = match values.next() {
                        Some(text) => FileCommand::Paste { name, text },
                        None => FileCommand::New { name },
                    };
                    self.submit(command, shell)?;
                } else {
                    let paste = matches!(press, Press::Paste);
                    let key = if paste {
                        "file-action-paste-yaml"
                    } else {
                        "file-action-new-kubeconfig"
                    };
                    let mut p = form(key, "file-storage-name", "file-action-create", press);
                    if paste {
                        p.field("file-review-yaml", String::new());
                        p.fields[0] = Field::new("file-storage-name", t.label(key).into());
                        p.focus = 1;
                        p.details.push(t.help("file-review-yaml").into());
                    }
                    self.prompt = Some(p);
                }
            }
            Press::Save(_) | Press::Destination { .. } if Self::read_only(shell) => {
                let mut p = Prompt::new(t.label("file-storage-read-only"));
                p.details.push(t.help("file-storage-read-only").into());
                p.button("action-close", Press::Dismiss);
                self.prompt = Some(p);
            }
            Press::Save(subject) => self.submit(FileCommand::Save { subject }, shell)?,
            Press::Destination {
                subject,
                export,
                previous,
            } => {
                if let Some(path) = values.next() {
                    let purpose = if export {
                        Purpose::Export {
                            subject: subject.clone(),
                        }
                    } else {
                        Purpose::SaveAs {
                            subject: subject.clone(),
                        }
                    };
                    let selection = ctx.select(purpose, vec![path.into()])?.handle;
                    let command = if export {
                        FileCommand::Export { subject, selection }
                    } else {
                        FileCommand::SaveAs { subject, selection }
                    };
                    self.submit(command, shell)?;
                } else {
                    let key = if export {
                        "file-action-export"
                    } else {
                        "file-action-save-as"
                    };
                    let mut p = form(
                        key,
                        "file-storage-destination",
                        key,
                        Press::Destination {
                            subject,
                            export,
                            previous: None,
                        },
                    );
                    if let Some(decision) = previous {
                        p.buttons.pop();
                        p.button(
                            "file-action-cancel",
                            Press::Command(FileCommand::Resolve {
                                decision,
                                answer: FileAnswerDto::Cancel,
                            }),
                        );
                    }
                    p.details.push(t.help(key).into());
                    if cfg!(unix) {
                        p.details.push(t.label("file-storage-permissions").into());
                    }
                    self.prompt = Some(p);
                }
            }
            Press::Plan => self.start_copies(shell)?,
            Press::Copy(_) | Press::AddPath | Press::RemovePath => {
                return Err(file_invalid_input(ctx));
            }
        }
        Ok(())
    }

    pub fn quit(&mut self, shell: &mut Shell) {
        if self.exit_pending {
            return;
        }
        if self.busy() {
            self.quit_after = true;
            return;
        }
        // The worker cannot receive a request until startup returns.
        if shell.snapshot().is_some_and(|s| {
            s.startup != StartupState::Ready
                && !s
                    .projection
                    .documents
                    .iter()
                    .any(|d| d.dirty || d.needs_destination)
        }) {
            shell.stop();
            return;
        }
        match self.context().and_then(FileActionContext::request_exit) {
            Ok(ticket) => {
                self.pending = Some(Pending {
                    ticket,
                    selection: shell.intent,
                    exit: true,
                });
                self.underneath = self.prompt.take();
                self.exit_pending = true;
            }
            Err(error) => self.fail(error),
        }
    }

    pub fn poll(&mut self, shell: &mut Shell, cache: &WorkspaceCache) -> bool {
        if let Some(expected) = self.generation {
            let Some(snapshot) = shell.snapshot() else {
                return false;
            };
            let ready = match snapshot.monitor {
                MonitorState::Ready { generation, .. }
                | MonitorState::Degraded { generation, .. } => {
                    generation >= expected && !snapshot.progress.reconciliation_pending
                }
                _ => false,
            };
            if !ready && !matches!(snapshot.startup, StartupState::Incomplete(_)) {
                return false;
            }
            self.generation = None;
            let (label, reason) = monitor(snapshot.monitor);
            let success = ready && reason.is_none();
            self.notice = Some(
                self.texts
                    .label(if success {
                        "file-result-folder"
                    } else {
                        reason.unwrap_or(label)
                    })
                    .into(),
            );
            if std::mem::take(&mut self.quit_after) && success {
                self.quit(shell);
            }
            return true;
        }
        let Some(pending) = self.pending.as_ref() else {
            return false;
        };
        let result = self
            .context()
            .and_then(|ctx| file_poll(ctx, pending.ticket.clone()));
        if matches!(result, Ok(FileCompletion::Pending)) {
            return false;
        }
        let Some(pending) = self.pending.take() else {
            return false;
        };
        shell.retry(cache);
        if !shell
            .snapshot()
            .is_some_and(|s| s.workspace_id().token() == pending.ticket.workspace_id)
        {
            *self = Self::new(self.texts);
            return true;
        }
        if pending.exit {
            self.exit_pending = false;
        }
        match result {
            Err(error) => self.fail(error),
            Ok(result) => {
                let done = self.complete(result, shell, pending.selection == shell.intent);
                if self.generation.is_none() && std::mem::take(&mut self.quit_after) && done {
                    self.quit(shell);
                }
            }
        }
        true
    }
}
