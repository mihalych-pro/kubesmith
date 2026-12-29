use super::*;
use kubesmith_core::{
    inspect::{
        secrets::{self, SecretPatterns},
        user_credentials::{self, ImportError, JwtError, Material, PairStatus},
    },
    model::Kubeconfig,
    user_editor::Value,
    yaml::{Scalar, YamlPath},
};
use std::time::Duration;

const JWT_SOON: Duration = Duration::from_secs(5 * 60);

fn user_path(index: usize) -> YamlPath {
    YamlPath::root().key("users").index(index).key("user")
}

fn unavailable() -> OwnerError {
    OwnerError::InvalidUser("user-unavailable")
}

fn provider_path(model: &Kubeconfig, detail: &Detail, row: usize, token: bool) -> Option<YamlPath> {
    let Value::Present(rows) = &detail.provider_config else {
        return None;
    };
    let value = rows.get(row)?;
    let Value::Present(name) = &value.name else {
        return None;
    };
    if token && !matches!(name.as_str(), "id-token" | "refresh-token") {
        return None;
    }
    let config = user_path(detail.index).key("auth-provider").key("config");
    let keys = model.document().keys(&config)?;
    (keys.iter().filter(|key| *key == name).count() == 1).then(|| config.key(name))
}

fn scalar(model: &Kubeconfig, path: &YamlPath) -> Option<String> {
    let document = model.document();
    let mut parent = YamlPath::root();
    for segment in path.segments() {
        parent = match segment {
            kubesmith_core::yaml::PathSegment::Key(key) => {
                if document
                    .keys(&parent)?
                    .iter()
                    .filter(|item| *item == key)
                    .count()
                    != 1
                {
                    return None;
                }
                parent.key(key)
            }
            kubesmith_core::yaml::PathSegment::Index(index) => parent.index(*index),
        };
        if document.is_alias_or_tagged(&parent) || document.has_referenced_anchor(&parent) {
            return None;
        }
    }
    match document.scalar(path) {
        Some(Scalar::String(value)) => Some(value),
        _ => None,
    }
}

pub(super) fn reveal(
    model: &Kubeconfig,
    detail: &Detail,
    field: SecretField,
    patterns: Option<&SecretPatterns>,
    reviewed: &[usize],
) -> Result<Secret, OwnerError> {
    let user = user_path(detail.index);
    let path = match field {
        SecretField::Token => user.key("token"),
        SecretField::Password => user.key("password"),
        SecretField::ClientKeyData => user.key("client-key-data"),
        SecretField::Provider(row) => {
            provider_path(model, detail, row, false).ok_or_else(unavailable)?
        }
        SecretField::Argument(row) => {
            if !matches!(&detail.arguments, Value::Present(rows) if rows.get(row).is_some_and(|r| r.value == Value::Protected))
            {
                return Err(unavailable());
            }
            let path = user.key("exec").key("args").index(row);
            scalar(model, &path).ok_or_else(unavailable)?;
            let Some(patterns) = patterns else {
                // With no valid matcher the form protects the whole argument.
                return scalar(model, &path)
                    .map(Secret::new)
                    .ok_or_else(unavailable);
            };
            return secrets::locations_with_user_review(model, patterns, reviewed)
                .into_iter()
                .find(|location| location.path == path)
                .and_then(|location| location.value)
                .ok_or_else(unavailable);
        }
        SecretField::Environment(row) => {
            if !matches!(&detail.environment, Value::Present(rows) if rows.get(row).is_some_and(|r| r.value == Value::Protected))
            {
                return Err(unavailable());
            }
            user.key("exec").key("env").index(row).key("value")
        }
    };
    scalar(model, &path)
        .filter(|value| !value.is_empty())
        .map(Secret::new)
        .ok_or_else(unavailable)
}

pub(super) fn inspect(
    model: &Kubeconfig,
    detail: &Detail,
    inspection: Inspection,
    now: UnixTime,
) -> Result<UserResponse, OwnerError> {
    let user = user_path(detail.index);
    let field = match inspection {
        Inspection::JwtSummary(field) | Inspection::JwtPayload(field) => field,
        Inspection::Credentials => {
            let certificate = scalar(model, &user.clone().key("client-certificate-data"));
            let key = scalar(model, &user.key("client-key-data"));
            return user_credentials::inspect_credentials(
                certificate.as_deref().map(Material::Base64),
                key.as_deref().map(Material::Base64),
                now,
            )
            .map(|report| UserResponse::Credentials(Box::new(report)))
            .map_err(|error| OwnerError::InvalidUser(import_problem(error).2));
        }
    };
    let path = match field {
        SecretField::Token => user.key("token"),
        SecretField::Provider(row) => {
            provider_path(model, detail, row, true).ok_or_else(unavailable)?
        }
        _ => return Err(unavailable()),
    };
    let token = scalar(model, &path).ok_or_else(unavailable)?;
    let response = match inspection {
        Inspection::JwtSummary(_) => user_credentials::jwt_summary(&token, now, JWT_SOON)
            .map(|summary| UserResponse::JwtSummary(Box::new(summary))),
        Inspection::JwtPayload(_) => user_credentials::jwt_payload(&token, now, JWT_SOON)
            .map(|payload| UserResponse::JwtPayload(Box::new(payload))),
        Inspection::Credentials => return Err(unavailable()),
    };
    response.map_err(|error| {
        OwnerError::InvalidUser(match error {
            JwtError::TooLong { .. } => "user-jwt-limit",
            _ => "user-jwt-invalid",
        })
    })
}

impl CredentialInput {
    fn material(&self) -> Material<'_> {
        match self {
            Self::Pem(value) => Material::Pem(value.expose().as_bytes()),
            Self::Base64(value) => Material::Base64(value.expose()),
        }
    }
}

fn material(change: &Change<CredentialInput>) -> Option<Material<'_>> {
    match change {
        Change::Set(value) => Some(value.material()),
        _ => None,
    }
}

fn import_problem(error: ImportError) -> (Field, Reason, &'static str) {
    match error {
        ImportError::TooLarge => (
            Field::ClientCertificateData,
            Reason::TooLarge,
            "user-import-limit",
        ),
        ImportError::Certificate => (
            Field::ClientCertificateData,
            Reason::Invalid,
            "user-cert-invalid",
        ),
        ImportError::Key(_) => (Field::ClientKeyData, Reason::Invalid, "user-key-invalid"),
        ImportError::PairMismatch => (Field::ClientKeyData, Reason::Conflict, "user-pair-mismatch"),
    }
}

pub(super) fn import(
    model: &Kubeconfig,
    target: Target,
    input: &DraftInput,
    draft: &mut Draft,
    now: UnixTime,
) -> Result<(), (Field, Reason, &'static str)> {
    let data_field = |field| matches!(field, Field::ClientCertificateData | Field::ClientKeyData);
    if let Some((field, _)) = draft
        .text
        .iter()
        .find(|(field, change)| data_field(*field) && *change != Change::Keep)
    {
        return Err((*field, Reason::Invalid, "user-import-invalid"));
    }
    draft.text.retain(|(field, _)| !data_field(*field));
    let certificate = material(&input.certificate);
    let key = material(&input.key);
    if certificate.is_some() || key.is_some() {
        let imported =
            user_credentials::import_credentials(certificate, key).map_err(import_problem)?;
        if let Target::Existing(index) = target {
            let user = user_path(index);
            let changed_to_path = |field| {
                draft.text.iter().any(|(changed, value)| {
                    *changed == field && matches!(value, Change::Set(value) if !value.is_empty())
                })
            };
            let held_certificate = (input.certificate == Change::Keep
                && !changed_to_path(Field::ClientCertificate))
            .then(|| scalar(model, &user.clone().key("client-certificate-data")))
            .flatten();
            let held_key = (input.key == Change::Keep && !changed_to_path(Field::ClientKey))
                .then(|| scalar(model, &user.key("client-key-data")))
                .flatten();
            let certificate = imported
                .certificate_data
                .as_ref()
                .map(Secret::expose)
                .or(held_certificate.as_deref());
            let key = imported
                .key_data
                .as_ref()
                .map(Secret::expose)
                .or(held_key.as_deref());
            if let (Some(certificate), Some(key)) = (certificate, key)
                && user_credentials::inspect_credentials(
                    Some(Material::Base64(certificate)),
                    Some(Material::Base64(key)),
                    now,
                )
                .is_ok_and(|report| report.pair == PairStatus::Mismatch)
            {
                return Err(import_problem(ImportError::PairMismatch));
            }
        }
        for (field, value) in [
            (Field::ClientCertificateData, imported.certificate_data),
            (Field::ClientKeyData, imported.key_data),
        ] {
            if let Some(value) = value {
                draft
                    .text
                    .push((field, Change::Set(value.expose().to_owned())));
            }
        }
    }
    for (field, change) in [
        (Field::ClientCertificateData, &input.certificate),
        (Field::ClientKeyData, &input.key),
    ] {
        if *change == Change::Remove {
            draft.text.push((field, Change::Remove));
        }
    }
    Ok(())
}
