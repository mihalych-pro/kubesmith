//! Selected-document YAML and problem state for the terminal shell.

use super::{Action, Tab, actions};
use crate::shell::Shell;
use crossterm::event::KeyCode;
use kubesmith_app::AppError;
use kubesmith_app::commands::{
    FileSubjectDto, ProblemDto, YamlAppliedDto, YamlEditorContext, YamlHistoryDto, YamlPending,
    YamlProblemsDto, YamlQuickFixArgs, YamlReplacementArgs, YamlReviewDto, YamlSubjectArgs,
    YamlViewDto, yaml_apply, yaml_problems, yaml_quick_fix, yaml_redo, yaml_review, yaml_undo,
    yaml_view,
};
use kubesmith_app::workspace::WorkspaceCache;

#[derive(Default)]
pub(crate) struct State {
    pub(super) subject: Option<FileSubjectDto>,
    view_subject: Option<FileSubjectDto>,
    pub(super) problems_subject: Option<FileSubjectDto>,
    pub(super) text: Option<String>,
    pub(super) syntax_line: Option<usize>,
    pub(super) syntax_column: Option<usize>,
    pub(super) syntax_message: Option<String>,
    pub(super) problems: Vec<ProblemDto>,
    pub(super) draft: Option<String>,
    pub(super) review: Option<YamlReviewDto>,
    pub(super) selected_problem: usize,
    pub(super) pending: Option<Pending>,
    pub(super) error: Option<String>,
}

pub(super) enum Pending {
    View(YamlPending<YamlViewDto>),
    Problems(YamlPending<YamlProblemsDto>),
    Review(YamlPending<YamlReviewDto>),
    Apply(YamlPending<YamlAppliedDto>),
    QuickFix(YamlPending<YamlAppliedDto>),
    Undo(YamlPending<YamlHistoryDto>),
    Redo(YamlPending<YamlHistoryDto>),
}

enum Reply {
    View(YamlViewDto),
    Problems(YamlProblemsDto),
    Review(YamlReviewDto),
    Applied(YamlAppliedDto),
    History(YamlHistoryDto),
}

impl std::fmt::Debug for State {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("YamlState(<masked>)")
    }
}

impl std::fmt::Debug for Pending {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        out.write_str("YamlPending(<masked>)")
    }
}

impl Pending {
    fn poll(&mut self) -> Result<Option<Reply>, AppError> {
        Ok(match self {
            Self::View(p) => p.poll()?.map(Reply::View),
            Self::Problems(p) => p.poll()?.map(Reply::Problems),
            Self::Review(p) => p.poll()?.map(Reply::Review),
            Self::Apply(p) | Self::QuickFix(p) => p.poll()?.map(Reply::Applied),
            Self::Undo(p) | Self::Redo(p) => p.poll()?.map(Reply::History),
        })
    }
}

impl State {
    pub(super) fn reset(&mut self) {
        *self = Self::default();
    }

    pub(super) fn sync(&mut self, shell: &Shell) {
        let subject = super::cluster::subject(shell);
        if self.subject != subject {
            self.reset();
            self.subject = subject;
        }
    }

    fn context(actions: &actions::Actions) -> Result<YamlEditorContext, AppError> {
        actions.context().map(YamlEditorContext::local)
    }

    fn submit_view(
        &mut self,
        actions: &actions::Actions,
        subject: FileSubjectDto,
    ) -> Result<(), AppError> {
        let context = Self::context(actions)?;
        self.pending = Some(Pending::View(yaml_view(
            &context,
            YamlSubjectArgs { subject },
        )?));
        Ok(())
    }

    fn submit_problems(
        &mut self,
        actions: &actions::Actions,
        subject: FileSubjectDto,
    ) -> Result<(), AppError> {
        let context = Self::context(actions)?;
        self.pending = Some(Pending::Problems(yaml_problems(
            &context,
            YamlSubjectArgs { subject },
        )?));
        Ok(())
    }

    pub(super) fn ensure(&mut self, actions: &actions::Actions, tab: Tab, _shell: &Shell) -> bool {
        if self.pending.is_some() || !matches!(tab, Tab::Yaml | Tab::Problems) {
            return false;
        }
        let Some(subject) = self.subject.clone() else {
            return false;
        };
        let need = match tab {
            Tab::Yaml => self.view_subject.as_ref() != Some(&subject),
            Tab::Problems => self.problems_subject.as_ref() != Some(&subject),
            _ => false,
        };
        if !need {
            return false;
        }
        let result = if tab == Tab::Yaml {
            self.submit_view(actions, subject)
        } else {
            self.submit_problems(actions, subject)
        };
        if let Err(error) = result {
            self.error = Some(error.message().to_owned());
            return true;
        }
        false
    }

    pub(super) fn poll(&mut self, shell: &mut Shell, cache: &WorkspaceCache) -> bool {
        let Some(mut pending) = self.pending.take() else {
            return false;
        };
        let result = match pending.poll() {
            Ok(None) => {
                self.pending = Some(pending);
                return false;
            }
            Ok(Some(reply)) => Ok(reply),
            Err(error) => Err(error),
        };
        match result {
            Ok(Reply::View(view)) => {
                if self.subject.as_ref() == Some(&view.subject) {
                    self.view_subject = Some(view.subject.clone());
                    self.text = Some(view.text);
                    self.syntax_line = view.syntax_line;
                    self.syntax_column = view.syntax_column;
                    self.syntax_message = view.syntax_message;
                    self.error = None;
                }
            }
            Ok(Reply::Problems(problems)) => {
                if self.subject.as_ref() == Some(&problems.subject) {
                    self.problems_subject = Some(problems.subject.clone());
                    self.problems = problems.problems;
                    self.error = None;
                }
            }
            Ok(Reply::Review(review)) => {
                if self.subject.as_ref() == Some(&review.subject) {
                    self.review = Some(review);
                    self.error = None;
                }
            }
            Ok(Reply::Applied(applied)) => {
                let _ = applied;
                self.review = None;
                self.draft = None;
                shell.retry(cache);
                self.text = None;
                self.problems.clear();
            }
            Ok(Reply::History(history)) => {
                if self.subject.as_ref() == Some(&history.subject) {
                    self.review = None;
                    self.draft = None;
                    self.text = None;
                    self.problems.clear();
                    shell.retry(cache);
                }
            }
            Err(error) => self.error = Some(error.message().to_owned()),
        }
        true
    }

    pub(super) fn paste(&mut self, value: &str) -> Action {
        if value.is_empty() {
            return Action::None;
        }
        self.draft = Some(value.to_owned());
        self.review = None;
        self.error = None;
        Action::Redraw
    }

    pub(super) fn key(
        &mut self,
        actions: &actions::Actions,
        tab: Tab,
        _shell: &Shell,
        key: KeyCode,
    ) -> Option<Action> {
        if !matches!(tab, Tab::Yaml | Tab::Problems) || self.pending.is_some() {
            return None;
        }
        let subject = self.subject.clone()?;
        let context = || Self::context(actions);
        match key {
            KeyCode::Esc => {
                self.draft = None;
                self.review = None;
                self.error = None;
                Some(Action::Redraw)
            }
            KeyCode::F(4) if self.draft.is_some() => {
                if let Some(review) = self.review.clone() {
                    if review.error_count > 0 {
                        return Some(Action::Redraw);
                    }
                    let result = context().and_then(|ctx| {
                        yaml_apply(
                            &ctx,
                            YamlReplacementArgs {
                                subject,
                                text: self.draft.clone().unwrap_or_default(),
                                review_digest: Some(review.digest),
                            },
                        )
                        .map(Pending::Apply)
                    });
                    return Some(self.start(result));
                }
                let result = context().and_then(|ctx| {
                    yaml_review(
                        &ctx,
                        YamlReplacementArgs {
                            subject,
                            text: self.draft.clone().unwrap_or_default(),
                            review_digest: None,
                        },
                    )
                    .map(Pending::Review)
                });
                Some(self.start(result))
            }
            KeyCode::F(3) => {
                let Some(problem) = self.problems.get(self.selected_problem) else {
                    return Some(Action::None);
                };
                let Some(cluster) = problem
                    .field
                    .strip_prefix("clusters[")
                    .and_then(|value| value.split(']').next())
                    .and_then(|value| value.parse().ok())
                else {
                    return Some(Action::Redraw);
                };
                let result = context().and_then(|ctx| {
                    yaml_quick_fix(
                        &ctx,
                        YamlQuickFixArgs {
                            subject,
                            cluster,
                            fix: problem.code.clone(),
                        },
                    )
                    .map(Pending::QuickFix)
                });
                Some(self.start(result))
            }
            KeyCode::F(5) => Some(
                context()
                    .and_then(|ctx| yaml_undo(&ctx, YamlSubjectArgs { subject }).map(Pending::Undo))
                    .map(|pending| self.start(Ok(pending)))
                    .unwrap_or_else(|error| self.start(Err(error))),
            ),
            KeyCode::F(6) => Some(
                context()
                    .and_then(|ctx| yaml_redo(&ctx, YamlSubjectArgs { subject }).map(Pending::Redo))
                    .map(|pending| self.start(Ok(pending)))
                    .unwrap_or_else(|error| self.start(Err(error))),
            ),
            KeyCode::Up if !self.problems.is_empty() => {
                self.selected_problem = self.selected_problem.saturating_sub(1);
                Some(Action::Redraw)
            }
            KeyCode::Down if !self.problems.is_empty() => {
                self.selected_problem = (self.selected_problem + 1).min(self.problems.len() - 1);
                Some(Action::Redraw)
            }
            _ => None,
        }
    }

    fn start(&mut self, result: Result<Pending, AppError>) -> Action {
        match result {
            Ok(pending) => {
                self.pending = Some(pending);
                self.error = None;
            }
            Err(error) => self.error = Some(error.message().to_owned()),
        }
        Action::Redraw
    }
}
