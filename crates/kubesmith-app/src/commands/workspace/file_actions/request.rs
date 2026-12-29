use super::*;

fn counter(value: &str, lang: Language) -> Result<u64, AppError> {
    super::super::parse_cursor(value)
        .map(|value| value.value())
        .filter(|value| *value != 0)
        .ok_or_else(|| invalid(lang))
}
impl FileSubjectDto {
    pub(in crate::commands::workspace) fn resolve(
        &self,
        snapshot: &WorkspaceSnapshot,
    ) -> Result<FileSubject, AppError> {
        let lang = language(snapshot);
        let id = counter(&self.id.sequence, lang)?;
        let revision = counter(&self.revision, lang)?;
        if self.id.workspace_id != snapshot.workspace_id().token() {
            return Err(stale(lang));
        }
        let doc = snapshot
            .projection
            .documents
            .iter()
            .find(|doc| doc.id.sequence() == id && doc.revision.value() == revision)
            .ok_or_else(|| stale(lang))?;
        Ok(FileSubject {
            id: doc.id,
            revision: doc.revision,
        })
    }
}

impl Session {
    fn paths(
        &self,
        handle: &str,
        purpose: &FileSelectionPurpose,
        lang: Language,
    ) -> Result<&[PathBuf], AppError> {
        self.selected
            .as_ref()
            .filter(|s| s.key == handle && &s.purpose == purpose)
            .map(|s| s.paths.as_slice())
            .ok_or_else(|| stale(lang))
    }
    fn path(
        &self,
        handle: &str,
        purpose: FileSelectionPurpose,
        lang: Language,
    ) -> Result<PathBuf, AppError> {
        self.paths(handle, &purpose, lang)?
            .first()
            .cloned()
            .ok_or_else(|| invalid(lang))
    }

    pub(super) fn request(
        &self,
        command: FileCommand,
        snapshot: &WorkspaceSnapshot,
    ) -> Result<(OwnerRequest, Intent), AppError> {
        use FileCommand::*;
        use FileSelectionPurpose as Purpose;
        let lang = language(snapshot);
        if let Some((key, id)) = &self.exit {
            let Resolve { decision, answer } = command else {
                return Err(busy(lang));
            };
            if decision != *key
                || !matches!(answer, FileAnswerDto::Cancel | FileAnswerDto::DiscardExit)
            {
                return Err(stale(lang));
            }
            return Ok((
                lifecycle(LifecycleRequest::Resolve {
                    decision: *id,
                    answer: answer.into(),
                }),
                Intent::Exit,
            ));
        }
        let doc = |subject: FileSubjectDto, action: FileAction| -> Result<OwnerRequest, AppError> {
            Ok(lifecycle(LifecycleRequest::Document {
                subject: subject.resolve(snapshot)?,
                action,
            }))
        };
        let request = match command {
            Preview { selection } => OwnerRequest::Admission(AdmissionRequest::Preview(
                self.paths(&selection, &Purpose::OpenFiles {}, lang)?
                    .to_vec(),
            )),
            Reopen { source } => {
                if source.workspace_id != snapshot.workspace_id().token() {
                    return Err(stale(lang));
                }
                let sequence = counter(&source.sequence, lang)?;
                let selected = snapshot
                    .projection
                    .sources
                    .iter()
                    .find(|s| s.id.sequence() == sequence)
                    .ok_or_else(|| stale(lang))?;
                OwnerRequest::Admission(AdmissionRequest::Reopen(selected.id))
            }
            Cancel { review } => {
                OwnerRequest::Admission(AdmissionRequest::Cancel(self.review(&review, lang)?.id))
            }
            PlanCopies {
                review,
                folder,
                names,
            } => {
                let entry = self.review(&review, lang)?;
                if entry.count != names.len() {
                    return Err(invalid(lang));
                }
                let folder = self.path(&folder, Purpose::CopyFolder { review }, lang)?;
                let names = names.into_iter().map(|name| name.map(Into::into)).collect();
                return Ok((
                    OwnerRequest::Admission(AdmissionRequest::PlanCopies {
                        review: entry.id,
                        folder,
                        names,
                    }),
                    Intent::Plan,
                ));
            }
            Original { review } => {
                commit(self.review(&review, lang)?.id, AdmissionChoice::Original)
            }
            Memory { review } => commit(self.review(&review, lang)?.id, AdmissionChoice::Memory),
            Copy { review, plan } => {
                let entry = self.review(&review, lang)?;
                let (_, id, errors) = entry
                    .plan
                    .as_ref()
                    .filter(|(key, _, _)| *key == plan)
                    .ok_or_else(|| stale(lang))?;
                return Ok((
                    commit(entry.id, AdmissionChoice::Copy(*id)),
                    Intent::Copy(entry.id, *id, *errors),
                ));
            }
            AddFolder { selection } => OwnerRequest::File(FileOperation::Folder(self.path(
                &selection,
                Purpose::AddFolder {},
                lang,
            )?)),
            New { name } => OwnerRequest::File(FileOperation::New {
                name: valid_name(name, lang)?,
            }),
            Paste { name, text } => OwnerRequest::File(FileOperation::Paste {
                name: valid_name(name, lang)?,
                text,
            }),
            Save { subject } => doc(subject, FileAction::Save)?,
            SaveAs { subject, selection } => {
                let path = self.path(
                    &selection,
                    Purpose::SaveAs {
                        subject: subject.clone(),
                    },
                    lang,
                )?;
                doc(subject, FileAction::SaveAs(path))?
            }
            Export { subject, selection } => {
                let path = self.path(
                    &selection,
                    Purpose::Export {
                        subject: subject.clone(),
                    },
                    lang,
                )?;
                doc(subject, FileAction::Export(path))?
            }
            Close { subject } => doc(subject, FileAction::Close)?,
            Compare { subject } => doc(subject, FileAction::Compare)?,
            Reload { subject } => doc(subject, FileAction::Reload)?,
            Resolve { decision, answer } => {
                let (_, stored) = self
                    .decision
                    .as_ref()
                    .filter(|(key, _)| *key == decision)
                    .ok_or_else(|| stale(lang))?;
                match stored {
                    Decision::Owner(id) => lifecycle(LifecycleRequest::Resolve {
                        decision: *id,
                        answer: answer.into(),
                    }),
                    Decision::Copies(review, plan) => match answer {
                        FileAnswerDto::Acknowledge => {
                            commit(*review, AdmissionChoice::CopyWithErrors(*plan))
                        }
                        FileAnswerDto::Cancel => {
                            OwnerRequest::Admission(AdmissionRequest::Cancel(*review))
                        }
                        _ => return Err(invalid(lang)),
                    },
                }
            }
        };
        Ok((request, Intent::Ordinary))
    }
}

fn commit(review: ReviewId, choice: AdmissionChoice) -> OwnerRequest {
    OwnerRequest::Admission(AdmissionRequest::Commit { review, choice })
}
fn lifecycle(request: LifecycleRequest) -> OwnerRequest {
    OwnerRequest::File(FileOperation::Lifecycle(request))
}
fn valid_name(name: String, lang: Language) -> Result<String, AppError> {
    if name.is_empty() || name.contains('\0') {
        return Err(invalid(lang));
    }
    Ok(name)
}
