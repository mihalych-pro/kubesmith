//! Check server form requests against live documents on the owner.

use super::*;
use kubesmith_core::{
    cluster_editor::{self as editor, Detail, Draft, Field, Problem, Target},
    model::EntryKind,
};
use std::collections::VecDeque;
use std::fmt;

pub struct ClusterRequest {
    pub subject: FileSubject,
    pub mode: WorkspaceMode,
    pub operation: ClusterOperation,
}

pub enum ClusterOperation {
    Detail(usize),
    Apply {
        target: Target,
        draft: Box<Draft>,
        confirmation: Option<ClusterConfirmation>,
    },
    Undo,
    Redo,
}

pub struct ClusterConfirmation {
    pub ticket: String,
    pub effects: Vec<Field>,
}

pub enum ClusterResponse {
    Detail {
        entry: EntryId,
        detail: Box<Detail>,
    },
    Applied {
        entry: EntryId,
        changed: bool,
    },
    Review {
        ticket: String,
        effects: Vec<Field>,
    },
    Refused(Problem),
    History {
        subject: FileSubject,
        changed: bool,
        can_undo: bool,
        can_redo: bool,
    },
}

impl fmt::Debug for ClusterRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ClusterRequest(<masked>)")
    }
}

impl fmt::Debug for ClusterResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("ClusterResponse(<masked>)")
    }
}

const MAX_REVIEWS: usize = 4;
const REVIEW_SECONDS: i64 = 300;

#[derive(Default)]
pub(super) struct Reviews(VecDeque<Review>);

struct Review {
    ticket: String,
    created: UnixTime,
    subject: FileSubject,
    target: Target,
    draft: Box<Draft>,
    effects: Vec<Field>,
}

impl Reviews {
    pub(super) fn forget(&mut self, id: DocumentId) {
        self.0.retain(|review| review.subject.id != id);
    }

    fn take(&mut self, ticket: &str) -> Result<Review, OwnerError> {
        self.0
            .iter()
            .position(|review| review.ticket == ticket)
            .and_then(|index| self.0.remove(index))
            .ok_or(OwnerError::InvalidCluster)
    }

    fn insert(&mut self, review: Review) {
        if self.0.len() == MAX_REVIEWS {
            self.0.pop_front();
        }
        self.0.push_back(review);
    }
}

fn entry(subject: FileSubject, index: usize) -> EntryId {
    EntryId {
        workspace: subject.id.workspace(),
        document: subject.id,
        revision: subject.revision,
        kind: EntryKind::Cluster,
        index,
    }
}

impl Workspace {
    pub(super) fn cluster(
        &mut self,
        request: ClusterRequest,
        now: UnixTime,
    ) -> Result<ClusterResponse, OwnerError> {
        let ClusterRequest {
            subject,
            mode,
            operation,
        } = request;
        if self.mode != mode {
            return Err(OwnerError::InvalidCluster);
        }
        self.cluster_reviews
            .0
            .retain(|r| (0..REVIEW_SECONDS).contains(&now.seconds_from(r.created)));
        let browser = mode == WorkspaceMode::Browser;
        match operation {
            ClusterOperation::Detail(index) => {
                let detail = editor::detail(self.editable_model(subject)?, index, now, browser)
                    .map_err(|_| OwnerError::ClusterUnavailable)?;
                Ok(ClusterResponse::Detail {
                    entry: entry(subject, index),
                    detail: Box::new(detail),
                })
            }
            ClusterOperation::Apply {
                target,
                draft,
                confirmation,
            } => self.apply_cluster(subject, target, draft, confirmation, now),
            ClusterOperation::Undo | ClusterOperation::Redo => {
                let (outcome, can_undo, can_redo) =
                    self.editor_history(subject, now, matches!(operation, ClusterOperation::Redo))?;
                Ok(ClusterResponse::History {
                    subject: FileSubject {
                        revision: outcome.revision,
                        ..subject
                    },
                    changed: outcome.changed,
                    can_undo,
                    can_redo,
                })
            }
        }
    }

    fn apply_cluster(
        &mut self,
        subject: FileSubject,
        target: Target,
        draft: Box<Draft>,
        confirmation: Option<ClusterConfirmation>,
        now: UnixTime,
    ) -> Result<ClusterResponse, OwnerError> {
        // Consume a ticket once. A changed request cannot reuse the decision.
        let reviewed = if let Some(answer) = confirmation {
            let review = self.cluster_reviews.take(&answer.ticket)?;
            if review.subject != subject
                || review.target != target
                || review.draft != draft
                || review.effects != answer.effects
            {
                return Err(OwnerError::InvalidCluster);
            }
            Some(review.effects)
        } else {
            None
        };
        let model = self.editable_model(subject)?;
        let plan = match editor::plan(model, target, &draft, self.mode == WorkspaceMode::Browser) {
            Ok(plan) => plan,
            Err(problem) => return Ok(ClusterResponse::Refused(problem)),
        };
        if let Some(effects) = reviewed {
            if effects != plan.effects {
                return Err(OwnerError::InvalidCluster);
            }
        } else if !plan.effects.is_empty() {
            let ticket = format!(
                "{}-cluster-{}",
                self.id.token(),
                self.next_identity().map_err(OwnerError::Workspace)?
            );
            self.cluster_reviews.insert(Review {
                ticket: ticket.clone(),
                created: now,
                subject,
                target,
                draft,
                effects: plan.effects.clone(),
            });
            return Ok(ClusterResponse::Review {
                ticket,
                effects: plan.effects,
            });
        }
        let outcome = self
            .apply(subject.id, subject.revision, &plan.operations, now)
            .map_err(OwnerError::Edit)?;
        Ok(ClusterResponse::Applied {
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
