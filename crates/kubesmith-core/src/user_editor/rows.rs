//! Keep original row identities while planning list edits.

use super::detail::{argument_values, guarded, path_value, read_text};
use super::edit::Plan;
use super::{Change, Field, Policy, Problem, Reason, Value};
use crate::inspect::secrets::{SecretPart, secret_parts};
use crate::model::{ItemValue, Kubeconfig, ListRef, Operation, Secret, UserMap};
use crate::yaml::{NodeKind, Scalar, YamlDocument, YamlPath};
use std::collections::BTreeSet;

mod modes;
pub(super) use modes::current_modes;
pub(crate) use modes::secret_arguments;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Automatic,
    Text,
    Secret,
}

impl Mode {
    pub fn is_secret(self) -> bool {
        self == Self::Secret
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ArgumentEdit {
    pub original: Option<usize>,
    pub value: Change<String>,
    pub mode: Change<Mode>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct EnvironmentEdit {
    pub original: Option<usize>,
    pub name: Change<String>,
    pub value: Change<String>,
    pub mode: Change<Mode>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct GroupEdit {
    pub original: Option<usize>,
    pub value: Change<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ProviderEdit {
    pub original: Option<usize>,
    pub name: Change<String>,
    pub value: Change<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ExtraEdit {
    pub original: Option<usize>,
    pub name: Change<String>,
    pub values: Change<Vec<GroupEdit>>,
}

pub(super) fn arg_parts(values: &[Option<String>], policy: &Policy<'_>) -> Vec<Option<SecretPart>> {
    let Some(patterns) = policy.argument_patterns else {
        return vec![Some(SecretPart::Whole); values.len()];
    };
    let mut parts = vec![None; values.len()];
    for secret in secret_parts(values.iter().map(Option::as_deref), patterns) {
        parts[secret.index] = Some(secret.part);
    }
    parts
}

pub(super) fn argument_part(automatic: Option<&SecretPart>, mode: Mode) -> Option<&SecretPart> {
    automatic.or(mode.is_secret().then_some(&SecretPart::Whole))
}

struct Sequence {
    list: ListRef,
    layout: Vec<Option<usize>>,
}

impl Sequence {
    fn new(
        plan: &mut Plan,
        document: &YamlDocument,
        field: Field,
        path: &YamlPath,
        list: ListRef,
        desired: impl Iterator<Item = Option<usize>>,
        mut removed: impl FnMut(&mut Plan, usize),
    ) -> Result<Self, Problem> {
        let count = list_count(document, field, path)?;
        let mut kept = BTreeSet::new();
        for row in desired.flatten() {
            if row >= count {
                return Err(field.problem(Reason::Unavailable));
            }
            if !kept.insert(row) {
                return Err(field.problem(Reason::Duplicate));
            }
        }
        let mut layout = (0..count).map(Some).collect::<Vec<_>>();
        for row in (0..count).rev().filter(|row| !kept.contains(row)) {
            if guarded(document, &path.clone().index(row)) {
                return Err(field.problem(Reason::Unavailable));
            }
            removed(plan, row);
            layout.remove(row);
            plan.operations.push(Operation::RemoveItem {
                list: list.clone(),
                index: row,
            });
        }
        Ok(Self { list, layout })
    }

    fn keep(
        &mut self,
        plan: &mut Plan,
        field: Field,
        source: usize,
        target: usize,
    ) -> Result<(), Problem> {
        let from = self
            .layout
            .iter()
            .position(|row| *row == Some(source))
            .ok_or_else(|| field.problem(Reason::Unavailable))?;
        if from != target {
            let item = self.layout.remove(from);
            self.layout.insert(target, item);
            plan.operations.push(Operation::MoveItem {
                list: self.list.clone(),
                from,
                to: target,
            });
        }
        Ok(())
    }

    fn insert(&mut self, plan: &mut Plan, target: usize, value: ItemValue) {
        self.layout.insert(target, None);
        plan.operations.push(Operation::InsertItem {
            list: self.list.clone(),
            index: target,
            value,
        });
    }

    fn set(&self, plan: &mut Plan, target: usize, value: ItemValue) {
        plan.operations.push(Operation::SetItem {
            list: self.list.clone(),
            index: target,
            value,
        });
    }
}

pub(super) fn list_count(
    document: &YamlDocument,
    field: Field,
    path: &YamlPath,
) -> Result<usize, Problem> {
    if guarded(document, path) {
        return Err(field.problem(Reason::Unavailable));
    }
    match document.node_kind(path) {
        Some(NodeKind::Sequence) => Ok(document.child_count(path).unwrap_or_default()),
        None => Ok(0),
        Some(NodeKind::Scalar) if document.scalar(path).is_none() => Ok(0),
        _ => Err(field.problem(Reason::Unavailable)),
    }
}

fn present(value: Value<String>) -> Option<String> {
    match value {
        Value::Present(value) => Some(value),
        _ => None,
    }
}

fn new_text(field: Field, value: &Change<String>) -> Result<String, Problem> {
    match value {
        Change::Set(value) if valid_value(value) => Ok(value.clone()),
        Change::Set(_) => Err(field.problem(Reason::Invalid)),
        _ => Err(field.problem(Reason::Required)),
    }
}

pub(super) fn valid_value(value: &str) -> bool {
    !value.contains(char::is_control) && !matches!(value, "<masked>" | "<redacted>")
}

fn row_mode(field: Field, mode: Change<Mode>, original: Mode) -> Result<Mode, Problem> {
    match mode {
        Change::Keep => Ok(original),
        Change::Set(mode) => Ok(mode),
        Change::Remove => Err(field.problem(Reason::Invalid)),
    }
}

pub(super) fn lists(
    plan: &mut Plan,
    model: &Kubeconfig,
    draft: &super::Draft,
    browser: bool,
    policy: &Policy<'_>,
) -> Result<(), Problem> {
    let document = model.document();
    let modes = current_modes(model, plan.index, policy);
    let review = draft.review_modes;
    let (revised_args, revised_env) = if plan.removes(Field::Exec) {
        (None, None)
    } else {
        let revised_args = arguments(
            plan,
            document,
            &draft.arguments,
            browser,
            policy,
            &modes,
            review,
        )?;
        let revised_env = environment(
            plan,
            document,
            &draft.environment,
            browser,
            policy,
            &modes,
            review,
        )?;
        (revised_args, revised_env)
    };
    modes::record(plan, model, modes, revised_args, revised_env, review)?;
    groups(
        plan,
        document,
        Field::ImpersonateGroups,
        &Field::ImpersonateGroups.path(plan.index),
        ListRef::ImpersonateGroups { user: plan.index },
        &draft.groups,
    )?;
    if !plan.removes(Field::Provider) {
        provider(plan, document, &draft.provider_config)?;
    }
    extra(plan, document, &draft.user_extra)
}

fn arguments(
    plan: &mut Plan,
    document: &YamlDocument,
    change: &Change<Vec<ArgumentEdit>>,
    browser: bool,
    policy: &Policy<'_>,
    modes: &modes::Modes,
    review: bool,
) -> Result<Option<Vec<Mode>>, Problem> {
    let field = Field::ExecArguments;
    let path = field.path(plan.index);
    let old = argument_values(document, &path);
    let old_parts = arg_parts(&old, policy);
    let hide = |row: usize| {
        modes.hide_arguments() && !review
            || modes.argument(row).is_secret()
            || old_parts.get(row).is_none_or(Option::is_some)
            || browser
                && old
                    .get(row)
                    .is_some_and(|s| s.as_ref().is_some_and(|s| path_value(s)))
    };
    let edits = match change {
        Change::Keep => return Ok(None),
        Change::Set(rows) => rows,
        Change::Remove => {
            if (0..old.len()).any(hide) {
                plan.effect(field, None);
            }
            plan.remove_collection(document, field)?;
            return Ok(Some(vec![]));
        }
    };
    if modes.hide_arguments()
        && !review
        && edits.iter().enumerate().any(|(i, row)| {
            row.original != Some(i) || row.mode != Change::Keep || row.value != Change::Keep
        })
    {
        return Err(field.problem(Reason::Conflict));
    }
    let mut sequence = Sequence::new(
        plan,
        document,
        field,
        &path,
        ListRef::ExecArgs { user: plan.index },
        edits.iter().map(|row| row.original),
        |plan, row| {
            if hide(row) {
                plan.effect(field, Some(row));
            }
        },
    )?;
    let mut next = Vec::with_capacity(edits.len());
    let mut next_modes = Vec::with_capacity(edits.len());
    for (row, edit) in edits.iter().enumerate() {
        let mode = row_mode(
            field,
            edit.mode,
            edit.original.map_or(Mode::Automatic, |i| modes.argument(i)),
        )?;
        let value = match edit.original {
            None => {
                let value = new_text(field, &edit.value)?;
                sequence.insert(plan, row, ItemValue::String(value.clone()));
                Some(value)
            }
            Some(source) => {
                sequence.keep(plan, field, source, row)?;
                let value = old.get(source).cloned().flatten();
                match &edit.value {
                    Change::Keep => value,
                    Change::Set(text) => {
                        check_row_value(document, &path.clone().index(source), field, text)?;
                        if value.as_ref() != Some(text) {
                            if hide(source) {
                                plan.effect(field, Some(source));
                            }
                            sequence.set(plan, row, ItemValue::String(text.clone()));
                        }
                        Some(text.clone())
                    }
                    Change::Remove => return Err(field.problem(Reason::Invalid)),
                }
            }
        };
        next.push(value);
        next_modes.push(mode);
    }
    let next_parts = arg_parts(&next, policy);
    for (index, edit) in edits.iter().enumerate() {
        if let Some(value) = next[index].as_deref()
            && edit.original.and_then(|source| old[source].as_deref()) != Some(value)
            && argument_is_mask(value, next_parts[index].as_ref(), next_modes[index])
        {
            return Err(field.problem(Reason::Invalid));
        }
        let Some(source) = edit.original else {
            continue;
        };
        let Some(previous) = old.get(source).and_then(Option::as_deref) else {
            continue;
        };
        let Some(current) = next[index].as_deref() else {
            continue;
        };
        if !hide(source) || browser && path_value(current) {
            continue;
        }
        let visible = match argument_part(next_parts[index].as_ref(), next_modes[index]) {
            Some(SecretPart::Whole) => "",
            Some(SecretPart::Range(range)) => &current[..range.start],
            None => current,
        };
        let old_secret = match old_parts.get(source).and_then(Option::as_ref) {
            Some(SecretPart::Range(range)) => &previous[range.clone()],
            _ => previous,
        };
        if !old_secret.is_empty() && visible.contains(old_secret) {
            return Err(field.problem(Reason::Conflict));
        }
    }
    Ok(Some(next_modes))
}

fn argument_is_mask(value: &str, part: Option<&SecretPart>, mode: Mode) -> bool {
    let placeholder = |text| matches!(text, "<masked>" | "<redacted>");
    match part {
        Some(SecretPart::Range(range)) if placeholder(&value[range.clone()]) => return true,
        Some(SecretPart::Whole) if placeholder(value) => return true,
        _ => {}
    }
    mode.is_secret()
        && value.starts_with('-')
        && value
            .split_once('=')
            .is_some_and(|(_, tail)| placeholder(tail))
}

fn environment(
    plan: &mut Plan,
    document: &YamlDocument,
    change: &Change<Vec<EnvironmentEdit>>,
    browser: bool,
    policy: &Policy<'_>,
    modes: &modes::Modes,
    review: bool,
) -> Result<Option<Vec<Mode>>, Problem> {
    let field = Field::ExecEnvironment;
    let path = field.path(plan.index);
    let edits = match change {
        Change::Keep => return Ok(None),
        Change::Set(rows) => rows,
        Change::Remove => {
            if list_count(document, field, &path)? > 0 {
                plan.effect(field, None);
            }
            plan.remove_collection(document, field)?;
            return Ok(Some(vec![]));
        }
    };
    if modes.hide_environment()
        && !review
        && edits.iter().enumerate().any(|(i, row)| {
            row.original != Some(i)
                || row.mode != Change::Keep
                || row.name != Change::Keep
                || row.value != Change::Keep
        })
    {
        return Err(field.problem(Reason::Conflict));
    }
    let mut sequence = Sequence::new(
        plan,
        document,
        field,
        &path,
        ListRef::ExecEnv { user: plan.index },
        edits.iter().map(|row| row.original),
        |plan, row| plan.effect(field, Some(row)),
    )?;
    let mut next_modes = Vec::with_capacity(edits.len());
    for (row, edit) in edits.iter().enumerate() {
        let mode = row_mode(
            field,
            edit.mode,
            edit.original
                .map_or(Mode::Automatic, |i| modes.environment(i)),
        )?;
        next_modes.push(mode);
        let Some(source) = edit.original else {
            let name = new_text(field, &edit.name)?;
            check_name(field, &name)?;
            let value = Secret::new(new_text(field, &edit.value)?);
            sequence.insert(plan, row, ItemValue::EnvVar { name, value });
            continue;
        };
        let original = path.clone().index(source);
        sequence.keep(plan, field, source, row)?;
        if edit.name == Change::Keep && edit.value == Change::Keep && edit.mode == Change::Keep {
            continue;
        }
        if guarded(document, &original) || document.node_kind(&original) != Some(NodeKind::Mapping)
        {
            return Err(field.problem(Reason::Unavailable));
        }
        let name_path = original.clone().key("name");
        let value_path = original.key("value");
        let previous_name = present(read_text(document, &name_path));
        let previous_value = present(read_text(document, &value_path));
        let old_mode = modes.environment(source);
        let old_secret = old_mode.is_secret()
            || modes.hide_environment() && !review
            || previous_name
                .as_deref()
                .is_none_or(|name| policy.environment_is_secret(name))
            || browser && previous_value.as_deref().is_some_and(path_value);
        let name = match &edit.name {
            Change::Set(text) => {
                check_name(field, text)?;
                check_row_value(document, &name_path, field, text)?;
                if previous_name.as_ref() != Some(text) {
                    plan.set_relative(
                        field.relative().index(row).key("name"),
                        Scalar::String(text.clone()),
                    );
                }
                Some(text.as_str())
            }
            Change::Keep => previous_name.as_deref(),
            Change::Remove => return Err(field.problem(Reason::Required)),
        };
        let value = match &edit.value {
            Change::Set(text) => {
                check_row_value(document, &value_path, field, text)?;
                if previous_value.as_ref() != Some(text) {
                    if document.node_kind(&value_path).is_some() {
                        plan.effect(field, Some(source));
                    }
                    plan.set_relative(
                        field.relative().index(row).key("value"),
                        Scalar::String(text.clone()),
                    );
                }
                Some(text.as_str())
            }
            Change::Keep => previous_value.as_deref(),
            Change::Remove => {
                if document.node_kind(&value_path).is_some() {
                    if guarded(document, &value_path) || document.has_anchor(&value_path) {
                        return Err(field.problem(Reason::Unavailable));
                    }
                    plan.effect(field, Some(source));
                    plan.remove_relative(field.relative().index(row).key("value"));
                }
                None
            }
        };
        let new_secret = mode.is_secret()
            || name.is_none_or(|name| policy.environment_is_secret(name))
            || browser && value.is_some_and(path_value);
        if old_secret
            && !new_secret
            && previous_value
                .as_deref()
                .is_some_and(|old| !old.is_empty() && value.is_some_and(|s| s.contains(old)))
        {
            return Err(field.problem(Reason::Conflict));
        }
    }
    Ok(Some(next_modes))
}

fn check_name(field: Field, key: &str) -> Result<(), Problem> {
    if key.trim().is_empty() {
        return Err(field.problem(Reason::Required));
    }
    if !valid_value(key) || key == "<<" || field == Field::ExecEnvironment && key.contains('=') {
        return Err(field.problem(Reason::Invalid));
    }
    Ok(())
}

fn check_row_value(
    document: &YamlDocument,
    path: &YamlPath,
    field: Field,
    value: &str,
) -> Result<(), Problem> {
    if !valid_value(value) {
        return Err(field.problem(Reason::Invalid));
    }
    if guarded(document, path)
        || document
            .node_kind(path)
            .is_some_and(|kind| kind != NodeKind::Scalar)
    {
        return Err(field.problem(Reason::Unavailable));
    }
    Ok(())
}

fn groups(
    plan: &mut Plan,
    document: &YamlDocument,
    field: Field,
    path: &YamlPath,
    list: ListRef,
    change: &Change<Vec<GroupEdit>>,
) -> Result<(), Problem> {
    let rows = match change {
        Change::Keep => return Ok(()),
        Change::Set(rows) => rows,
        Change::Remove => return plan.remove_path(document, field, path),
    };
    let mut sequence = Sequence::new(
        plan,
        document,
        field,
        path,
        list,
        rows.iter().map(|row| row.original),
        |_, _| {},
    )?;
    for (index, row) in rows.iter().enumerate() {
        if let Some(source) = row.original {
            sequence.keep(plan, field, source, index)?;
            match &row.value {
                Change::Keep => {}
                Change::Set(text) => {
                    let path = path.clone().index(source);
                    check_row_value(document, &path, field, text)?;
                    if read_text(document, &path) != Value::Present(text.clone()) {
                        sequence.set(plan, index, ItemValue::String(text.clone()));
                    }
                }
                Change::Remove => return Err(field.problem(Reason::Invalid)),
            }
        } else {
            let value = new_text(field, &row.value)?;
            sequence.insert(plan, index, ItemValue::String(value));
        }
    }
    Ok(())
}

fn keys(document: &YamlDocument, field: Field, path: &YamlPath) -> Result<Vec<String>, Problem> {
    if guarded(document, path) {
        return Err(field.problem(Reason::Unavailable));
    }
    match document.keys(path) {
        Some(keys) if keys.iter().all(|key| key != "<<") => Ok(keys),
        None if document.node_kind(path).is_none() => Ok(vec![]),
        None if document.node_kind(path) == Some(NodeKind::Scalar)
            && document.scalar(path).is_none() =>
        {
            Ok(vec![])
        }
        _ => Err(field.problem(Reason::Unavailable)),
    }
}

fn map_keys<'a>(
    field: Field,
    old: &'a [String],
    edits: impl Iterator<Item = (Option<usize>, &'a Change<String>)>,
) -> Result<(BTreeSet<usize>, Vec<&'a str>), Problem> {
    let mut sources = BTreeSet::new();
    let mut names = BTreeSet::new();
    let mut next = Vec::new();
    for (original, change) in edits {
        if let Some(index) = original {
            if index >= old.len() {
                return Err(field.problem(Reason::Unavailable));
            }
            if !sources.insert(index) {
                return Err(field.problem(Reason::Duplicate));
            }
        }
        let name = match change {
            Change::Keep => original
                .and_then(|i| old.get(i))
                .ok_or_else(|| field.problem(Reason::Required))?,
            Change::Set(name) => {
                check_name(field, name)?;
                name
            }
            Change::Remove => return Err(field.problem(Reason::Invalid)),
        };
        if !names.insert(name) {
            return Err(field.problem(Reason::Duplicate));
        }
        next.push(name.as_str());
    }
    Ok((sources, next))
}

fn provider(
    plan: &mut Plan,
    document: &YamlDocument,
    change: &Change<Vec<ProviderEdit>>,
) -> Result<(), Problem> {
    let field = Field::ProviderConfig;
    let path = field.path(plan.index);
    let rows = match change {
        Change::Keep => return Ok(()),
        Change::Remove => {
            if document.node_kind(&path).is_some() {
                plan.effect(field, None);
            }
            return plan.remove_collection(document, field);
        }
        Change::Set(rows) => rows,
    };
    let old = keys(document, field, &path)?;
    let (sources, names) = map_keys(
        field,
        &old,
        rows.iter().map(|row| (row.original, &row.name)),
    )?;
    remove_keys(plan, document, field, &path, &old, &sources, true)?;
    for (name, row) in names.into_iter().zip(rows) {
        if let Some(source) = row.original {
            let key = &old[source];
            let original = path.clone().key(key);
            rename_key(
                plan,
                document,
                field,
                UserMap::ProviderConfig,
                &original,
                key,
                name,
            )?;
            match &row.value {
                Change::Keep => {}
                Change::Set(text) => {
                    check_row_value(document, &original, field, text)?;
                    if read_text(document, &original) != Value::Present(text.clone()) {
                        plan.effect(field, Some(source));
                        plan.set_relative(field.relative().key(name), Scalar::String(text.clone()));
                    }
                }
                Change::Remove => return Err(field.problem(Reason::Invalid)),
            }
        } else {
            let value = new_text(field, &row.value)?;
            plan.set_relative(field.relative().key(name), Scalar::String(value));
        }
    }
    Ok(())
}

fn extra(
    plan: &mut Plan,
    document: &YamlDocument,
    change: &Change<Vec<ExtraEdit>>,
) -> Result<(), Problem> {
    let field = Field::ImpersonateExtra;
    let path = field.path(plan.index);
    let rows = match change {
        Change::Keep => return Ok(()),
        Change::Remove => return plan.remove_collection(document, field),
        Change::Set(rows) => rows,
    };
    let old = keys(document, field, &path)?;
    let (sources, names) = map_keys(
        field,
        &old,
        rows.iter().map(|row| (row.original, &row.name)),
    )?;
    remove_keys(plan, document, field, &path, &old, &sources, false)?;
    for (name, row) in names.into_iter().zip(rows) {
        let source_key = if let Some(source) = row.original {
            &old[source]
        } else if matches!(&row.values, Change::Set(values) if !values.is_empty()) {
            name
        } else {
            return Err(field.problem(Reason::Required));
        };
        if row.values == Change::Remove {
            return Err(field.problem(Reason::Invalid));
        }
        let original = path.clone().key(source_key);
        rename_key(
            plan,
            document,
            field,
            UserMap::ImpersonateExtra,
            &original,
            source_key,
            name,
        )?;
        groups(
            plan,
            document,
            field,
            &original,
            ListRef::ImpersonateUserExtra {
                user: plan.index,
                key: name.to_owned(),
            },
            &row.values,
        )?;
    }
    Ok(())
}

fn remove_keys(
    plan: &mut Plan,
    document: &YamlDocument,
    field: Field,
    path: &YamlPath,
    old: &[String],
    sources: &BTreeSet<usize>,
    protected: bool,
) -> Result<(), Problem> {
    for (index, key) in old.iter().enumerate() {
        if sources.contains(&index) {
            continue;
        }
        let item = path.clone().key(key);
        if guarded(document, &item) || document.has_anchor(&item) {
            return Err(field.problem(Reason::Unavailable));
        }
        if protected {
            plan.effect(field, Some(index));
        }
        plan.remove_relative(field.relative().key(key));
    }
    Ok(())
}

fn rename_key(
    plan: &mut Plan,
    document: &YamlDocument,
    field: Field,
    map: UserMap,
    original: &YamlPath,
    from: &str,
    to: &str,
) -> Result<(), Problem> {
    if from != to {
        if guarded(document, original) || document.has_anchor(original) {
            return Err(field.problem(Reason::Unavailable));
        }
        plan.operations.push(Operation::RenameUserKey {
            user: plan.index,
            map,
            from: from.to_owned(),
            to: to.to_owned(),
        });
    }
    Ok(())
}
