//! Store mode choices without storing credentials or their fingerprints.

use super::{Mode, list_count};
use crate::model::{
    EntryKind, EntryRef, ExtensionOwner, ItemValue, Kubeconfig, ListRef, NamedExtension, Operation,
    Value,
};
use crate::user_editor::detail::guarded;
use crate::user_editor::{Field, Plan, Policy, Problem, Reason};
use crate::yaml::{Scalar, YamlPath};

const ANNOTATION: &str = "kubesmith.pro.mihalych/exec-value-types";
const VERSION: &str = "1";

#[derive(Default)]
pub(in crate::user_editor) struct Modes {
    extension: Option<usize>,
    well_formed: bool,
    arguments: Vec<Mode>,
    environment: Vec<Mode>,
    hide_arguments: bool,
    hide_environment: bool,
}

impl Modes {
    pub(in crate::user_editor) fn argument(&self, index: usize) -> Mode {
        self.arguments.get(index).copied().unwrap_or_default()
    }

    pub(in crate::user_editor) fn environment(&self, index: usize) -> Mode {
        self.environment.get(index).copied().unwrap_or_default()
    }

    pub(in crate::user_editor) fn hide_arguments(&self) -> bool {
        self.hide_arguments
    }

    pub(in crate::user_editor) fn hide_environment(&self) -> bool {
        self.hide_environment
    }
}

fn from_extension(
    extension: &NamedExtension,
    args: usize,
    env: usize,
) -> Option<(Vec<Mode>, Vec<Mode>)> {
    let Value::Mapping(fields) = extension.extension.as_ref()? else {
        return None;
    };
    let get = |key| {
        fields
            .iter()
            .find(|(name, _)| name == key)
            .and_then(|(_, value)| match value {
                Value::String(value) => Some(value.as_str()),
                _ => None,
            })
    };
    if fields.len() != 3 || get("version")? != VERSION {
        return None;
    }
    let a = decode(get("args")?)?;
    let e = decode(get("env")?)?;
    if a.len() != args || e.len() != env {
        return None;
    }
    Some((a, e))
}

fn decode(modes: &str) -> Option<Vec<Mode>> {
    modes
        .bytes()
        .map(|mode| match mode {
            b'a' => Some(Mode::Automatic),
            b't' => Some(Mode::Text),
            b's' => Some(Mode::Secret),
            _ => None,
        })
        .collect()
}

fn encode(modes: &[Mode]) -> String {
    modes
        .iter()
        .map(|mode| match mode {
            Mode::Automatic => 'a',
            Mode::Text => 't',
            Mode::Secret => 's',
        })
        .collect()
}

fn extensions(model: &Kubeconfig, index: usize) -> &[NamedExtension] {
    model
        .view()
        .users
        .as_deref()
        .and_then(|users| users.get(index))
        .and_then(|entry| entry.user.as_ref())
        .and_then(|user| user.extensions.as_deref())
        .unwrap_or_default()
}

pub(in crate::user_editor) fn current_modes(
    model: &Kubeconfig,
    index: usize,
    policy: &Policy<'_>,
) -> Modes {
    let mut annotations = extensions(model, index)
        .iter()
        .enumerate()
        .filter(|(_, row)| row.name.as_deref() == Some(ANNOTATION));
    let Some((pos, annotation)) = annotations.next() else {
        return Modes {
            well_formed: true,
            ..Modes::default()
        };
    };
    if annotations.next().is_some() {
        return Modes {
            hide_arguments: true,
            hide_environment: true,
            ..Modes::default()
        };
    }
    let doc = model.document();
    let count = |field: Field| list_count(doc, field, &field.path(index));
    let checked = count(Field::ExecArguments)
        .ok()
        .zip(count(Field::ExecEnvironment).ok())
        .and_then(|(a, e)| from_extension(annotation, a, e));
    let path = Field::Extensions.path(index).index(pos);
    if let Some((arguments, environment)) = checked.filter(|_| !guarded(doc, &path)) {
        let hide =
            |values: &[Mode]| !policy.reviewed_modes && values.iter().copied().any(Mode::is_secret);
        return Modes {
            extension: Some(pos),
            well_formed: true,
            hide_arguments: hide(&arguments),
            hide_environment: hide(&environment),
            arguments,
            environment,
        };
    }
    Modes {
        extension: Some(pos),
        hide_arguments: true,
        hide_environment: true,
        ..Modes::default()
    }
}

/// Return the indices marked Secret, or None when the whole list needs masking.
pub(crate) fn secret_arguments(
    model: &Kubeconfig,
    index: usize,
    reviewed: bool,
) -> Option<Vec<usize>> {
    let policy = Policy {
        argument_patterns: None,
        environment_secret: None,
        reviewed_modes: reviewed,
    };
    let modes = current_modes(model, index, &policy);
    if modes.hide_arguments {
        return None;
    }
    Some(
        modes
            .arguments
            .iter()
            .enumerate()
            .filter_map(|(index, mode)| mode.is_secret().then_some(index))
            .collect(),
    )
}

pub(super) fn record(
    plan: &mut Plan,
    model: &Kubeconfig,
    modes: Modes,
    arguments: Option<Vec<Mode>>,
    environment: Option<Vec<Mode>>,
    reviewed: bool,
) -> Result<(), Problem> {
    let field = Field::Extensions;
    let entry = EntryRef {
        kind: EntryKind::User,
        index: plan.index,
    };
    let list = ListRef::Extensions(ExtensionOwner::Entry(entry));
    let removes_exec = plan.operations.iter().any(
        |op| matches!(op, Operation::RemoveField { field, .. } if field == &Field::Exec.relative()),
    );
    if removes_exec {
        if let Some(index) = modes.extension {
            if guarded(model.document(), &field.path(plan.index).index(index)) {
                return Err(field.problem(Reason::Unavailable));
            }
            plan.operations.push(Operation::RemoveItem { list, index });
        }
        return Ok(());
    }
    if arguments.is_none() && environment.is_none() && !reviewed {
        return Ok(());
    }
    if !modes.well_formed
        && !(reviewed && arguments.is_some() && environment.is_some() && modes.extension.is_some())
    {
        return Err(field.problem(Reason::Conflict));
    }
    if reviewed && (modes.hide_arguments() || modes.hide_environment()) {
        plan.effect(field, None);
    }
    let old_count = |field: Field| list_count(model.document(), field, &field.path(plan.index));
    let args = match arguments {
        Some(args) => args,
        None if modes.extension.is_some() => modes.arguments.clone(),
        None => vec![Mode::Automatic; old_count(Field::ExecArguments)?],
    };
    let env = match environment {
        Some(env) => env,
        None if modes.extension.is_some() => modes.environment.clone(),
        None => vec![Mode::Automatic; old_count(Field::ExecEnvironment)?],
    };
    if args.iter().chain(&env).all(|mode| *mode == Mode::Automatic) {
        if let Some(index) = modes.extension {
            let at = field.path(plan.index).index(index);
            if guarded(model.document(), &at) || model.document().has_anchor(&at) {
                return Err(field.problem(Reason::Unavailable));
            }
            plan.operations.push(Operation::RemoveItem { list, index });
        }
        return Ok(());
    }
    if modes.well_formed && args == modes.arguments && env == modes.environment {
        return Ok(());
    }
    let index = match modes.extension {
        Some(index) => {
            let at = field.path(plan.index).index(index);
            if guarded(model.document(), &at) {
                return Err(field.problem(Reason::Unavailable));
            }
            if !modes.well_formed {
                if model.document().has_anchor(&at) {
                    return Err(field.problem(Reason::Unavailable));
                }
                plan.operations.push(Operation::RemoveItem {
                    list: list.clone(),
                    index,
                });
                plan.operations.push(Operation::InsertItem {
                    list,
                    index,
                    value: ItemValue::Extension {
                        name: ANNOTATION.to_owned(),
                    },
                });
            }
            index
        }
        None => {
            let index = extensions(model, plan.index).len();
            plan.operations.push(Operation::InsertItem {
                list,
                index,
                value: ItemValue::Extension {
                    name: ANNOTATION.to_owned(),
                },
            });
            index
        }
    };
    let at = YamlPath::root()
        .key("extensions")
        .index(index)
        .key("extension");
    for (key, value) in [
        ("version", VERSION.to_owned()),
        ("args", encode(&args)),
        ("env", encode(&env)),
    ] {
        plan.set_relative(at.clone().key(key), Scalar::String(value));
    }
    Ok(())
}
