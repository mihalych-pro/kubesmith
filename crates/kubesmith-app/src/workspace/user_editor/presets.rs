use super::*;
use kubesmith_core::{
    exec_presets::{self, PresetError},
    model::Kubeconfig,
    user_editor::{ArgumentEdit, EnvironmentEdit, Mode},
};

fn preset_error(error: PresetError) -> &'static str {
    match error {
        PresetError::Missing(_) => "user-field-required",
        PresetError::Duplicate(_) => "user-field-duplicate",
        _ => "user-failed",
    }
}

pub(super) fn preview(
    selection: &PresetSelection,
    now: UnixTime,
    browser: bool,
    policy: &Policy<'_>,
    replaces_exec: bool,
) -> Result<UserResponse, OwnerError> {
    let mut draft = Draft::default();
    if !apply(selection, &mut draft).map_err(OwnerError::InvalidUser)? {
        return Ok(UserResponse::Preset {
            detail: None,
            replaces_exec: false,
        });
    }
    let unavailable = |_| OwnerError::InvalidUser("user-unavailable");
    let mut model = Kubeconfig::parse("apiVersion: v1\nkind: Config\n").map_err(unavailable)?;
    draft
        .text
        .push((Field::Name, Change::Set("preset".to_owned())));
    let plan = editor::plan(&model, Target::New, &draft, now, browser, policy)
        .map_err(|problem| OwnerError::InvalidUser(problem_message(problem)))?;
    for operation in &plan.operations {
        model
            .apply(operation)
            .map_err(|_| OwnerError::InvalidUser("user-failed"))?;
    }
    let detail = editor::detail(&model, plan.index, now, browser, policy)
        .map_err(|_| OwnerError::InvalidUser("user-failed"))?;
    Ok(UserResponse::Preset {
        detail: Some(Box::new(detail)),
        replaces_exec,
    })
}

pub(super) fn apply(selection: &PresetSelection, draft: &mut Draft) -> Result<bool, &'static str> {
    let preset = exec_presets::render(selection.id, &selection.parameters).map_err(preset_error)?;
    if selection.id == PresetId::Custom {
        return Ok(false);
    }
    if draft.clear_exec {
        return Err("user-credential-conflict");
    }
    let exec = preset.exec;
    for (field, value) in [
        (Field::ExecCommand, exec.command),
        (Field::ExecApiVersion, exec.api_version),
        (Field::ExecInteractiveMode, exec.interactive_mode),
        (Field::ExecInstallHint, exec.install_hint),
    ] {
        match draft.text.iter_mut().find(|(found, _)| *found == field) {
            Some((_, change @ Change::Keep)) => *change = optional(value),
            Some(_) => {}
            None => draft.text.push((field, optional(value))),
        }
    }
    if draft.provide_cluster_info == Change::Keep {
        draft.provide_cluster_info = optional(exec.provide_cluster_info);
    }
    let old_arguments = exec
        .args
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(index, value)| ArgumentEdit {
            original: None,
            value: Change::Set(value),
            mode: Change::Set(mode(preset.secret_args.contains(&index))),
        })
        .collect::<Vec<_>>();
    let old_environment = exec
        .env
        .unwrap_or_default()
        .into_iter()
        .enumerate()
        .map(|(index, variable)| EnvironmentEdit {
            original: None,
            name: optional(variable.name),
            value: optional(variable.value.map(|value| value.expose().to_owned())),
            mode: Change::Set(mode(preset.secret_env.contains(&index))),
        })
        .collect::<Vec<_>>();
    let contains_secret = |change: &Change<String>| {
        let Change::Set(value) = change else {
            return false;
        };
        selection.parameters.iter().any(|parameter| {
            let secret = parameter.value.expose();
            parameter.id.secret() && !secret.is_empty() && value.contains(secret)
        })
    };
    draft.arguments = match std::mem::take(&mut draft.arguments) {
        Change::Keep if old_arguments.is_empty() => Change::Remove,
        Change::Keep => Change::Set(old_arguments),
        Change::Remove => Change::Remove,
        Change::Set(mut rows) => {
            let mut used = vec![false; old_arguments.len()];
            for row in &mut rows {
                if let Some(index) = row.original.take() {
                    let old = get_once(&old_arguments, &mut used, index)?;
                    take_default(&mut row.value, &old.value);
                    take_mode(&mut row.mode, &old.mode)?;
                }
                if contains_secret(&row.value) {
                    row.mode = Change::Set(Mode::Secret);
                }
            }
            Change::Set(rows)
        }
    };
    draft.environment = match std::mem::take(&mut draft.environment) {
        Change::Keep if old_environment.is_empty() => Change::Remove,
        Change::Keep => Change::Set(old_environment),
        Change::Remove => Change::Remove,
        Change::Set(mut rows) => {
            let mut used = vec![false; old_environment.len()];
            for row in &mut rows {
                if let Some(index) = row.original.take() {
                    let old = get_once(&old_environment, &mut used, index)?;
                    take_default(&mut row.name, &old.name);
                    take_default(&mut row.value, &old.value);
                    take_mode(&mut row.mode, &old.mode)?;
                }
                if contains_secret(&row.value) {
                    row.mode = Change::Set(Mode::Secret);
                }
            }
            Change::Set(rows)
        }
    };
    draft.review_modes = true;
    Ok(true)
}

fn optional<T>(value: Option<T>) -> Change<T> {
    value.map_or(Change::Remove, Change::Set)
}

fn mode(secret: bool) -> Mode {
    if secret {
        Mode::Secret
    } else {
        Mode::Automatic
    }
}

fn get_once<'a, T>(rows: &'a [T], used: &mut [bool], index: usize) -> Result<&'a T, &'static str> {
    let visible = used.get_mut(index).ok_or("user-unavailable")?;
    if std::mem::replace(visible, true) {
        return Err("user-field-duplicate");
    }
    rows.get(index).ok_or("user-unavailable")
}

fn take_default<T: Clone>(change: &mut Change<T>, default: &Change<T>) {
    if matches!(change, Change::Keep) {
        *change = default.clone();
    }
}

fn take_mode(change: &mut Change<Mode>, default: &Change<Mode>) -> Result<(), &'static str> {
    if *default == Change::Set(Mode::Secret)
        && !matches!(change, Change::Keep | Change::Set(Mode::Secret))
    {
        return Err("user-exec-keep-protected");
    }
    take_default(change, default);
    Ok(())
}
