//! Check user form requests against live documents on the owner.

use super::*;
use kubesmith_core::{
    exec_presets::{PresetId, PresetInput},
    inspect::user_credentials::{CredentialInspection, JwtPayload, JwtSummary},
    model::{EntryKind, Secret},
    settings::{Key, Origin, ProblemPlace},
    user_editor::{
        self as editor, Change, Detail, Draft, Effect, Field, Policy, Problem, Reason, Target,
    },
};
use std::collections::{HashMap, VecDeque};
use std::fmt;

mod inspection;
mod presets;

const MAX_REVIEWS: usize = 4;
const REVIEW_SECONDS: i64 = 300;

pub struct UserRequest {
    pub subject: FileSubject,
    pub mode: WorkspaceMode,
    pub operation: UserOperation,
}

pub enum UserOperation {
    Detail(usize),
    Apply {
        target: Target,
        draft: Box<DraftInput>,
        confirmation: Option<UserConfirmation>,
    },
    Inspect(usize, Inspection),
    Reveal(usize, SecretField),
    Preset(Target, PresetSelection),
}

#[derive(Clone, Copy)]
pub enum Inspection {
    JwtSummary(SecretField),
    JwtPayload(SecretField),
    Credentials,
}

#[derive(Clone, Copy)]
pub enum SecretField {
    Token,
    Password,
    ClientKeyData,
    Provider(usize),
    Argument(usize),
    Environment(usize),
}

#[derive(Clone, PartialEq, Eq)]
pub struct PresetSelection {
    pub id: PresetId,
    pub parameters: Vec<PresetInput>,
}

#[derive(Clone, PartialEq, Eq)]
pub enum CredentialInput {
    Pem(Secret),
    Base64(Secret),
}

#[derive(Clone, PartialEq, Eq)]
pub struct DraftInput {
    pub draft: Draft,
    pub certificate: Change<CredentialInput>,
    pub key: Change<CredentialInput>,
    pub preset: Option<PresetSelection>,
}

pub struct UserConfirmation {
    pub ticket: String,
    pub effects: Vec<Effect>,
}

pub enum UserResponse {
    Detail {
        entry: EntryId,
        detail: Box<Detail>,
        environment_patterns_invalid: bool,
    },
    Applied {
        entry: EntryId,
        changed: bool,
    },
    Review {
        ticket: String,
        effects: Vec<Effect>,
    },
    Refused {
        problem: Problem,
        message: &'static str,
    },
    JwtSummary(Box<JwtSummary>),
    JwtPayload(Box<JwtPayload>),
    Credentials(Box<CredentialInspection>),
    Revealed(Secret),
    Preset {
        detail: Option<Box<Detail>>,
        replaces_exec: bool,
    },
}

impl fmt::Debug for UserResponse {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("UserResponse(<masked>)")
    }
}

impl fmt::Debug for UserRequest {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("UserRequest(<masked>)")
    }
}

#[derive(Default)]
pub(super) struct UserEdits {
    reviews: VecDeque<Review>,
    modes: HashMap<DocumentId, (DocumentRevision, Vec<usize>)>,
}

struct Review {
    ticket: String,
    created: UnixTime,
    subject: FileSubject,
    target: Target,
    draft: Box<DraftInput>,
    effects: Vec<Effect>,
}

impl UserEdits {
    pub(super) fn forget(&mut self, id: DocumentId) {
        self.reviews.retain(|review| review.subject.id != id);
        self.modes.remove(&id);
    }

    pub(super) fn reviewed(&self, subject: FileSubject) -> &[usize] {
        self.modes
            .get(&subject.id)
            .filter(|(revision, _)| *revision == subject.revision)
            .map_or(&[], |(_, rows)| rows.as_slice())
    }

    fn take(&mut self, ticket: &str) -> Result<Review, OwnerError> {
        self.reviews
            .iter()
            .position(|review| review.ticket == ticket)
            .and_then(|index| self.reviews.remove(index))
            .ok_or(OwnerError::InvalidUser("user-unavailable"))
    }

    fn insert(&mut self, review: Review) {
        if self.reviews.len() == MAX_REVIEWS {
            self.reviews.pop_front();
        }
        self.reviews.push_back(review);
    }
}

fn entry(subject: FileSubject, index: usize) -> EntryId {
    EntryId {
        workspace: subject.id.workspace(),
        document: subject.id,
        revision: subject.revision,
        kind: EntryKind::User,
        index,
    }
}

fn refused(field: Field, reason: Reason, message: &'static str) -> UserResponse {
    UserResponse::Refused {
        problem: Problem { field, reason },
        message,
    }
}

fn problem_message(problem: Problem) -> &'static str {
    match problem.reason {
        Reason::Unavailable => "user-unavailable",
        Reason::Required => "user-field-required",
        Reason::Duplicate => "user-field-duplicate",
        Reason::Conflict
            if matches!(problem.field, Field::ExecArguments | Field::ExecEnvironment) =>
        {
            "user-exec-keep-protected"
        }
        Reason::Conflict => "user-credential-conflict",
        Reason::TooLarge => "user-import-limit",
        Reason::Invalid => "user-failed",
    }
}

impl Workspace {
    pub(super) fn user(
        &mut self,
        request: UserRequest,
        now: UnixTime,
    ) -> Result<UserResponse, OwnerError> {
        let UserRequest {
            subject,
            mode,
            operation,
        } = request;
        if self.mode != mode {
            return Err(OwnerError::InvalidUser("user-unavailable"));
        }
        self.user_edits
            .reviews
            .retain(|review| (0..REVIEW_SECONDS).contains(&now.seconds_from(review.created)));
        if let UserOperation::Apply {
            target,
            draft,
            confirmation,
        } = operation
        {
            return self.apply_user(subject, target, draft, confirmation, now);
        }
        let model = self.editable_model(subject)?;
        let patterns = self.disclosure_patterns().ok();
        let env = self.settings.secret_env_patterns();
        let matches_env = |name: &str| env.value.is_secret(name);
        let reviewed = self.user_edits.reviewed(subject);
        let browser = mode == WorkspaceMode::Browser;
        let detail = |index| {
            editor::detail(
                model,
                index,
                now,
                browser,
                &Policy {
                    argument_patterns: patterns.as_ref(),
                    environment_secret: Some(&matches_env),
                    reviewed_modes: reviewed.contains(&index),
                },
            )
            .map_err(|_| OwnerError::InvalidUser("user-unavailable"))
        };
        match operation {
            UserOperation::Detail(index) => {
                Ok(UserResponse::Detail {
                    entry: entry(subject, index),
                    detail: Box::new(detail(index)?),
                    environment_patterns_invalid: env.origin == Origin::BuiltIn
                        && self.settings.problems().iter().any(|problem| {
                            problem.place == ProblemPlace::Key(Key::SecretEnvPatterns)
                        }),
                })
            }
            UserOperation::Reveal(index, field) => {
                let detail = detail(index)?;
                inspection::reveal(model, &detail, field, patterns.as_ref(), reviewed)
                    .map(UserResponse::Revealed)
            }
            UserOperation::Inspect(index, inspect) => {
                inspection::inspect(model, &detail(index)?, inspect, now)
            }
            UserOperation::Preset(target, preset) => {
                let replaces_exec = match target {
                    Target::New => false,
                    Target::Existing(index) => detail(index)?.has_exec,
                };
                let policy = Policy {
                    argument_patterns: patterns.as_ref(),
                    environment_secret: Some(&matches_env),
                    reviewed_modes: true,
                };
                presets::preview(&preset, now, browser, &policy, replaces_exec)
            }
            UserOperation::Apply { .. } => Err(OwnerError::InvalidUser("user-failed")),
        }
    }

    fn apply_user(
        &mut self,
        subject: FileSubject,
        target: Target,
        input: Box<DraftInput>,
        confirmation: Option<UserConfirmation>,
        now: UnixTime,
    ) -> Result<UserResponse, OwnerError> {
        let reviewed = if let Some(answer) = confirmation {
            let review = self.user_edits.take(&answer.ticket)?;
            if review.subject != subject
                || review.target != target
                || review.draft != input
                || review.effects != answer.effects
            {
                return Err(OwnerError::InvalidUser("user-unavailable"));
            }
            Some(review.effects)
        } else {
            None
        };
        let model = self.editable_model(subject)?;
        let patterns = self.disclosure_patterns().ok();
        let env = self.settings.secret_env_patterns();
        let matches_env = |name: &str| env.value.is_secret(name);
        let browser = self.mode == WorkspaceMode::Browser;
        let mut trusted = self.user_edits.reviewed(subject).to_vec();
        let policy = Policy {
            argument_patterns: patterns.as_ref(),
            environment_secret: Some(&matches_env),
            reviewed_modes: matches!(target, Target::Existing(index) if trusted.contains(&index)),
        };
        let existing = match target {
            Target::New => None,
            Target::Existing(index) => Some(
                editor::detail(model, index, now, browser, &policy)
                    .map_err(|_| OwnerError::InvalidUser("user-unavailable"))?,
            ),
        };
        let mut draft = input.draft.clone();
        let replaced_exec = match &input.preset {
            Some(preset) => match presets::apply(preset, &mut draft) {
                Ok(replaces) => replaces && existing.as_ref().is_some_and(|detail| detail.has_exec),
                Err(message) => return Ok(refused(Field::Exec, Reason::Invalid, message)),
            },
            None => false,
        };
        if let Err((field, reason, message)) =
            inspection::import(model, target, &input, &mut draft, now)
        {
            return Ok(refused(field, reason, message));
        }
        let mut plan = match editor::plan(model, target, &draft, now, browser, &policy) {
            Ok(plan) => plan,
            Err(problem) => {
                return Ok(UserResponse::Refused {
                    problem,
                    message: problem_message(problem),
                });
            }
        };
        let preset_effect = Effect {
            field: Field::Exec,
            row: None,
        };
        if replaced_exec && !plan.effects.contains(&preset_effect) {
            plan.effects.push(preset_effect);
        }
        if let Some(effects) = reviewed {
            if effects != plan.effects {
                return Err(OwnerError::InvalidUser("user-unavailable"));
            }
        } else if !plan.effects.is_empty() {
            let ticket = format!(
                "{}-user-{}",
                self.id.token(),
                self.next_identity().map_err(OwnerError::Workspace)?
            );
            self.user_edits.insert(Review {
                ticket: ticket.clone(),
                created: now,
                subject,
                target,
                draft: input,
                effects: plan.effects.clone(),
            });
            return Ok(UserResponse::Review {
                ticket,
                effects: plan.effects,
            });
        }
        if (draft.review_modes || existing.is_none_or(|detail| !detail.modes_need_review))
            && !trusted.contains(&plan.index)
        {
            trusted.push(plan.index);
        }
        let outcome = self
            .apply_checked(
                subject.id,
                subject.revision,
                &plan.operations,
                now,
                |original, before, after| plan.introduced_errors(original, before, after),
            )
            .map_err(OwnerError::Edit)?;
        if !trusted.is_empty() {
            self.user_edits
                .modes
                .insert(subject.id, (outcome.revision, trusted));
        }
        Ok(UserResponse::Applied {
            changed: outcome.changed,
            entry: entry(
                FileSubject {
                    revision: outcome.revision,
                    ..subject
                },
                plan.index,
            ),
        })
    }
}
