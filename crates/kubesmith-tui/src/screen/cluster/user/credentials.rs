//! Inspect only material that the user selected for this view.

use super::*;
use kubesmith_core::inspect::{
    jwt::MAX_TOKEN_LEN,
    time::{TOKEN_SOON, UnixTime},
    user_credentials::{self as inspect, ImportError, Material},
};
use std::io::Read;
use time::OffsetDateTime;

pub(super) type Result<T> = std::result::Result<T, &'static str>;

pub(in crate::screen) enum Source {
    Stored(UserTokenFieldDto),
    Local(String),
}
pub(in crate::screen) enum View {
    Note,
    Jwt {
        source: Source,
        payload: Option<Vec<String>>,
    },
    Preset(Box<(UserPresetInputDto, UserPresetPreviewDto)>),
}
pub(in crate::screen) struct Popup {
    pub title: &'static str,
    pub lines: Vec<String>,
    pub scroll: Help,
    pub view: View,
}
masked_debug!(Source, View, Popup);

fn now() -> UnixTime {
    std::time::SystemTime::now().into()
}
fn utc(seconds: &str, t: Texts) -> String {
    seconds
        .parse()
        .ok()
        .and_then(|v| OffsetDateTime::from_unix_timestamp(v).ok())
        .map_or_else(
            || t.label("user-jwt-time-unreadable").into(),
            |v| {
                format!(
                    "{} {:02}:{:02}:{:02} UTC",
                    v.date(),
                    v.hour(),
                    v.minute(),
                    v.second()
                )
            },
        )
}
fn claim(t: Texts, time: &UserTimeClaimDto) -> String {
    match time {
        UserTimeClaimDto::Absent {} => t.label("user-jwt-time-absent").into(),
        UserTimeClaimDto::Unreadable {} => t.label("user-jwt-time-unreadable").into(),
        UserTimeClaimDto::At { seconds } => utc(seconds, t),
    }
}
impl Popup {
    pub(super) fn note(title: &'static str, lines: Vec<String>) -> Self {
        Self {
            title,
            lines,
            scroll: Help::default(),
            view: View::Note,
        }
    }
    pub(super) fn local(t: Texts, value: String) -> Result<Self> {
        if value.len() > MAX_TOKEN_LEN {
            return Err("user-jwt-limit");
        }
        let summary =
            inspect::jwt_summary(&value, now(), TOKEN_SOON).map_err(|_| "user-jwt-invalid")?;
        Ok(Self::jwt(t, Source::Local(value), summary.into()))
    }
    pub(super) fn jwt(t: Texts, source: Source, summary: UserJwtSummaryDto) -> Self {
        use UserJwtStatusDto::*;
        let status = t.label(match summary.status {
            NoExpiry => "user-jwt-no-expiry",
            Expired => "user-jwt-expired",
            ExpiresSoon => "user-jwt-expires-soon",
            Valid => "user-jwt-valid-time",
            NotYetValid => "user-jwt-not-yet-valid",
            Unreadable => "user-jwt-time-unreadable",
        });
        let mut lines = vec![format!(
            "{}   alg={}   typ={}   kid={}",
            t.label("user-jwt-header"),
            summary.alg.as_deref().unwrap_or("—"),
            summary.typ.as_deref().unwrap_or("—"),
            summary.kid.as_deref().unwrap_or("—")
        )];
        for (key, value) in [
            ("exp", summary.expires),
            ("iat", summary.issued_at),
            ("nbf", summary.not_before),
        ] {
            lines.push(format!("{key}   {}", claim(t, &value)));
        }
        lines.push(status.into());
        lines.push(t.label("user-jwt-payload-sensitive").into());
        Self {
            view: View::Jwt {
                source,
                payload: None,
            },
            ..Self::note("user-jwt-inspector", lines)
        }
    }
    pub(super) fn set_payload(&mut self, t: Texts, value: UserJwtPayloadDto) {
        let View::Jwt { payload, .. } = &mut self.view else {
            return;
        };
        let mut lines = vec![t.label("user-jwt-claims").into()];
        for claim in value.claims {
            let title = claim.title.map(|v| format!(" · {v}")).unwrap_or_default();
            lines.push(format!("{}{title}   {}", claim.name, claim.value));
            if let Some(help) = claim.help {
                lines.push(format!("  {help}"));
            }
        }
        lines.push(t.label("user-jwt-json").into());
        lines.extend(value.formatted_json.lines().map(String::from));
        *payload = Some(lines);
        self.scroll = Help::default();
    }
    pub(super) fn credential(t: Texts, value: UserCredentialsDto) -> Self {
        use UserPairDto::*;
        let mut lines = vec![];
        if let Some(cert) = &value.certificate {
            lines.push(t.count("cluster-cert-count", Some(cert.count)));
            if let Some(name) = &cert.common_name {
                lines.push(format!("{}  {name}", t.label("cluster-cert-name")));
            }
            lines.push(format!(
                "{}  {}",
                t.label("cluster-cert-from"),
                utc(&cert.not_before, t)
            ));
            lines.push(format!(
                "{}  {}",
                t.label("cluster-cert-until"),
                utc(&cert.not_after, t)
            ));
            if cert.any_expired {
                lines.push(t.label("cluster-cert-expired").into());
            }
            if cert.status == UserCertificateStatusDto::NotYetValid {
                lines.push(t.label("user-jwt-not-yet-valid").into());
            }
        }
        let status = match value.pair {
            Incomplete if value.certificate.is_some() => "user-pair-key-missing",
            Incomplete => "user-pair-certificate-missing",
            Match => "user-pair-match",
            Mismatch => "user-pair-mismatch",
            Unsupported => "user-pair-unsupported",
            Encrypted => "user-pair-encrypted",
            Unreadable => "user-pair-unavailable",
        };
        lines.push(t.label(status).into());
        Self::note("user-auth-certificate", lines)
    }
}

pub(super) fn payload(t: Texts, value: &str) -> Result<UserJwtPayloadDto> {
    let payload = inspect::jwt_payload(value, now(), TOKEN_SOON).map_err(|_| "user-jwt-invalid")?;
    let claims = payload
        .claims()
        .iter()
        .map(|claim| {
            let text = claim.text(t.0);
            UserJwtClaimDto {
                name: claim.name().into(),
                value: claim.value().clone(),
                title: text.map(|v| v.title.into()),
                help: text.map(|v| v.description.into()),
            }
        })
        .collect();
    Ok(UserJwtPayloadDto {
        claims,
        formatted_json: payload.formatted_json().into(),
    })
}

pub(super) fn read(field: Field, path: &str) -> Result<String> {
    const ERROR: &str = "user-import-invalid";
    let token = field == TokenFile;
    let limit = if token {
        MAX_TOKEN_LEN
    } else {
        inspect::MAX_MATERIAL_BYTES
    };
    if !std::fs::metadata(path).is_ok_and(|m| m.is_file()) {
        return Err(ERROR);
    }
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .map_err(|_| ERROR)?
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| ERROR)?;
    if bytes.len() > limit {
        return Err(if token {
            "user-jwt-limit"
        } else {
            "user-import-limit"
        });
    }
    if token {
        return Ok(String::from_utf8(bytes)
            .map_err(|_| "user-jwt-invalid")?
            .trim()
            .to_owned());
    }
    let material = Material::Pem(&bytes);
    let imported = inspect::import_credentials(
        (field == ClientCertificateData).then_some(material),
        (field == ClientKeyData).then_some(material),
    )
    .map_err(import_error)?;
    imported
        .certificate_data
        .or(imported.key_data)
        .map(|v| v.expose().to_owned())
        .ok_or(ERROR)
}
fn import_error(error: ImportError) -> &'static str {
    match error {
        ImportError::Certificate => "user-cert-invalid",
        ImportError::Key(_) => "user-key-invalid",
        ImportError::PairMismatch => "user-pair-mismatch",
        ImportError::TooLarge => "user-import-limit",
    }
}

impl UserForm {
    pub(super) fn new_credentials(&self) -> Result<Option<UserCredentialsDto>> {
        let material = |field| {
            self.input(field)
                .filter(|v| v.changed && !v.value.is_empty())
                .map(|v| Material::Base64(&v.value))
        };
        let certificate = material(ClientCertificateData);
        let key = material(ClientKeyData);
        if certificate.is_none() && key.is_none() {
            return Ok(None);
        }
        inspect::inspect_credentials(certificate, key, now())
            .map_err(import_error)
            .and_then(|report| {
                let summary: UserCredentialsDto = report.into();
                if summary.pair == UserPairDto::Mismatch {
                    Err("user-pair-mismatch")
                } else {
                    Ok(Some(summary))
                }
            })
    }
    pub(super) fn import_result(&mut self, t: Texts, value: Result<String>) {
        let Some(field) = self.importing else {
            return;
        };
        let result = value.and_then(|value| {
            if field == TokenFile {
                self.popup = Some(Popup::local(t, value)?);
            } else if let Some(slot) = self.slot_mut(field) {
                let before = std::mem::replace(&mut slot.input, Input::new("user-edit", value));
                slot.input.changed = true;
                match self.new_credentials() {
                    Ok(Some(value)) => self.popup = Some(Popup::credential(t, value)),
                    Err(key) => {
                        if let Some(slot) = self.slot_mut(field) {
                            slot.input = before;
                        }
                        return Err(key);
                    }
                    _ => {}
                }
            }
            Ok(())
        });
        if let Err(key) = result {
            self.error = Some(t.label(key).into());
            return;
        }
        self.close_path();
    }
}
