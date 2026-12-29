use super::*;
use kubesmith_core::i18n;

fn find_document<'a>(
    shell: &'a Shell,
    id: &DocumentIdDto,
) -> Option<&'a kubesmith_app::workspace::DocumentSummary> {
    shell
        .snapshot()?
        .projection
        .documents
        .iter()
        .find(|doc| DocumentIdDto::from(doc.id) == *id)
}

fn select(shell: &mut Shell, id: &DocumentIdDto) {
    if let Some(doc) = find_document(shell, id) {
        shell.select_result(RowId::Document(doc.id));
    }
}

fn describe(t: Texts, file: &FilePreviewDto) -> String {
    let key = match file.class {
        ClassDto::Kubeconfig if file.diagnostics.as_ref().is_some_and(|d| d.errors == 0) => {
            "file-review-valid"
        }
        ClassDto::Kubeconfig => "file-review-yaml",
        ClassDto::Empty => "file-empty",
        ClassDto::YamlError { .. } => "file-invalid-yaml",
        ClassDto::TooLarge => "reason-too-large",
        ClassDto::Unreadable { reason } => match reason {
            ReadProblemDto::NotFound => "reason-not-found",
            ReadProblemDto::PermissionDenied => "reason-permission-denied",
            ReadProblemDto::NotAFile => "reason-not-file",
            ReadProblemDto::Io => "file-unreadable",
        },
        ClassDto::NotKubeconfig {
            reason: NotKubeconfigReasonDto::NotUtf8,
        } => "reason-not-utf8",
        ClassDto::NotKubeconfig { .. } => "file-not-kubeconfig",
    };
    let mut parts = vec![t.label(key).to_owned()];
    if let Some(SyntaxErrorDto::Syntax { line, column, .. }) = file.syntax_error {
        parts.push(i18n::interpolate(
            t.label("file-review-syntax"),
            &[("line", &line.to_string()), ("column", &column.to_string())],
        ));
    }
    if let Some(counts) = &file.counts {
        parts.extend([
            t.count("count-servers", counts.clusters),
            t.count("count-users", counts.users),
            t.count("count-contexts", counts.contexts),
        ]);
    }
    if let Some(diagnostics) = &file.diagnostics {
        parts.push(diagnose(t, diagnostics));
    }
    parts.join(" · ")
}

fn diagnose(t: Texts, d: &DiagnosticCountsDto) -> String {
    format!(
        "{} · {}",
        t.count("count-errors", Some(d.errors)),
        t.count("count-warnings", Some(d.warnings))
    )
}

impl Actions {
    fn preview(
        &mut self,
        shell: &Shell,
        review: String,
        files: Vec<FilePreviewDto>,
        folder: Option<FileSelectionDto>,
    ) {
        let t = self.texts;
        let mut p = Prompt::new(match files.as_slice() {
            [file] => t.named("file-review-title", "name", &literal(&file.name)),
            _ => t.label("file-review-batch").into(),
        });
        for f in &files {
            p.details.push(literal(&f.path));
            p.details.push(describe(t, f));
        }
        p.details.push(t.label("file-storage-question").into());
        p.button(
            "file-storage-original",
            Press::Command(FileCommand::Original {
                review: review.clone(),
            }),
        );
        p.button(
            "file-storage-memory",
            Press::Command(FileCommand::Memory {
                review: review.clone(),
            }),
        );
        if Self::read_only(shell) {
            p.details.push(t.help("file-storage-read-only").into());
        } else {
            p.button("file-storage-copy", Press::Plan);
        }
        p.cancel();
        self.batch = Some(Batch {
            review,
            names: vec![None; files.len()],
            files,
            folder,
        });
        self.prompt = Some(p);
    }

    pub(super) fn start_copies(&mut self, shell: &Shell) -> Result<(), AppError> {
        let ctx = self.context()?;
        let batch = self.batch.as_ref().ok_or_else(|| file_invalid_input(ctx))?;
        if let Some(folder) = &batch.folder {
            self.submit(
                FileCommand::PlanCopies {
                    review: batch.review.clone(),
                    folder: folder.handle.clone(),
                    names: batch.names.clone(),
                },
                shell,
            )
        } else {
            self.copies(String::new(), vec![]);
            Ok(())
        }
    }

    fn copies(&mut self, plan: String, destinations: Vec<CopySuggestionDto>) {
        let Some(batch) = &self.batch else {
            return;
        };
        let t = self.texts;
        let mut p = Prompt::new(t.label("file-storage-copy"));
        let folder = batch
            .folder
            .as_ref()
            .and_then(|f| f.paths.first())
            .cloned()
            .unwrap_or_default();
        p.field("file-storage-folder", folder);
        let mut possible = false;
        for (index, file) in batch.files.iter().enumerate() {
            // The suggested label is display-only until the user edits it.
            let name = match destinations.get(index) {
                Some(CopySuggestionDto::Destination { path, .. }) => std::path::Path::new(path)
                    .file_name()
                    .and_then(|name| name.to_str())
                    .unwrap_or(&file.name)
                    .to_owned(),
                _ => batch.names[index]
                    .clone()
                    .unwrap_or_else(|| file.name.clone()),
            };
            p.field("file-storage-name", name);
            match destinations.get(index) {
                Some(CopySuggestionDto::Destination {
                    path,
                    renamed,
                    errors,
                }) => {
                    possible = true;
                    p.details
                        .push(format!("{} → {}", literal(&file.name), literal(path)));
                    if *renamed {
                        p.details.push(format!(
                            "⚠ {} · {}",
                            t.label("file-storage-collision"),
                            t.help("file-storage-collision")
                        ));
                    }
                    if *errors > 0 {
                        p.details.push(t.count("count-errors", Some(*errors)));
                    }
                }
                Some(CopySuggestionDto::Failed { message, .. }) => {
                    p.details
                        .push(format!("{} · {}", literal(&file.path), literal(message)))
                }
                None => {}
            }
        }
        if cfg!(unix) {
            p.details.push(t.label("file-storage-permissions").into());
        }
        p.button("file-action-preview", Press::Copy(String::new()));
        if possible {
            p.button("file-action-copy", Press::Copy(plan));
        }
        p.cancel();
        self.prompt = Some(p);
    }

    pub(super) fn finish_copies(
        &mut self,
        plan: String,
        fields: Vec<Field>,
        shell: &Shell,
    ) -> Result<(), AppError> {
        let ctx = self.context()?.clone();
        let batch = self
            .batch
            .as_mut()
            .ok_or_else(|| file_invalid_input(&ctx))?;
        let mut fields = fields.into_iter();
        let folder = fields.next().ok_or_else(|| file_invalid_input(&ctx))?;
        let mut edited = folder.changed;
        if edited || batch.folder.is_none() {
            batch.folder = Some(ctx.select(
                Purpose::CopyFolder {
                    review: batch.review.clone(),
                },
                vec![folder.value.into()],
            )?);
        }
        for (name, field) in batch.names.iter_mut().zip(fields) {
            if field.changed {
                edited = true;
                *name = Some(field.value);
            }
        }
        if edited || plan.is_empty() {
            self.start_copies(shell)
        } else {
            let review = batch.review.clone();
            self.submit(FileCommand::Copy { review, plan }, shell)
        }
    }

    fn committed(&mut self, shell: &mut Shell, items: Vec<FileItemDto>, follow: bool) -> bool {
        let t = self.texts;
        let mut p = Prompt::new(t.label("file-result-batch"));
        let mut first = None;
        let mut success = true;
        for (index, item) in items.into_iter().enumerate() {
            let input = self
                .batch
                .as_ref()
                .and_then(|b| b.files.get(index))
                .map(|f| literal(&f.path))
                .unwrap_or_default();
            let status = match item {
                FileItemDto::Failed { message, .. } => {
                    success = false;
                    literal(&message)
                }
                FileItemDto::Opened { id } => {
                    let target = find_document(shell, &id)
                        .and_then(|d| d.target.as_ref())
                        .map(|path| format!(" → {}", literal(&path.to_string_lossy())))
                        .unwrap_or_default();
                    first.get_or_insert(id);
                    format!("{}{target}", t.label("file-result-opened"))
                }
            };
            p.details.push(format!("{input} · {status}"));
        }
        self.batch = None;
        if let Some(id) = first
            && follow
        {
            select(shell, &id);
        }
        p.button("action-close", Press::Dismiss);
        self.prompt = Some(p);
        success
    }

    pub(super) fn complete(
        &mut self,
        result: FileCompletion,
        shell: &mut Shell,
        follow: bool,
    ) -> bool {
        use FileAnswerDto as Answer;
        use FileCompletion::*;
        let t = self.texts;
        match result {
            Pending | Reset => {}
            Preview {
                review,
                files,
                folder,
            } => self.preview(shell, review, files, folder),
            Copies { plan, destinations } => self.copies(plan, destinations),
            Committed { items } => return self.committed(shell, items, follow),
            Opened { id } => {
                if follow {
                    select(shell, &id);
                }
                self.notice = Some(t.label("file-result-opened").into());
                return true;
            }
            FolderQueued { generation } => {
                self.generation = generation.parse().ok();
            }
            CopyValidation { decision, errors } => {
                let mut p = decision_prompt(t, "file-confirm-validation", &decision);
                p.details.push(t.count("count-errors", Some(errors)));
                p.button(
                    "file-action-continue",
                    resolve(&decision, Answer::Acknowledge),
                );
                self.prompt = Some(p);
            }
            Validation {
                decision,
                path,
                export,
                errors,
                ..
            } => {
                let mut p = decision_prompt(t, "file-confirm-validation", &decision);
                p.details.push(format!(
                    "{} · {}",
                    t.label(if export {
                        "file-action-export"
                    } else {
                        "file-action-save"
                    }),
                    literal(&path)
                ));
                p.details.push(t.count("count-errors", Some(errors)));
                p.button(
                    "file-action-continue",
                    resolve(&decision, Answer::Acknowledge),
                );
                self.prompt = Some(p);
            }
            Comparison {
                decision,
                subject,
                path,
                status,
                current,
                inspected,
                syntax,
            } => {
                let (message, question, key, answer) = match status {
                    FileComparisonDto::Equal => (
                        "file-review-equal",
                        "file-confirm-replace",
                        "file-action-replace",
                        Answer::Replace,
                    ),
                    FileComparisonDto::Different => (
                        "file-review-different",
                        "file-confirm-replace",
                        "file-action-replace",
                        Answer::Replace,
                    ),
                    FileComparisonDto::Missing => (
                        "file-review-missing",
                        "file-confirm-recreate",
                        "file-action-recreate",
                        Answer::Recreate,
                    ),
                };
                let mut p = decision_prompt(t, message, &decision);
                p.details.push(literal(&path));
                p.details.push(format!(
                    "{} · {}",
                    t.label("file-review-document"),
                    diagnose(t, &current)
                ));
                if syntax {
                    p.details.push(t.label("file-invalid-yaml").into());
                }
                if let Some(d) = inspected {
                    p.details.push(format!(
                        "{} · {}",
                        t.label("file-review-disk"),
                        diagnose(t, &d)
                    ));
                }
                if !Self::read_only(shell) {
                    p.details.push(t.label(question).into());
                    p.button(key, resolve(&decision, answer));
                    p.button(
                        "file-action-save-as",
                        Press::Destination {
                            subject: subject.clone(),
                            export: false,
                            previous: Some(decision.clone()),
                        },
                    );
                }
                if find_document(shell, &subject.id).is_some_and(|d| d.target.is_some()) {
                    p.button(
                        "file-action-reload",
                        Press::Command(FileCommand::Reload { subject }),
                    );
                }
                self.prompt = Some(p);
            }
            Discard {
                decision,
                subject,
                reload,
            } => {
                let key = if reload {
                    "file-confirm-reload"
                } else {
                    "file-confirm-close"
                };
                let mut p = decision_prompt(t, key, &decision);
                add_identity(&mut p, shell, &subject);
                p.button("file-action-discard", resolve(&decision, Answer::Discard));
                self.prompt = Some(p);
            }
            ExitReview {
                decision,
                protected,
            } => {
                self.exit_pending = true;
                let mut p = decision_prompt(t, "file-confirm-exit", &decision);
                p.details
                    .push(t.count("file-confirm-count", Some(protected.len())));
                for subject in protected {
                    add_identity(&mut p, shell, &subject);
                }
                p.button(
                    "file-action-discard-exit",
                    resolve(&decision, Answer::DiscardExit),
                );
                self.prompt = Some(p);
            }
            Saved { .. } => {
                let label = t.label("file-result-saved");
                let path = self
                    .writing
                    .take()
                    .and_then(|id| find_document(shell, &id))
                    .and_then(|doc| doc.target.as_ref());
                self.notice = Some(path.map_or_else(
                    || label.to_owned(),
                    |path| format!("{label} · {}", literal(&path.to_string_lossy())),
                ));
                return true;
            }
            Exported { subject, path } => {
                let mut p = Prompt::new(t.label("file-result-exported"));
                add_identity(&mut p, shell, &subject);
                p.details.push(format!(
                    "{} · {}",
                    t.label("file-action-export"),
                    literal(&path)
                ));
                p.details.push(t.help("file-action-export").into());
                p.button("action-close", Press::Dismiss);
                self.prompt = Some(p);
                return true;
            }
            Reloaded { .. } | Closed => {
                self.notice = Some(
                    t.label(if matches!(result, Closed) {
                        "file-result-closed"
                    } else {
                        "file-result-reloaded"
                    })
                    .into(),
                );
                return true;
            }
            Cancelled => {
                self.prompt = self.underneath.take();
                if self.prompt.is_none() {
                    self.batch = None;
                }
            }
            ExitGranted => {
                if self
                    .context
                    .as_ref()
                    .is_some_and(FileActionContext::take_exit_grant)
                {
                    shell.stop();
                }
            }
        }
        false
    }
}

fn resolve(decision: &str, answer: FileAnswerDto) -> Press {
    Press::Command(FileCommand::Resolve {
        decision: decision.to_owned(),
        answer,
    })
}

fn decision_prompt(t: Texts, key: &str, decision: &str) -> Prompt {
    let mut p = Prompt::new(t.label(key));
    p.details.push(t.help(key).into());
    p.button(
        "file-action-cancel",
        resolve(decision, FileAnswerDto::Cancel),
    );
    p
}

fn add_identity(p: &mut Prompt, shell: &Shell, subject: &FileSubjectDto) {
    if let Some(doc) = find_document(shell, &subject.id) {
        p.details.push(
            doc.target
                .as_ref()
                .map(|path| literal(&path.to_string_lossy()))
                .unwrap_or_else(|| literal(&doc.display_name)),
        );
    }
}
