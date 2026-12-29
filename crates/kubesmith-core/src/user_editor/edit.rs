//! Translate a typed user draft into one history group.

use super::detail::{TEXT_FIELDS, field_at, guarded, protected, read_text};
use super::rows::{self, ArgumentEdit, EnvironmentEdit, ExtraEdit, GroupEdit, ProviderEdit};
use super::{Change, Field, Policy, Problem, Reason, Target, Value, existing};
use crate::inspect::{secrets, time::UnixTime};
use crate::model::{EntryKind, EntryRef, Kubeconfig, Operation, Refusal};
use crate::validation::{self, Diagnostic, Options, Severity};
use crate::yaml::{NodeKind, Scalar, YamlDocument, YamlPath};
use std::collections::BTreeMap;
use std::fmt;

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Draft {
    pub text: Vec<(Field, Change<String>)>,
    pub provide_cluster_info: Change<bool>,
    pub arguments: Change<Vec<ArgumentEdit>>,
    pub environment: Change<Vec<EnvironmentEdit>>,
    pub provider_config: Change<Vec<ProviderEdit>>,
    pub groups: Change<Vec<GroupEdit>>,
    pub user_extra: Change<Vec<ExtraEdit>>,
    pub clear_exec: bool,
    pub clear_provider: bool,
    /// Rebind imported mode metadata to the current revision after review.
    pub review_modes: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Effect {
    pub field: Field,
    pub row: Option<usize>,
}

#[derive(Clone, PartialEq, Eq)]
pub struct Plan {
    pub index: usize,
    pub operations: Vec<Operation>,
    pub effects: Vec<Effect>,
}

impl fmt::Debug for Plan {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("Plan")
            .field("index", &self.index)
            .field("effects", &self.effects)
            .finish_non_exhaustive()
    }
}

/// Check edits to the selected user before applying the group.
pub fn plan(
    model: &Kubeconfig,
    target: Target,
    draft: &Draft,
    now: UnixTime,
    browser: bool,
    policy: &Policy<'_>,
) -> Result<Plan, Problem> {
    let count = model
        .names()
        .users
        .count()
        .ok_or_else(|| Field::User.problem(Reason::Unavailable))?;
    let (index, old_name) = match target {
        Target::New => (count, None),
        Target::Existing(index) => (index, existing(model, index)?.name.as_deref()),
    };
    let mut group = Plan {
        index,
        operations: vec![],
        effects: vec![],
    };
    let mut text = BTreeMap::new();
    for (field, change) in &draft.text {
        if !TEXT_FIELDS.contains(field) {
            return Err(field.problem(Reason::Invalid));
        }
        if text.insert(*field, change.clone()).is_some() {
            return Err(field.problem(Reason::Duplicate));
        }
    }
    group.name(
        model,
        target,
        old_name,
        text.remove(&Field::Name).unwrap_or_default(),
    )?;
    let document = model.document();
    automatic_removals(&mut group, draft, document, &mut text)?;
    for (field, change) in text {
        group.field(document, field, change, browser)?;
    }
    if !group.removes(Field::Exec) {
        group.provide_cluster_info(document, draft.provide_cluster_info)?;
    }
    rows::lists(&mut group, model, draft, browser, policy)?;
    if group.operations.is_empty() {
        return Ok(group);
    }
    let mut candidate = model.clone();
    for operation in &group.operations {
        if let Err(refusal) = candidate.apply(operation) {
            return Err(problem_for(index, operation, &refusal));
        }
    }
    let checks = Options::new(now);
    let before = validation::validate(model, &checks);
    let after = validation::validate(&candidate, &checks);
    if let Some(diagnostic) = group.introduced_errors(model, &before, &after).first() {
        let field = field_at(index, &diagnostic.path).map_or(Field::User, |pair| pair.0);
        return Err(field.problem(Reason::Invalid));
    }
    Ok(group)
}

impl Plan {
    /// Compare errors with the original input to this plan.
    ///
    /// A rename changes only the matching display name on errors at the selected user path.
    /// The caller checks the scoped revision and validates a candidate made by this plan.
    pub fn introduced_errors(
        &self,
        original: &Kubeconfig,
        before: &[Diagnostic],
        after: &[Diagnostic],
    ) -> Vec<Diagnostic> {
        let old_name = original
            .view()
            .users
            .as_deref()
            .and_then(|users| users.get(self.index))
            .and_then(|user| user.name.as_deref());
        let rename = self
            .operations
            .iter()
            .find_map(|operation| match operation {
                Operation::RenameEntry { entry, to } if *entry == self.entry() => Some(to.as_str()),
                _ => None,
            });
        let path = super::item_path(self.index);
        let mut remaining = before
            .iter()
            .filter(|item| item.severity == Severity::Error)
            .cloned()
            .collect::<Vec<_>>();
        if let Some((old_name, new_name)) = old_name.zip(rename) {
            for diagnostic in &mut remaining {
                if diagnostic.path.segments().starts_with(path.segments()) {
                    for (key, value) in &mut diagnostic.args {
                        if *key == "user" && value == old_name {
                            new_name.clone_into(value);
                        }
                    }
                }
            }
        }
        after
            .iter()
            .filter(|item| item.severity == Severity::Error)
            .filter_map(|item| {
                if let Some(position) = remaining.iter().position(|old| old == item) {
                    remaining.swap_remove(position);
                    None
                } else {
                    Some(item.clone())
                }
            })
            .collect()
    }

    fn entry(&self) -> EntryRef {
        EntryRef {
            kind: EntryKind::User,
            index: self.index,
        }
    }

    pub(super) fn set_relative(&mut self, field: YamlPath, value: Scalar) {
        self.operations.push(Operation::SetField {
            entry: self.entry(),
            field,
            value,
        });
    }

    pub(super) fn removes(&self, field: Field) -> bool {
        let path = field.relative();
        self.operations.iter().any(
            |operation| matches!(operation, Operation::RemoveField { field, .. } if field == &path),
        )
    }

    pub(super) fn remove_relative(&mut self, field: YamlPath) {
        self.operations.push(Operation::RemoveField {
            entry: self.entry(),
            field,
        });
    }

    pub(super) fn effect(&mut self, field: Field, row: Option<usize>) {
        let effect = Effect { field, row };
        if !self.effects.contains(&effect) {
            self.effects.push(effect);
        }
    }

    pub(super) fn remove_collection(
        &mut self,
        document: &YamlDocument,
        field: Field,
    ) -> Result<(), Problem> {
        self.remove_path(document, field, &field.path(self.index))
    }

    pub(super) fn remove_path(
        &mut self,
        document: &YamlDocument,
        field: Field,
        path: &YamlPath,
    ) -> Result<(), Problem> {
        if guarded(document, path) || document.has_anchor(path) {
            return Err(field.problem(Reason::Unavailable));
        }
        if document.node_kind(path).is_some() {
            let mut relative = YamlPath::root();
            let prefix = Field::User.path(self.index);
            let segments = path
                .segments()
                .strip_prefix(prefix.segments())
                .ok_or_else(|| field.problem(Reason::Unavailable))?;
            for segment in segments {
                relative = match segment {
                    crate::yaml::PathSegment::Key(key) => relative.key(key),
                    crate::yaml::PathSegment::Index(index) => relative.index(*index),
                };
            }
            self.remove_relative(relative);
        }
        Ok(())
    }

    fn name(
        &mut self,
        model: &Kubeconfig,
        target: Target,
        old: Option<&str>,
        change: Change<String>,
    ) -> Result<(), Problem> {
        let field = Field::Name;
        let name = match change {
            Change::Keep if target != Target::New => return Ok(()),
            Change::Set(name) if old == Some(&name) => return Ok(()),
            Change::Set(name) if !name.trim().is_empty() => name,
            _ => return Err(field.problem(Reason::Required)),
        };
        if !rows::valid_value(&name) {
            return Err(field.problem(Reason::Invalid));
        }
        if model
            .view()
            .users
            .iter()
            .flatten()
            .any(|other| other.name.as_ref() == Some(&name))
        {
            return Err(field.problem(Reason::Duplicate));
        }
        let doc = model.document();
        let operation = if target == Target::New {
            let path = YamlPath::root().key("users");
            if guarded(doc, &path)
                || model.view().users.is_some() && doc.node_kind(&path) != Some(NodeKind::Sequence)
            {
                return Err(Field::User.problem(Reason::Unavailable));
            }
            Operation::AddEntry {
                kind: EntryKind::User,
                name,
            }
        } else {
            let entry = self.entry();
            check_scalar(doc, field, &field.path(self.index))?;
            for reference in model
                .dangling_references(entry)
                .map_err(|_| field.problem(Reason::Unavailable))?
            {
                check_scalar(doc, field, &reference)?;
            }
            Operation::RenameEntry { entry, to: name }
        };
        self.operations.push(operation);
        Ok(())
    }

    fn field(
        &mut self,
        document: &YamlDocument,
        field: Field,
        change: Change<String>,
        browser: bool,
    ) -> Result<(), Problem> {
        if matches!(change, Change::Keep) {
            return Ok(());
        }
        let path = field.path(self.index);
        check_scalar(document, field, &path)?;
        let original = read_text(document, &path);
        let value = match change {
            Change::Set(value) if original == Value::Present(value.clone()) => return Ok(()),
            Change::Set(value) if rows::valid_value(&value) && !secrets::is_placeholder(&value) => {
                valid_text_field(field, &value)?;
                self.set_relative(field.relative(), Scalar::String(value));
                true
            }
            Change::Set(_) => return Err(field.problem(Reason::Invalid)),
            Change::Remove if document.node_kind(&path).is_some() => {
                self.remove_relative(field.relative());
                true
            }
            _ => false,
        };
        if value
            && match original {
                Value::Present(old) => protected(field, &old, browser),
                Value::Invalid | Value::Protected => true,
                Value::Absent => false,
            }
        {
            self.effect(field, None);
        }
        Ok(())
    }

    fn provide_cluster_info(
        &mut self,
        document: &YamlDocument,
        change: Change<bool>,
    ) -> Result<(), Problem> {
        let field = Field::ExecProvideClusterInfo;
        let path = field.path(self.index);
        if change != Change::Keep {
            check_scalar(document, field, &path)?;
        }
        match change {
            Change::Set(value) if document.scalar(&path) != Some(Scalar::Bool(value)) => {
                self.set_relative(field.relative(), Scalar::Bool(value));
            }
            Change::Remove if document.node_kind(&path).is_some() => {
                self.remove_relative(field.relative())
            }
            _ => {}
        }
        Ok(())
    }
}

fn valid_text_field(field: Field, value: &str) -> Result<(), Problem> {
    match field {
        Field::ExecCommand | Field::ProviderName | Field::ExecApiVersion
            if value.trim().is_empty() =>
        {
            Err(field.problem(Reason::Required))
        }
        Field::ExecApiVersion
            if !matches!(
                value,
                "client.authentication.k8s.io/v1" | "client.authentication.k8s.io/v1beta1"
            ) =>
        {
            Err(field.problem(Reason::Invalid))
        }
        Field::ExecInteractiveMode if !matches!(value, "Never" | "IfAvailable" | "Always") => {
            Err(field.problem(Reason::Invalid))
        }
        _ => Ok(()),
    }
}

fn check_scalar(document: &YamlDocument, field: Field, path: &YamlPath) -> Result<(), Problem> {
    if guarded(document, path)
        || document
            .node_kind(path)
            .is_some_and(|kind| kind != NodeKind::Scalar)
    {
        return Err(field.problem(Reason::Unavailable));
    }
    Ok(())
}

fn automatic_removals(
    plan: &mut Plan,
    draft: &Draft,
    doc: &YamlDocument,
    text: &mut BTreeMap<Field, Change<String>>,
) -> Result<(), Problem> {
    use Field::*;
    let set = |text: &BTreeMap<_, _>, field| matches!(text.get(&field), Some(Change::Set(value)) if !String::is_empty(value));
    let index = plan.index;
    let stored = |field: Field| doc.node_kind(&field.path(index)).is_some();
    for (path, data) in [
        (ClientCertificate, ClientCertificateData),
        (ClientKey, ClientKeyData),
    ] {
        let change_path = set(text, path);
        let change_data = set(text, data);
        if change_path && change_data {
            return Err(data.problem(Reason::Conflict));
        }
        if change_path && stored(data) {
            text.insert(data, Change::Remove);
            plan.effect(data, None);
        }
        if change_data && stored(path) {
            text.insert(path, Change::Remove);
            plan.effect(path, None);
        }
    }

    let token = set(text, Token);
    let basic = set(text, Username) || set(text, Password);
    if token && basic {
        return Err(Token.problem(Reason::Conflict));
    }
    if token {
        for field in [Username, Password]
            .into_iter()
            .filter(|field| stored(*field))
        {
            text.insert(field, Change::Remove);
            plan.effect(field, None);
        }
    } else if basic && stored(Token) {
        text.insert(Token, Change::Remove);
        plan.effect(Token, None);
    }

    let exec = [
        ExecCommand,
        ExecApiVersion,
        ExecInteractiveMode,
        ExecInstallHint,
    ]
    .into_iter()
    .any(|field| set(text, field))
        || matches!(draft.provide_cluster_info, Change::Set(_))
        || matches!(draft.arguments, Change::Set(_))
        || matches!(draft.environment, Change::Set(_));
    let provider = set(text, ProviderName) || matches!(draft.provider_config, Change::Set(_));
    if exec && provider || draft.clear_exec && exec || draft.clear_provider && provider {
        return Err(Exec.problem(Reason::Conflict));
    }
    if ((provider && stored(Exec)) || draft.clear_exec) && stored(Exec) {
        plan.effect(Exec, None);
        plan.remove_collection(doc, Exec)?;
        text.retain(|field, _| field.parent() != Some("exec"));
    }
    if ((exec && stored(Provider)) || draft.clear_provider) && stored(Provider) {
        plan.effect(Provider, None);
        plan.remove_collection(doc, Provider)?;
        text.retain(|field, _| field.parent() != Some("auth-provider"));
    }
    Ok(())
}

fn problem_for(index: usize, operation: &Operation, refusal: &Refusal) -> Problem {
    let field = match operation {
        Operation::SetField { field, .. } | Operation::RemoveField { field, .. } => {
            let mut path = Field::User.path(index);
            for segment in field.segments() {
                path = match segment {
                    crate::yaml::PathSegment::Key(key) => path.key(key),
                    crate::yaml::PathSegment::Index(index) => path.index(*index),
                };
            }
            field_at(index, &path).map_or(Field::User, |pair| pair.0)
        }
        Operation::AddEntry { .. } | Operation::RenameEntry { .. } => Field::Name,
        _ => Field::User,
    };
    let reason = match refusal {
        Refusal::EmptyName => Reason::Required,
        Refusal::NameInUse { .. } | Refusal::ItemNameInUse { .. } => Reason::Duplicate,
        Refusal::MissingItem { .. }
        | Refusal::MissingEntry(_)
        | Refusal::Edit(_)
        | Refusal::NoEffect => Reason::Unavailable,
        _ => Reason::Invalid,
    };
    field.problem(reason)
}
