use super::super::{self as editor, AppError, Decision, Screen, Shell, subject};
use super::credentials::Source;
use super::*;
use std::sync::mpsc::{self, Receiver, TryRecvError};

pub(in crate::screen) enum Pending {
    Detail(UserPending<UserDetailDto>),
    Apply(UserPending<UserApplyDto>),
    Inspect(
        UserPending<UserInspectionResultDto>,
        Option<UserTokenFieldDto>,
    ),
    Reveal(UserPending<UserRevealDto>),
    Preset(UserPending<UserPresetPreviewDto>, UserPresetInputDto),
    Import(Receiver<credentials::Result<String>>),
}
pub(in crate::screen::cluster) enum Reply {
    Detail(Box<UserDetailDto>),
    Apply(UserApplyDto),
    Inspect(UserInspectionResultDto, Option<UserTokenFieldDto>),
    Reveal(UserRevealDto),
    Preset(UserPresetPreviewDto, UserPresetInputDto),
    Import(credentials::Result<String>),
}
masked_debug!(Pending, Reply);
impl Pending {
    pub(in crate::screen::cluster) fn poll(&mut self) -> Result<Option<Reply>, AppError> {
        Ok(match self {
            Self::Detail(p) => p.poll()?.map(Box::new).map(Reply::Detail),
            Self::Apply(p) => p.poll()?.map(Reply::Apply),
            Self::Inspect(p, field) => p.poll()?.map(|r| Reply::Inspect(r, *field)),
            Self::Reveal(p) => p.poll()?.map(Reply::Reveal),
            Self::Preset(p, input) => p.poll()?.map(|r| Reply::Preset(r, input.clone())),
            Self::Import(receiver) => match receiver.try_recv() {
                Ok(r) => Some(Reply::Import(r)),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => Some(Reply::Import(Err("user-import-invalid"))),
            },
        })
    }
}

impl Screen {
    fn submit_user(&mut self, command: impl FnOnce(&UserContext) -> Result<Pending, AppError>) {
        match self
            .actions
            .context()
            .and_then(|files| command(&UserContext::local(files)))
        {
            Ok(pending) => {
                self.editor.pending = Some(editor::Pending::User(pending));
                self.actions.notice = None;
            }
            Err(error) => self.cluster_error(error),
        }
    }
    pub(in crate::screen::cluster) fn open_user(
        &mut self,
        subject: FileSubjectDto,
        entry: EntryIdDto,
    ) {
        self.submit_user(|ctx| {
            user_detail(ctx, UserDetailArgs { subject, entry }).map(Pending::Detail)
        });
    }
    pub(in crate::screen::cluster) fn submit_user_draft(
        &mut self,
        confirmation: Option<UserConfirmationDto>,
    ) {
        let Some(form) = self.editor.user.as_mut().filter(|f| !f.stale) else {
            return;
        };
        if form.importing.is_some() {
            form.focus = Control::Path;
            form.reveal = true;
            return;
        }
        if form.presets[form.selection].id != UserPresetIdDto::Custom {
            form.section = Section::Exec;
            form.focus = Control::Propose;
            form.reveal = true;
            self.preset_preview();
            return;
        }
        let draft = match form.draft() {
            Ok(draft) => draft,
            Err(c) => {
                match c {
                    Control::Scalar(f) => form.focus_field(f),
                    Control::Cell(i, _) => form.focus_field(i.field),
                    _ => {}
                }
                form.focus = c;
                form.error = Some(self.texts.label("reason-too-large").into());
                return;
            }
        };
        let args = UserApplyArgs {
            subject: form.subject.clone(),
            target: form.target(),
            draft,
            confirmation,
        };
        self.submit_user(|ctx| user_apply(ctx, args).map(Pending::Apply));
    }
    pub(super) fn preset_preview(&mut self) {
        let Some(form) = &mut self.editor.user else {
            return;
        };
        let preset = match form.proposal() {
            Ok(v) => v,
            Err(c) => {
                form.focus = c;
                form.error = Some(self.texts.label("user-field-required").into());
                return;
            }
        };
        let args = UserPresetArgs {
            subject: form.subject.clone(),
            target: form.target(),
            preset: preset.clone(),
        };
        self.submit_user(|ctx| user_preset(ctx, args).map(|p| Pending::Preset(p, preset)));
    }
    pub(super) fn reveal_user(&mut self, field: Field, i: Option<Index>) {
        let Some(form) = &self.editor.user else {
            return;
        };
        let Some(detail) = &form.detail else {
            return;
        };
        let row = i.and_then(|i| form.row(i)?.original);
        let field = match (field, row) {
            (Token, None) => UserSecretFieldDto::Token {},
            (Password, None) => UserSecretFieldDto::Password {},
            (ClientKeyData, None) => UserSecretFieldDto::ClientKeyData {},
            (ExecArguments, Some(row)) => UserSecretFieldDto::Argument { row },
            (ExecEnvironment, Some(row)) => UserSecretFieldDto::Environment { row },
            (ProviderConfig, Some(row)) => UserSecretFieldDto::Provider { row },
            _ => return,
        };
        let args = UserRevealArgs {
            subject: form.subject.clone(),
            entry: detail.entry.clone(),
            field,
        };
        self.submit_user(|ctx| user_reveal(ctx, args).map(Pending::Reveal));
    }
    pub(super) fn inspect_user(&mut self, inspection: UserInspectionDto) {
        let Some(form) = &self.editor.user else {
            return;
        };
        let Some(detail) = &form.detail else {
            return;
        };
        let source = match inspection {
            UserInspectionDto::JwtSummary { field } => Some(field),
            _ => None,
        };
        let args = UserInspectArgs {
            subject: form.subject.clone(),
            entry: detail.entry.clone(),
            inspection,
        };
        self.submit_user(|ctx| user_inspect(ctx, args).map(|p| Pending::Inspect(p, source)));
    }
    pub(super) fn inspect_token(&mut self, index: Option<Index>) {
        let Some(form) = &mut self.editor.user else {
            return;
        };
        let (input, stored) = match index {
            Some(i) => {
                let Some(r) = form.row(i) else {
                    return;
                };
                (
                    &r.value.input,
                    r.original.map(|row| UserTokenFieldDto::Provider { row }),
                )
            }
            None => {
                let Some(input) = form.input(Token) else {
                    return;
                };
                (input, Some(UserTokenFieldDto::Token {}))
            }
        };
        if input.changed {
            match Popup::local(self.texts, input.value.clone()) {
                Ok(popup) => form.popup = Some(popup),
                Err(key) => form.error = Some(self.texts.label(key).into()),
            }
        } else if let Some(field) = stored {
            self.inspect_user(UserInspectionDto::JwtSummary { field });
        }
    }
    pub(super) fn import_user(&mut self) {
        let Some(form) = &mut self.editor.user else {
            return;
        };
        let Some(field) = form.importing else {
            return;
        };
        if form.path.value.is_empty() || form.path.overflow {
            form.error = Some(self.texts.label("user-import-invalid").into());
            return;
        }
        let path = form.path.value.clone();
        let (send, recv) = mpsc::sync_channel(1);
        let spawn = std::thread::Builder::new().spawn(move || {
            let _ = send.send(credentials::read(field, &path));
        });
        if spawn.is_ok() {
            self.editor.pending = Some(editor::Pending::User(Pending::Import(recv)));
        } else {
            form.error = Some(self.texts.label("user-import-invalid").into());
        }
    }

    pub(in crate::screen::cluster) fn receive_user(&mut self, shell: &mut Shell, reply: Reply) {
        let t = self.texts;
        if let Reply::Detail(detail) = reply {
            if let Some(subject) = subject(shell)
                && self
                    .current_entry(shell, &detail.entry)
                    .is_some_and(|id| Some(id) == shell.selected_entry())
            {
                self.editor.user = Some(Box::new(UserForm::new(subject, Some(*detail))));
            } else {
                self.actions.notice = Some(t.label("cluster-invalidated").into());
            }
            return;
        }
        if let Reply::Apply(UserApplyDto::Applied { entry, .. }) = reply {
            self.editor.user = None;
            if let Some(id) = self.current_entry(shell, &entry) {
                self.open_entry(shell, id);
            } else {
                self.actions.notice = Some(t.label("cluster-invalidated").into());
            }
            return;
        }
        self.sync_editor(shell);
        let Some(form) = self.editor.user.as_mut().filter(|f| !f.stale) else {
            return;
        };
        match reply {
            Reply::Apply(UserApplyDto::Refused { field, message, .. }) => {
                form.error = Some(text::literal(&message));
                form.focus_field(field);
            }
            Reply::Apply(UserApplyDto::Review { confirmation }) => {
                let effects = confirmation
                    .effects
                    .iter()
                    .map(|e| {
                        let name = label(t, key(e.field));
                        e.row.map_or_else(
                            || name.to_owned(),
                            |i| format!("{name} #{}", u64::from(i) + 1),
                        )
                    })
                    .collect();
                self.review(effects, Decision::UserSubmit(confirmation));
            }
            Reply::Preset(preview, proposal) => {
                let mut lines = vec![t.help("user-exec-preset-review").into()];
                if let Some(yaml) = &preview.masked_yaml {
                    lines.extend(yaml.lines().map(String::from));
                }
                let mut popup = Popup::note("user-exec-preset-review", lines);
                popup.view = View::Preset(Box::new((proposal, preview)));
                form.popup = Some(popup);
            }
            Reply::Reveal(reveal) => {
                form.popup = Some(Popup::note("user-reveal", vec![reveal.value]))
            }
            Reply::Inspect(inspection, source) => match inspection {
                UserInspectionResultDto::Credentials { summary } => {
                    form.popup = Some(Popup::credential(t, summary))
                }
                UserInspectionResultDto::JwtSummary { summary } => {
                    form.popup = source.map(|field| Popup::jwt(t, Source::Stored(field), summary))
                }
                UserInspectionResultDto::JwtPayload { payload } => {
                    if let Some(popup) = &mut form.popup {
                        popup.set_payload(t, payload);
                    }
                }
            },
            Reply::Import(result) => form.import_result(t, result),
            _ => {}
        }
    }
}
