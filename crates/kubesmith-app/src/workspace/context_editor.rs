//! Scope context reads and edits to one retained document revision.

use super::document::Content;
use super::edit::introduced_errors;
use super::projection::{project_collection, project_entry, scoped_entry_id};
use super::{
    CurrentContext, EditOutcome, EntryCollection, EntryId, EntrySummary, FileSubject, OwnerError,
    Workspace, WorkspaceMode,
};
use kubesmith_core::{
    context_editor::{self as editor, Draft, Field, Problem},
    inspect::time::UnixTime,
    model::{EntryKind, Kubeconfig, NameCollection, NameRow},
    validation::{Code, Diagnostic},
    yaml::PathSegment,
};
use std::collections::{HashMap, HashSet};
use std::fmt;

pub use kubesmith_core::context_editor::Namespace as ContextNamespace;

pub struct ContextRequest {
    pub subject: FileSubject,
    pub mode: WorkspaceMode,
    pub operation: ContextOperation,
}

pub enum ContextOperation {
    Detail(EntryId),
    Links,
    Apply {
        target: Option<EntryId>,
        draft: ContextDraft,
    },
    SetCurrent(EntryId),
    Undo,
    Redo,
    SuggestName {
        server: EntryId,
        user: EntryId,
    },
}

pub enum ContextResponse {
    Detail(Box<ContextDetail>),
    Links(Box<ContextLinks>),
    Applied(ContextApplied),
    Refused(Problem),
    History {
        subject: FileSubject,
        changed: bool,
        can_undo: bool,
        can_redo: bool,
    },
    Suggestion {
        subject: FileSubject,
        name: String,
    },
}

impl fmt::Debug for ContextRequest {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("ContextRequest(<masked>)")
    }
}

impl fmt::Debug for ContextResponse {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("ContextResponse(<masked>)")
    }
}

#[derive(Debug)]
pub enum ContextError {
    Admission(OwnerError),
    InvalidEntry(Field),
    Refused(Problem),
}

impl From<OwnerError> for ContextError {
    fn from(error: OwnerError) -> Self {
        Self::Admission(error)
    }
}

impl From<Problem> for ContextError {
    fn from(error: Problem) -> Self {
        Self::Refused(error)
    }
}

#[derive(Default, Clone, PartialEq, Eq)]
pub struct ContextDraft {
    pub name: Option<String>,
    pub server: Option<EntryId>,
    pub user: Option<EntryId>,
    pub namespace: ContextNamespace,
}

impl fmt::Debug for ContextDraft {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("ContextDraft(<masked>)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextApplied {
    pub entry: EntryId,
    pub changed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContextReferenceState {
    Resolved(EntryId),
    Missing,
    Ambiguous,
    Unavailable,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ContextReference {
    pub name: Option<String>,
    pub state: ContextReferenceState,
}

impl fmt::Debug for ContextReference {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("ContextReference")
            .field("state", &self.state)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct ContextRelation {
    pub entry: EntrySummary,
    pub server: ContextReference,
    pub user: ContextReference,
    pub namespace: Option<String>,
    pub findings: Vec<ContextFinding>,
}

impl fmt::Debug for ContextRelation {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("ContextRelation")
            .field("entry", &self.entry.id)
            .field("server", &self.server.state)
            .field("user", &self.user.state)
            .finish_non_exhaustive()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContextFinding {
    pub field: Field,
    pub code: Code,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContextDetail {
    pub subject: FileSubject,
    pub relation: ContextRelation,
    pub editable: bool,
    pub can_set_current: bool,
    pub namespace_available: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub struct ContextLinks {
    pub subject: FileSubject,
    pub servers: EntryCollection,
    pub users: EntryCollection,
    pub contexts: Option<Vec<ContextRelation>>,
    pub current: ContextReference,
}

impl fmt::Debug for ContextLinks {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("ContextLinks")
            .field("subject", &self.subject)
            .finish_non_exhaustive()
    }
}

impl ContextLinks {
    /// Suggest a name for one usable pair in this graph.
    pub fn suggest_context_name(&self, server: EntryId, user: EntryId) -> Option<String> {
        unique_graph_name(&self.servers, server)?;
        let base = unique_graph_name(&self.users, user)?;
        let base = if base.trim().is_empty() || base.contains(char::is_control) {
            "context"
        } else {
            base
        };
        let names = self
            .contexts
            .as_ref()?
            .iter()
            .filter_map(|row| row.entry.name.as_deref())
            .collect::<HashSet<_>>();
        if !names.contains(base) {
            return Some(base.to_owned());
        }
        (2..)
            .map(|number| format!("{base}-{number}"))
            .find(|name| !names.contains(name.as_str()))
    }
}

fn unique_graph_name(collection: &EntryCollection, id: EntryId) -> Option<&str> {
    let EntryCollection::Available { rows } = collection else {
        return None;
    };
    let name = rows
        .get(id.index)
        .filter(|row| row.id == id)?
        .name
        .as_deref()
        .filter(|name| !name.is_empty())?;
    (!rows
        .iter()
        .any(|row| row.id != id && row.name.as_deref() == Some(name)))
    .then_some(name)
}

impl Workspace {
    pub(super) fn context_edit(
        &mut self,
        request: ContextRequest,
        now: UnixTime,
    ) -> Result<ContextResponse, OwnerError> {
        let ContextRequest {
            subject,
            mode,
            operation,
        } = request;
        if self.mode != mode {
            return Err(OwnerError::InvalidContext);
        }
        let result = match operation {
            ContextOperation::Detail(entry) => self
                .context_detail(subject, entry)
                .map(|detail| ContextResponse::Detail(Box::new(detail))),
            ContextOperation::Links => self
                .context_links(subject)
                .map(|links| ContextResponse::Links(Box::new(links))),
            ContextOperation::Apply { target, draft } => self
                .context_apply(subject, target, &draft, now)
                .map(ContextResponse::Applied),
            ContextOperation::SetCurrent(entry) => self
                .context_set_current(subject, entry, now)
                .map(|outcome| {
                    ContextResponse::Applied(ContextApplied {
                        entry: EntryId {
                            revision: outcome.revision,
                            ..entry
                        },
                        changed: outcome.changed,
                    })
                }),
            ContextOperation::Undo | ContextOperation::Redo => self
                .editor_history(subject, now, matches!(operation, ContextOperation::Redo))
                .map(|(outcome, can_undo, can_redo)| ContextResponse::History {
                    subject: FileSubject {
                        revision: outcome.revision,
                        ..subject
                    },
                    changed: outcome.changed,
                    can_undo,
                    can_redo,
                })
                .map_err(ContextError::Admission),
            ContextOperation::SuggestName { server, user } => {
                self.context_links(subject).and_then(|links| {
                    links
                        .suggest_context_name(server, user)
                        .map(|name| ContextResponse::Suggestion { subject, name })
                        .ok_or(ContextError::InvalidEntry(Field::Context))
                })
            }
        };
        match result {
            Ok(response) => Ok(response),
            Err(ContextError::Admission(error)) => Err(error),
            Err(ContextError::InvalidEntry(_)) => Err(OwnerError::InvalidContext),
            Err(ContextError::Refused(problem)) => Ok(ContextResponse::Refused(problem)),
        }
    }

    pub fn context_links(&self, subject: FileSubject) -> Result<ContextLinks, ContextError> {
        let (model, diagnostics) = self.context_model(subject)?;
        let names = model.names();
        let projection = Projection::new(model, diagnostics, subject);
        let contexts = match &names.contexts {
            NameCollection::Available { rows } => {
                Some(rows.iter().map(|row| projection.relation(row)).collect())
            }
            NameCollection::Unavailable { .. } => None,
        };
        let current = match &names.current_context {
            CurrentContext::Unavailable => ContextReference {
                state: ContextReferenceState::Unavailable,
                name: None,
            },
            CurrentContext::Unset => ContextReference {
                state: ContextReferenceState::Missing,
                name: None,
            },
            CurrentContext::Set { name } => NameIndex::new(&names.contexts).resolve(
                subject,
                EntryKind::Context,
                Some(name),
                true,
            ),
        };
        Ok(ContextLinks {
            subject,
            servers: project_collection(subject, EntryKind::Cluster, &names.clusters),
            users: project_collection(subject, EntryKind::User, &names.users),
            contexts,
            current,
        })
    }

    pub fn context_detail(
        &self,
        subject: FileSubject,
        entry: EntryId,
    ) -> Result<ContextDetail, ContextError> {
        let (model, diagnostics) = self.context_model(subject)?;
        let index = check_entry(subject, entry, EntryKind::Context, Field::Context)?;
        let NameCollection::Available { rows } = &model.names().contexts else {
            return Err(ContextError::InvalidEntry(Field::Context));
        };
        let row = rows
            .get(index)
            .ok_or(ContextError::InvalidEntry(Field::Context))?;
        let projection = Projection::new(model, diagnostics, subject);
        let relation = projection.relation(row);
        Ok(ContextDetail {
            subject,
            editable: editor::is_editable(model, index),
            can_set_current: editor::can_set_current(model, diagnostics, index),
            namespace_available: type_available(&relation.findings, Field::Namespace),
            relation,
        })
    }

    pub fn context_apply(
        &mut self,
        subject: FileSubject,
        target: Option<EntryId>,
        draft: &ContextDraft,
        now: UnixTime,
    ) -> Result<ContextApplied, ContextError> {
        let model = self.editable_model(subject)?;
        let target = target
            .map(|entry| check_entry(subject, entry, EntryKind::Context, Field::Context))
            .transpose()?;
        let plan = editor::plan(
            model,
            target,
            &Draft {
                name: draft.name.clone(),
                server: draft
                    .server
                    .map(|entry| check_entry(subject, entry, EntryKind::Cluster, Field::Server))
                    .transpose()?,
                user: draft
                    .user
                    .map(|entry| check_entry(subject, entry, EntryKind::User, Field::User))
                    .transpose()?,
                namespace: draft.namespace.clone(),
            },
        )?;
        let outcome = self
            .apply_checked(
                subject.id,
                subject.revision,
                &plan.operations,
                now,
                |_, before, after| introduced_errors(&plan.comparison_diagnostics(before), after),
            )
            .map_err(OwnerError::Edit)?;
        Ok(ContextApplied {
            entry: scoped_entry_id(
                FileSubject {
                    revision: outcome.revision,
                    ..subject
                },
                EntryKind::Context,
                plan.index,
            ),
            changed: outcome.changed,
        })
    }

    pub fn context_set_current(
        &mut self,
        subject: FileSubject,
        entry: EntryId,
        now: UnixTime,
    ) -> Result<EditOutcome, ContextError> {
        let (model, diagnostics) = self.context_model(subject)?;
        let index = check_entry(subject, entry, EntryKind::Context, Field::Current)?;
        let Some(operation) = editor::set_current(model, diagnostics, index)? else {
            return Ok(EditOutcome {
                changed: false,
                revision: subject.revision,
            });
        };
        self.apply(subject.id, subject.revision, &[operation], now)
            .map_err(|error| OwnerError::Edit(error).into())
    }

    fn context_model(
        &self,
        subject: FileSubject,
    ) -> Result<(&Kubeconfig, &[Diagnostic]), ContextError> {
        let document = self.editable_document(subject)?;
        match &document.content {
            Content::Parsed {
                history,
                diagnostics,
            } => Ok((history.model(), diagnostics)),
            Content::Invalid { error, .. } => {
                Err(OwnerError::Edit(super::EditError::InvalidSyntax(error.clone())).into())
            }
        }
    }
}

fn check_entry(
    subject: FileSubject,
    entry: EntryId,
    kind: EntryKind,
    field: Field,
) -> Result<usize, ContextError> {
    if entry != scoped_entry_id(subject, kind, entry.index) {
        return Err(ContextError::InvalidEntry(field));
    }
    Ok(entry.index)
}

fn diagnostic_field(diagnostic: &Diagnostic) -> Option<(usize, Field)> {
    let [
        PathSegment::Key(collection),
        PathSegment::Index(index),
        fields @ ..,
    ] = diagnostic.path.segments()
    else {
        return None;
    };
    if collection != "contexts" {
        return None;
    }
    let field = match fields {
        [] => Field::Context,
        [PathSegment::Key(key)] if key == "context" => Field::Context,
        [PathSegment::Key(key)] if key == "name" => Field::Name,
        [PathSegment::Key(body), PathSegment::Key(key)] if body == "context" => {
            match key.as_str() {
                "cluster" => Field::Server,
                "user" => Field::User,
                "namespace" => Field::Namespace,
                _ => return None,
            }
        }
        _ => return None,
    };
    Some((*index, field))
}

fn type_available(findings: &[ContextFinding], field: Field) -> bool {
    !findings.iter().any(|finding| {
        matches!(finding.code, Code::TypeNotString | Code::TypeNotMapping)
            && (finding.field == Field::Context || finding.field == field)
    })
}

struct Projection<'a> {
    model: &'a Kubeconfig,
    subject: FileSubject,
    servers: NameIndex<'a>,
    users: NameIndex<'a>,
    findings: HashMap<usize, Vec<ContextFinding>>,
}

impl<'a> Projection<'a> {
    fn new(model: &'a Kubeconfig, diagnostics: &[Diagnostic], subject: FileSubject) -> Self {
        let mut findings = HashMap::<_, Vec<_>>::new();
        for diagnostic in diagnostics {
            if let Some((index, field)) = diagnostic_field(diagnostic) {
                findings.entry(index).or_default().push(ContextFinding {
                    field,
                    code: diagnostic.code,
                });
            }
        }
        Self {
            model,
            subject,
            servers: NameIndex::new(&model.names().clusters),
            users: NameIndex::new(&model.names().users),
            findings,
        }
    }

    fn relation(&self, row: &NameRow) -> ContextRelation {
        let context = self
            .model
            .view()
            .contexts
            .as_ref()
            .and_then(|contexts| contexts.get(row.index))
            .and_then(|item| item.context.as_ref());
        let findings = self.findings.get(&row.index).cloned().unwrap_or_default();
        ContextRelation {
            entry: project_entry(self.subject, EntryKind::Context, row),
            server: self.servers.resolve(
                self.subject,
                EntryKind::Cluster,
                context.and_then(|context| context.cluster.as_deref()),
                type_available(&findings, Field::Server),
            ),
            user: self.users.resolve(
                self.subject,
                EntryKind::User,
                context.and_then(|context| context.user.as_deref()),
                type_available(&findings, Field::User),
            ),
            namespace: context.and_then(|context| context.namespace.clone()),
            findings,
        }
    }
}

// A stored None is an ambiguous name. An absent map is an unavailable collection.
struct NameIndex<'a>(Option<HashMap<&'a str, Option<usize>>>);

impl<'a> NameIndex<'a> {
    fn new(collection: &'a NameCollection) -> Self {
        let NameCollection::Available { rows } = collection else {
            return Self(None);
        };
        let mut index = HashMap::new();
        for row in rows {
            if let Some(name) = row.name.as_deref().filter(|name| !name.is_empty()) {
                index
                    .entry(name)
                    .and_modify(|position| *position = None)
                    .or_insert(Some(row.index));
            }
        }
        Self(Some(index))
    }

    fn resolve(
        &self,
        subject: FileSubject,
        kind: EntryKind,
        name: Option<&str>,
        available: bool,
    ) -> ContextReference {
        use ContextReferenceState::{Ambiguous, Missing, Resolved, Unavailable};
        let state = match (available, name, &self.0) {
            (false, _, _) => Unavailable,
            (_, None | Some(""), _) => Missing,
            (_, Some(_), None) => Unavailable,
            (_, Some(name), Some(index)) => match index.get(name) {
                Some(Some(position)) => Resolved(scoped_entry_id(subject, kind, *position)),
                Some(None) => Ambiguous,
                None => Missing,
            },
        };
        ContextReference {
            name: name.map(str::to_owned),
            state,
        }
    }
}
