use super::super::{EntryCollectionDto, EntryIdDto, EntrySummaryDto, FileSubjectDto};
use kubesmith_core::context_editor::{Field, Reason};
use serde::{Deserialize, Serialize};
use std::fmt;

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ContextSubjectArgs {
    pub subject: FileSubjectDto,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ContextEntryArgs {
    pub subject: FileSubjectDto,
    pub entry: EntryIdDto,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ContextSuggestArgs {
    pub subject: FileSubjectDto,
    pub server: EntryIdDto,
    pub user: EntryIdDto,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ContextApplyArgs {
    pub subject: FileSubjectDto,
    pub target: ContextTargetDto,
    pub draft: ContextDraftDto,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum ContextTargetDto {
    New {},
    Existing { entry: EntryIdDto },
}

#[derive(Clone, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ContextDraftDto {
    pub name: Option<String>,
    pub server: Option<EntryIdDto>,
    pub user: Option<EntryIdDto>,
    pub namespace: ContextNamespaceDto,
}

#[derive(Clone, PartialEq, Eq, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case", deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum ContextNamespaceDto {
    Keep {},
    Set { value: String },
    Remove {},
}

impl Default for ContextNamespaceDto {
    fn default() -> Self {
        Self::Keep {}
    }
}

codes!(#[derive(Debug)] Field => ContextFieldDto { Context, Name, Server, User, Namespace, Current });
codes!(#[derive(Debug)] Reason => ContextReasonDto { Unavailable, Required, Duplicate, Invalid });

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum ContextApplyDto {
    Applied {
        entry: EntryIdDto,
        changed: bool,
    },
    Refused {
        field: ContextFieldDto,
        reason: ContextReasonDto,
        message: String,
    },
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ContextHistoryDto {
    pub subject: FileSubjectDto,
    pub changed: bool,
    pub can_undo: bool,
    pub can_redo: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ContextSuggestionDto {
    pub subject: FileSubjectDto,
    pub name: String,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ContextDetailDto {
    pub subject: FileSubjectDto,
    pub relation: ContextRelationDto,
    pub editable: bool,
    pub can_set_current: bool,
    pub namespace_available: bool,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ContextLinksDto {
    pub subject: FileSubjectDto,
    pub servers: EntryCollectionDto,
    pub users: EntryCollectionDto,
    pub contexts: Option<Vec<ContextRelationDto>>,
    pub current: ContextReferenceDto,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ContextRelationDto {
    pub entry: EntrySummaryDto,
    pub server: ContextReferenceDto,
    pub user: ContextReferenceDto,
    pub namespace: Option<String>,
    pub findings: Vec<ContextFindingDto>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ContextFindingDto {
    pub field: ContextFieldDto,
    pub code: String,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub struct ContextReferenceDto {
    pub name: Option<String>,
    pub state: ContextReferenceStateDto,
}

#[derive(Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(export))]
pub enum ContextReferenceStateDto {
    Resolved { entry: EntryIdDto },
    Missing,
    Ambiguous,
    Unavailable,
}

macro_rules! masked_debug {
    ($($name:ident),* $(,)?) => {
        $(impl fmt::Debug for $name {
            fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
                out.write_str(concat!(stringify!($name), "(<masked>)"))
            }
        })*
    };
}

masked_debug!(
    ContextSubjectArgs,
    ContextEntryArgs,
    ContextSuggestArgs,
    ContextApplyArgs,
    ContextTargetDto,
    ContextDraftDto,
    ContextNamespaceDto,
    ContextApplyDto,
    ContextHistoryDto,
    ContextSuggestionDto,
    ContextDetailDto,
    ContextLinksDto,
    ContextRelationDto,
    ContextReferenceDto,
    ContextReferenceStateDto,
);
