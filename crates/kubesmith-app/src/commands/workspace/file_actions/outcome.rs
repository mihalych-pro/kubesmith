use super::super::{ClassDto, DiagnosticCountsDto, EntityCountsDto, SyntaxErrorDto};
use super::*;

impl Session {
    pub(super) fn complete(
        &mut self,
        result: Result<OwnerResponse, OwnerError>,
        intent: Intent,
        snapshot: &WorkspaceSnapshot,
    ) -> Result<FileCompletion, AppError> {
        let lang = language(snapshot);
        let error = |_: ProjectionError| {
            AppError::new(AppErrorKind::Internal, label(lang, "file-error-action"))
        };
        if matches!(
            result,
            Err(OwnerError::Admission(AdmissionError::ValidationRequired))
        ) && let Intent::Copy(review, plan, errors) = intent
        {
            let decision = self.remember(snapshot, Decision::Copies(review, plan));
            return Ok(FileCompletion::CopyValidation { decision, errors });
        }
        match result.map_err(|error| owner_error(&error, lang))? {
            OwnerResponse::Done if matches!(intent, Intent::Reset) => Ok(FileCompletion::Reset),
            OwnerResponse::FolderQueued { generation } => Ok(FileCompletion::FolderQueued {
                generation: generation.to_string(),
            }),
            OwnerResponse::Document(id) => Ok(FileCompletion::Opened { id: id.into() }),
            OwnerResponse::Lifecycle(response) => self.lifecycle(response, snapshot).map_err(error),
            OwnerResponse::Admission(response) => self.admission(response, snapshot).map_err(error),
            _ => Err(error(ProjectionError)),
        }
    }

    fn remember(&mut self, snapshot: &WorkspaceSnapshot, answer: Decision) -> String {
        let key = opaque(snapshot);
        self.decision = Some((key.clone(), answer));
        key
    }

    fn admission(
        &mut self,
        response: AdmissionResponse,
        snapshot: &WorkspaceSnapshot,
    ) -> ProjectionResult<FileCompletion> {
        let lang = language(snapshot);
        Ok(match response {
            AdmissionResponse::Preview(preview) => {
                let review = opaque(snapshot);
                let files = preview
                    .files
                    .into_iter()
                    .map(preview_item)
                    .collect::<ProjectionResult<Vec<_>>>()?;
                let folder = preview.default_folder.map(|path| {
                    self.register(
                        snapshot,
                        FileSelectionPurpose::CopyFolder {
                            review: review.clone(),
                        },
                        vec![path],
                    )
                });
                self.review = Some(Review {
                    key: review.clone(),
                    id: preview.id,
                    count: files.len(),
                    plan: None,
                });
                FileCompletion::Preview {
                    review,
                    files,
                    folder,
                }
            }
            AdmissionResponse::Copies(copies) => {
                let entry = self.review.as_mut().ok_or(ProjectionError)?;
                let plan = opaque(snapshot);
                let mut errors = 0usize;
                let mut destinations = Vec::new();
                for result in copies.destinations {
                    destinations.push(match result {
                        Ok(suggestion) => {
                            errors = errors
                                .checked_add(suggestion.errors)
                                .ok_or(ProjectionError)?;
                            CopySuggestionDto::Destination {
                                path: display(&suggestion.path),
                                renamed: suggestion.renamed,
                                errors: safe_integer(suggestion.errors)?,
                            }
                        }
                        Err(error) => {
                            let key = admission_key(&error);
                            CopySuggestionDto::Failed {
                                key: key.into(),
                                message: label(lang, key),
                            }
                        }
                    });
                }
                entry.plan = Some((plan.clone(), copies.id, safe_integer(errors)?));
                FileCompletion::Copies { plan, destinations }
            }
            AdmissionResponse::Committed(results) => FileCompletion::Committed {
                items: results
                    .into_iter()
                    .map(|result| match result {
                        Ok(id) => FileItemDto::Opened { id: id.into() },
                        Err(error) => {
                            let key = admission_key(&error);
                            FileItemDto::Failed {
                                key: key.into(),
                                message: label(lang, key),
                            }
                        }
                    })
                    .collect(),
            },
            AdmissionResponse::Cancelled => FileCompletion::Cancelled,
        })
    }

    fn lifecycle(
        &mut self,
        response: LifecycleResponse,
        snapshot: &WorkspaceSnapshot,
    ) -> ProjectionResult<FileCompletion> {
        use LifecycleResponse::*;
        Ok(match response {
            Validation {
                decision,
                subject,
                path,
                errors,
                export,
            } => FileCompletion::Validation {
                decision: self.remember(snapshot, Decision::Owner(decision)),
                subject: subject.into(),
                path: display(&path),
                errors: safe_integer(errors)?,
                export,
            },
            Comparison {
                decision,
                subject,
                path,
                status,
                current,
                inspected,
                syntax_error,
            } => FileCompletion::Comparison {
                decision: self.remember(snapshot, Decision::Owner(decision)),
                subject: subject.into(),
                path: display(&path),
                status: status.into(),
                current: DiagnosticCountsDto::project(current)?,
                inspected: inspected.map(DiagnosticCountsDto::project).transpose()?,
                syntax: syntax_error,
            },
            Discard {
                decision,
                subject,
                reload,
            } => FileCompletion::Discard {
                decision: self.remember(snapshot, Decision::Owner(decision)),
                subject: subject.into(),
                reload,
            },
            ExitReview {
                decision,
                protected,
            } => {
                let key = opaque(snapshot);
                self.exit = Some((key.clone(), decision));
                FileCompletion::ExitReview {
                    decision: key,
                    protected: protected.into_iter().map(Into::into).collect(),
                }
            }
            Saved(outcome) => FileCompletion::Saved {
                revision: outcome.revision.value().to_string(),
            },
            Exported { subject, path } => FileCompletion::Exported {
                subject: subject.into(),
                path: display(&path),
            },
            Reloaded(revision) => FileCompletion::Reloaded {
                revision: revision.value().to_string(),
            },
            Closed => FileCompletion::Closed,
            Cancelled => FileCompletion::Cancelled,
            ExitGranted => {
                self.granted = true;
                FileCompletion::ExitGranted
            }
        })
    }
}

fn preview_item(file: FilePreview) -> ProjectionResult<FilePreviewDto> {
    Ok(FilePreviewDto {
        path: display(&file.path),
        name: file
            .path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned(),
        class: ClassDto::project(&file.class)?,
        counts: file.counts.map(EntityCountsDto::project).transpose()?,
        diagnostics: file
            .diagnostics
            .map(DiagnosticCountsDto::project)
            .transpose()?,
        syntax_error: file
            .syntax_error
            .as_ref()
            .map(SyntaxErrorDto::project)
            .transpose()?,
    })
}
