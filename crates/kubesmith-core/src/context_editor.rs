//! Build atomic plans for context fields and the current-context reference.

use crate::model::{EntryKind, EntryRef, Kubeconfig, NameCollection, NamedContext, Operation};
use crate::validation::{self, Diagnostic, Severity};
use crate::yaml::{NodeKind, PathSegment, Scalar, YamlDocument, YamlPath};
use std::borrow::Cow;
use std::fmt;

#[derive(Default, Clone, PartialEq, Eq)]
pub enum Namespace {
    #[default]
    Keep,
    Set(String),
    Remove,
}

impl fmt::Debug for Namespace {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str(match self {
            Self::Keep => "Keep",
            Self::Set(_) => "Set(..)",
            Self::Remove => "Remove",
        })
    }
}

/// Positions refer to the current model. An omitted edit preserves the field.
#[derive(Default, Clone, PartialEq, Eq)]
pub struct Draft {
    pub name: Option<String>,
    pub server: Option<usize>,
    pub user: Option<usize>,
    pub namespace: Namespace,
}

impl fmt::Debug for Draft {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("Draft(<masked>)")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    Context,
    Name,
    Server,
    User,
    Namespace,
    Current,
}

impl Field {
    fn problem(self, reason: Reason) -> Problem {
        Problem {
            field: self,
            reason,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    Unavailable,
    Required,
    Duplicate,
    Invalid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Problem {
    pub field: Field,
    pub reason: Reason,
}

pub struct Plan {
    pub index: usize,
    pub operations: Vec<Operation>,
    rename: Option<(String, String)>,
}

impl fmt::Debug for Plan {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("Plan")
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}

impl Plan {
    /// Adjust the diagnostic display name only at the renamed entry.
    pub fn comparison_diagnostics<'a>(&self, before: &'a [Diagnostic]) -> Cow<'a, [Diagnostic]> {
        let Some((old_name, new_name)) = &self.rename else {
            return Cow::Borrowed(before);
        };
        let mut diagnostics = before.to_vec();
        let path = item_path(self.index);
        for diagnostic in &mut diagnostics {
            if diagnostic.path.segments().starts_with(path.segments()) {
                for (key, value) in &mut diagnostic.args {
                    if *key == "context" && value == old_name {
                        *value = new_name.clone();
                    }
                }
            }
        }
        Cow::Owned(diagnostics)
    }
}

pub fn plan(model: &Kubeconfig, target: Option<usize>, draft: &Draft) -> Result<Plan, Problem> {
    let count = model
        .names()
        .contexts
        .count()
        .ok_or(Field::Context.problem(Reason::Unavailable))?;
    let item = target.map(|index| existing(model, index)).transpose()?;
    let index = target.unwrap_or(count);
    let entry = EntryRef {
        kind: EntryKind::Context,
        index,
    };
    let document = model.document();
    let mut group = Plan {
        index,
        operations: Vec::new(),
        rename: None,
    };
    let old_name = item.and_then(|item| item.name.as_deref());
    if let Some(name) = &draft.name {
        if old_name != Some(name) {
            check_name(&model.names().contexts, target, name, Field::Name)?;
            if target.is_some() {
                check_write_path(document, &item_path(index).key("name"), Field::Name)?;
                for path in model
                    .dangling_references(entry)
                    .map_err(|_| Field::Name.problem(Reason::Unavailable))?
                {
                    check_write_path(document, &path, Field::Current)?;
                }
                group.operations.push(Operation::RenameEntry {
                    entry,
                    to: name.clone(),
                });
                group.rename = Some((old_name.unwrap_or_default().into(), name.clone()));
            } else {
                check_path(document, &YamlPath::root().key("contexts"), Field::Context)?;
                group.operations.push(Operation::AddEntry {
                    kind: EntryKind::Context,
                    name: name.clone(),
                });
            }
        }
    } else if target.is_none() {
        return Err(Field::Name.problem(Reason::Required));
    }

    let context = item.and_then(|item| item.context.as_ref());
    let path = item_path(index).key("context");
    for (field, key, position, names, original) in [
        (
            Field::Server,
            "cluster",
            draft.server,
            &model.names().clusters,
            context.and_then(|context| context.cluster.as_deref()),
        ),
        (
            Field::User,
            "user",
            draft.user,
            &model.names().users,
            context.and_then(|context| context.user.as_deref()),
        ),
    ] {
        if let Some(position) = position {
            let name = selected_name(names, position, field)?;
            if original != Some(name) {
                check_write_path(document, &path.clone().key(key), field)?;
                group.operations.push(set(entry, key, name));
            }
        } else if target.is_none() {
            return Err(field.problem(Reason::Required));
        }
    }

    let namespace = context.and_then(|context| context.namespace.as_deref());
    let at = path.key("namespace");
    match &draft.namespace {
        Namespace::Set(value) if namespace != Some(value) => {
            if !validation::is_dns1123_label(value) {
                return Err(Field::Namespace.problem(Reason::Invalid));
            }
            check_write_path(document, &at, Field::Namespace)?;
            group.operations.push(set(entry, "namespace", value));
        }
        Namespace::Remove
            if document.node_kind(&at).is_some() || document.is_alias_or_tagged(&at) =>
        {
            check_write_path(document, &at, Field::Namespace)?;
            group.operations.push(Operation::RemoveField {
                entry,
                field: YamlPath::root().key("namespace"),
            });
        }
        _ => {}
    }
    Ok(group)
}

pub fn set_current(
    model: &Kubeconfig,
    diagnostics: &[Diagnostic],
    index: usize,
) -> Result<Option<Operation>, Problem> {
    let item = model
        .view()
        .contexts
        .as_ref()
        .and_then(|items| items.get(index))
        .ok_or(Field::Current.problem(Reason::Unavailable))?;
    if !context_can_be_current(model, diagnostics, index, item) {
        return Err(Field::Current.problem(Reason::Invalid));
    }
    if model.view().current_context == item.name {
        return Ok(None);
    }
    let path = YamlPath::root().key("current-context");
    check_write_path(model.document(), &path, Field::Current)?;
    Ok(Some(Operation::SetCurrentContext {
        context: Some(index),
    }))
}

/// Check if the context entry has a writable body.
pub fn is_editable(model: &Kubeconfig, index: usize) -> bool {
    existing(model, index).is_ok()
}

/// Check the eligibility of the entry and its current-context field.
pub fn can_set_current(model: &Kubeconfig, diagnostics: &[Diagnostic], index: usize) -> bool {
    set_current(model, diagnostics, index).is_ok()
}

fn context_can_be_current(
    model: &Kubeconfig,
    diagnostics: &[Diagnostic],
    index: usize,
    item: &NamedContext,
) -> bool {
    if selected_name(&model.names().contexts, index, Field::Name).is_err() {
        return false;
    }
    let Some(context) = &item.context else {
        return false;
    };
    let path = item_path(index);
    !diagnostics.iter().any(|diagnostic| {
        diagnostic.severity == Severity::Error
            && diagnostic.path.segments().starts_with(path.segments())
    }) && matches_name_once(&model.names().clusters, context.cluster.as_deref())
        && matches_name_once(&model.names().users, context.user.as_deref())
}

fn matches_name_once(collection: &NameCollection, name: Option<&str>) -> bool {
    let (NameCollection::Available { rows }, Some(name)) = (collection, name) else {
        return false;
    };
    !name.is_empty()
        && rows
            .iter()
            .filter(|row| row.name.as_deref() == Some(name))
            .take(2)
            .count()
            == 1
}

fn existing(model: &Kubeconfig, index: usize) -> Result<&NamedContext, Problem> {
    let unavailable = Field::Context.problem(Reason::Unavailable);
    let item = model
        .view()
        .contexts
        .as_ref()
        .and_then(|items| items.get(index))
        .ok_or(unavailable)?;
    let document = model.document();
    let path = item_path(index);
    let object = path.clone().key("context");
    if document.node_kind(&path) != Some(NodeKind::Mapping)
        || document.is_alias_or_tagged(&object)
        || document
            .node_kind(&object)
            .is_some_and(|kind| kind != NodeKind::Mapping)
        || item.context.is_some() && document.node_kind(&object).is_none()
    {
        return Err(unavailable);
    }
    check_path(document, &object, Field::Context)?;
    Ok(item)
}

fn item_path(index: usize) -> YamlPath {
    YamlPath::root().key("contexts").index(index)
}

fn check_name(
    collection: &NameCollection,
    keep: Option<usize>,
    name: &str,
    field: Field,
) -> Result<(), Problem> {
    if name.trim().is_empty() {
        return Err(field.problem(Reason::Required));
    }
    if name.contains(char::is_control) {
        return Err(field.problem(Reason::Invalid));
    }
    check_duplicate(collection, keep, name, field)
}

fn check_duplicate(
    collection: &NameCollection,
    keep: Option<usize>,
    name: &str,
    field: Field,
) -> Result<(), Problem> {
    let NameCollection::Available { rows } = collection else {
        return Err(field.problem(Reason::Unavailable));
    };
    if rows
        .iter()
        .any(|row| Some(row.index) != keep && row.name.as_deref() == Some(name))
    {
        return Err(field.problem(Reason::Duplicate));
    }
    Ok(())
}

fn selected_name(collection: &NameCollection, index: usize, field: Field) -> Result<&str, Problem> {
    let NameCollection::Available { rows } = collection else {
        return Err(field.problem(Reason::Unavailable));
    };
    let name = rows
        .get(index)
        .and_then(|row| row.name.as_deref())
        .filter(|name| !name.is_empty())
        .ok_or(field.problem(Reason::Unavailable))?;
    check_duplicate(collection, Some(index), name, field)?;
    Ok(name)
}

fn check_write_path(document: &YamlDocument, path: &YamlPath, field: Field) -> Result<(), Problem> {
    check_path(document, path, field)?;
    if document
        .node_kind(path)
        .is_some_and(|kind| kind != NodeKind::Scalar)
    {
        return Err(field.problem(Reason::Unavailable));
    }
    Ok(())
}

fn check_path(document: &YamlDocument, path: &YamlPath, field: Field) -> Result<(), Problem> {
    let mut parent = YamlPath::root();
    for segment in path.segments() {
        if !is_writable_node(document, &parent) {
            return Err(field.problem(Reason::Unavailable));
        }
        parent = match segment {
            PathSegment::Key(key) => parent.key(key),
            PathSegment::Index(index) => parent.index(*index),
        };
    }
    if !is_writable_node(document, &parent) {
        return Err(field.problem(Reason::Unavailable));
    }
    Ok(())
}

fn is_writable_node(document: &YamlDocument, path: &YamlPath) -> bool {
    !document.has_referenced_anchor(path)
        && !document.is_alias_or_tagged(path)
        && !document
            .keys(path)
            .is_some_and(|keys| keys.iter().any(|key| key == "<<"))
}

fn set(entry: EntryRef, key: &str, value: &str) -> Operation {
    Operation::SetField {
        entry,
        field: YamlPath::root().key(key),
        value: Scalar::String(value.to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{inspect::time::UnixTime, model::History};

    const INPUT: &str = "kind: Config\nclusters: [{name: lab, cluster: {server: https://lab.invalid}}]\nusers: [{name: viewer, user: {}}]\ncontexts:\n- name: here\n  context:\n    cluster: lab\n    user: absent # keep this\n    namespace: research\n    unknown: fictional-placeholder\ncurrent-context: here\n";

    #[test]
    fn create_and_clear_namespace_without_writing_a_default() {
        let mut history = History::new(Kubeconfig::parse(INPUT).unwrap(), 10);
        let create = plan(
            history.model(),
            None,
            &Draft {
                name: Some("literal  name".into()),
                server: Some(0),
                user: Some(0),
                namespace: Namespace::Keep,
            },
        )
        .unwrap();
        assert_eq!(create.index, 1);
        history.apply_group(&create.operations).unwrap();
        let contexts = history.model().view().contexts.as_ref().unwrap();
        let added = contexts.get(1).unwrap();
        assert_eq!(added.name.as_deref(), Some("literal  name"));
        assert_eq!(added.context.as_ref().unwrap().namespace, None);

        let update = plan(
            history.model(),
            Some(0),
            &Draft {
                namespace: Namespace::Remove,
                user: Some(0),
                name: Some("renamed".into()),
                ..Draft::default()
            },
        )
        .unwrap();
        history.apply_group(&update.operations).unwrap();
        let model = history.model();
        assert_eq!(model.view().current_context.as_deref(), Some("renamed"));
        let text = model.document().render();
        assert!(text.contains("viewer # keep this"));
        assert!(text.contains("unknown: fictional-placeholder"));
        assert!(!text.contains("namespace:"));
        assert!(history.undo().unwrap());
        assert!(history.undo().unwrap());
        assert_eq!(history.model().document().render(), INPUT);
    }

    #[test]
    fn set_current_requires_a_single_valid_context() {
        let original = Kubeconfig::parse(INPUT).unwrap();
        let mut history = History::new(original, 10);
        let errors = |history: &History| {
            crate::validation::validate(history.model(), &validation::Options::new(UnixTime(0)))
        };
        assert_eq!(
            set_current(history.model(), &errors(&history), 0).unwrap_err(),
            Field::Current.problem(Reason::Invalid)
        );
        let repair = plan(
            history.model(),
            Some(0),
            &Draft {
                user: Some(0),
                ..Draft::default()
            },
        )
        .unwrap();
        history.apply_group(&repair.operations).unwrap();
        assert_eq!(
            set_current(history.model(), &errors(&history), 0).unwrap(),
            None
        );

        let ambiguous = INPUT.replace(
            "users: [{name: viewer, user: {}}]",
            "users: [{name: absent, user: {}}, {name: absent, user: {}}]",
        );
        let model = Kubeconfig::parse(&ambiguous).unwrap();
        let findings = validation::validate(&model, &validation::Options::new(UnixTime(0)));
        assert!(!can_set_current(&model, &findings, 0));
        assert_eq!(
            plan(
                &model,
                Some(0),
                &Draft {
                    user: Some(1),
                    ..Draft::default()
                }
            )
            .unwrap_err(),
            Field::User.problem(Reason::Duplicate)
        );
    }

    #[test]
    fn field_edits_do_not_change_a_shared_yaml_anchor() {
        let shared = INPUT.replace(
            "user: absent # keep this",
            "user: &login absent # keep this",
        ) + "x-user: *login\n";
        let model = Kubeconfig::parse(&shared).unwrap();
        assert_eq!(
            plan(
                &model,
                Some(0),
                &Draft {
                    user: Some(0),
                    ..Draft::default()
                }
            )
            .unwrap_err(),
            Field::User.problem(Reason::Unavailable)
        );
        assert_eq!(model.document().render(), shared);
    }
}
