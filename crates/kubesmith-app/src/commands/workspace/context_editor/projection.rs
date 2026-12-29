use super::super::{EntrySummaryDto, ProjectionError};
use super::*;
use crate::workspace::{ContextReference, ContextReferenceState, ContextRelation};
use kubesmith_core::context_editor::Reason;

pub(super) fn detail(response: ContextResponse, _: Language) -> ProjectionResult<ContextDetailDto> {
    let ContextResponse::Detail(detail) = response else {
        return Err(ProjectionError);
    };
    Ok(ContextDetailDto {
        subject: detail.subject.into(),
        relation: relation(detail.relation)?,
        editable: detail.editable,
        can_set_current: detail.can_set_current,
        namespace_available: detail.namespace_available,
    })
}

pub(super) fn links(response: ContextResponse, _: Language) -> ProjectionResult<ContextLinksDto> {
    let ContextResponse::Links(links) = response else {
        return Err(ProjectionError);
    };
    Ok(ContextLinksDto {
        subject: links.subject.into(),
        servers: EntryCollectionDto::project(&links.servers)?,
        users: EntryCollectionDto::project(&links.users)?,
        contexts: links
            .contexts
            .map(|rows| rows.into_iter().map(relation).collect())
            .transpose()?,
        current: reference(links.current)?,
    })
}

fn relation(row: ContextRelation) -> ProjectionResult<ContextRelationDto> {
    Ok(ContextRelationDto {
        entry: EntrySummaryDto::project(&row.entry)?,
        server: reference(row.server)?,
        user: reference(row.user)?,
        namespace: row.namespace,
        findings: row
            .findings
            .into_iter()
            .map(|finding| ContextFindingDto {
                field: finding.field.into(),
                code: finding.code.as_str().to_owned(),
            })
            .collect(),
    })
}

fn reference(value: ContextReference) -> ProjectionResult<ContextReferenceDto> {
    let state = match value.state {
        ContextReferenceState::Resolved(entry) => ContextReferenceStateDto::Resolved {
            entry: EntryIdDto::project(entry)?,
        },
        ContextReferenceState::Missing => ContextReferenceStateDto::Missing,
        ContextReferenceState::Ambiguous => ContextReferenceStateDto::Ambiguous,
        ContextReferenceState::Unavailable => ContextReferenceStateDto::Unavailable,
    };
    Ok(ContextReferenceDto {
        name: value.name,
        state,
    })
}

pub(super) fn apply(
    response: ContextResponse,
    language: Language,
) -> ProjectionResult<ContextApplyDto> {
    Ok(match response {
        ContextResponse::Applied(applied) => ContextApplyDto::Applied {
            entry: EntryIdDto::project(applied.entry)?,
            changed: applied.changed,
        },
        ContextResponse::Refused(problem) => ContextApplyDto::Refused {
            field: problem.field.into(),
            reason: problem.reason.into(),
            message: workspace_text(
                match problem.reason {
                    Reason::Unavailable => "context-unavailable",
                    Reason::Required => "context-field-required",
                    Reason::Duplicate => "context-field-duplicate",
                    Reason::Invalid => "context-field-invalid",
                },
                language,
            ),
        },
        _ => return Err(ProjectionError),
    })
}

pub(super) fn history(
    response: ContextResponse,
    _: Language,
) -> ProjectionResult<ContextHistoryDto> {
    let ContextResponse::History {
        subject,
        changed,
        can_undo,
        can_redo,
    } = response
    else {
        return Err(ProjectionError);
    };
    Ok(ContextHistoryDto {
        subject: subject.into(),
        changed,
        can_undo,
        can_redo,
    })
}

pub(super) fn suggestion(
    response: ContextResponse,
    _: Language,
) -> ProjectionResult<ContextSuggestionDto> {
    let ContextResponse::Suggestion { subject, name } = response else {
        return Err(ProjectionError);
    };
    Ok(ContextSuggestionDto {
        subject: subject.into(),
        name,
    })
}
