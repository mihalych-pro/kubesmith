//! Build exec plugin drafts from literal input. This code does not run plugins.

use crate::cluster_editor::{MAX_PEM_BYTES, validate_pem};
use crate::inspect::base64::decode_data_field;
use crate::model::{ExecConfig, ExecEnvVar, Secret};
use crate::validation::editor_url;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::fmt;

#[cfg(test)]
mod tests;

const V1: &str = "client.authentication.k8s.io/v1";
const V1_BETA1: &str = "client.authentication.k8s.io/v1beta1";

/// A preset in the shared catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetId {
    AwsEks,
    Gke,
    AzureKubelogin,
    OidcLogin,
    Teleport,
    DigitalOcean,
    Deckhouse,
    /// Edit the current draft without applying a template.
    Custom,
}

impl PresetId {
    pub const ALL: [Self; 8] = [
        Self::AwsEks,
        Self::Gke,
        Self::AzureKubelogin,
        Self::OidcLogin,
        Self::Teleport,
        Self::DigitalOcean,
        Self::Deckhouse,
        Self::Custom,
    ];

    /// Return the stable key for transport and localized text.
    pub const fn key(self) -> &'static str {
        match self {
            Self::AwsEks => "exec-preset-aws-eks",
            Self::Gke => "exec-preset-gke",
            Self::AzureKubelogin => "exec-preset-azure-kubelogin",
            Self::OidcLogin => "exec-preset-oidc-login",
            Self::Teleport => "exec-preset-teleport",
            Self::DigitalOcean => "exec-preset-digital-ocean",
            Self::Deckhouse => "exec-preset-deckhouse",
            Self::Custom => "exec-preset-custom",
        }
    }

    /// Find a preset by its stable key.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|id| id.key() == key)
    }

    /// Return the controls in display order.
    pub const fn parameters(self) -> &'static [Parameter] {
        use ParameterId::*;

        const AWS_EKS: &[Parameter] = &[
            Parameter::required(EksClusterName),
            Parameter::required(AwsRegion),
            Parameter::optional(AwsProfile),
            Parameter::optional(AwsRoleArn),
        ];
        const AZURE: &[Parameter] = &[
            Parameter::required(AzureServerId),
            Parameter::required(AzureClientId),
            Parameter::required(AzureTenantId),
        ];
        const OIDC: &[Parameter] = &[
            Parameter::required(OidcIssuer),
            Parameter::required(OidcClientId),
            Parameter::optional(OidcClientSecret),
            Parameter::optional(OidcCertificateAuthorityData),
        ];
        const TELEPORT: &[Parameter] = &[
            Parameter::required(TeleportKubeCluster),
            Parameter::required(TeleportCluster),
            Parameter::optional(TeleportProxy),
        ];
        const DIGITAL_OCEAN: &[Parameter] = &[
            Parameter::required(DigitalOceanClusterId),
            Parameter::optional(DigitalOceanContext),
        ];
        const DECKHOUSE: &[Parameter] = &[
            Parameter::required(OidcIssuer),
            Parameter::required(OidcClientId),
            Parameter::required(OidcClientSecret),
            Parameter::optional(OidcCertificateAuthorityData),
        ];
        match self {
            Self::AwsEks => AWS_EKS,
            Self::Gke | Self::Custom => &[],
            Self::AzureKubelogin => AZURE,
            Self::OidcLogin => OIDC,
            Self::Teleport => TELEPORT,
            Self::DigitalOcean => DIGITAL_OCEAN,
            Self::Deckhouse => DECKHOUSE,
        }
    }
}

/// Identifies a parameter without carrying its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParameterId {
    EksClusterName,
    AwsRegion,
    AwsProfile,
    AwsRoleArn,
    AzureServerId,
    AzureClientId,
    AzureTenantId,
    OidcIssuer,
    OidcClientId,
    OidcClientSecret,
    OidcCertificateAuthorityData,
    TeleportKubeCluster,
    TeleportCluster,
    TeleportProxy,
    DigitalOceanClusterId,
    DigitalOceanContext,
}

impl ParameterId {
    pub const ALL: [Self; 16] = [
        Self::EksClusterName,
        Self::AwsRegion,
        Self::AwsProfile,
        Self::AwsRoleArn,
        Self::AzureServerId,
        Self::AzureClientId,
        Self::AzureTenantId,
        Self::OidcIssuer,
        Self::OidcClientId,
        Self::OidcClientSecret,
        Self::OidcCertificateAuthorityData,
        Self::TeleportKubeCluster,
        Self::TeleportCluster,
        Self::TeleportProxy,
        Self::DigitalOceanClusterId,
        Self::DigitalOceanContext,
    ];

    /// Return the stable key for transport and localized text.
    pub const fn key(self) -> &'static str {
        match self {
            Self::EksClusterName => "exec-param-eks-cluster-name",
            Self::AwsRegion => "exec-param-aws-region",
            Self::AwsProfile => "exec-param-aws-profile",
            Self::AwsRoleArn => "exec-param-aws-role-arn",
            Self::AzureServerId => "exec-param-azure-server-id",
            Self::AzureClientId => "exec-param-azure-client-id",
            Self::AzureTenantId => "exec-param-azure-tenant-id",
            Self::OidcIssuer => "exec-param-oidc-issuer",
            Self::OidcClientId => "exec-param-oidc-client-id",
            Self::OidcClientSecret => "exec-param-oidc-client-secret",
            Self::OidcCertificateAuthorityData => "exec-param-oidc-ca-data",
            Self::TeleportKubeCluster => "exec-param-teleport-kube-cluster",
            Self::TeleportCluster => "exec-param-teleport-cluster",
            Self::TeleportProxy => "exec-param-teleport-proxy",
            Self::DigitalOceanClusterId => "exec-param-digital-ocean-cluster-id",
            Self::DigitalOceanContext => "exec-param-digital-ocean-context",
        }
    }

    /// Find a parameter by its stable key.
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|id| id.key() == key)
    }

    /// Check if the control needs to mask input.
    pub const fn secret(self) -> bool {
        matches!(self, Self::OidcClientSecret)
    }

    /// Check if the input accepts base64 PEM certificate data.
    pub const fn certificate_data(self) -> bool {
        matches!(self, Self::OidcCertificateAuthorityData)
    }

    fn accepts(self, value: &str) -> bool {
        if value.contains(char::is_control) || value.contains(['\u{2028}', '\u{2029}']) {
            return false;
        }
        match self {
            Self::OidcIssuer => issuer(value),
            Self::OidcClientSecret
            | Self::OidcClientId
            | Self::AwsProfile
            | Self::DigitalOceanContext => true,
            Self::DigitalOceanClusterId => uuid(value),
            Self::OidcCertificateAuthorityData => false,
            Self::TeleportProxy => {
                !value.contains(['/', '@', '?', '#'])
                    && editor_url(&format!("https://{value}"), false)
            }
            Self::EksClusterName => matches!(
                value.as_bytes(),
                [first, rest @ ..]
                    if first.is_ascii_alphanumeric()
                        && rest.iter().all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-'))
                        && value.len() <= 100
            ),
            _ => !value.starts_with('-') && !value.contains(char::is_whitespace),
        }
    }
}

fn issuer(value: &str) -> bool {
    let Some((scheme, rest)) = value.split_once("://") else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or_default();
    scheme.eq_ignore_ascii_case("https")
        && !authority.contains('@')
        && !rest.contains(['?', '#'])
        && editor_url(value, false)
}

fn uuid(value: &str) -> bool {
    value.len() == 36
        && value.bytes().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => byte == b'-',
            _ => byte.is_ascii_hexdigit(),
        })
}

/// Metadata for one input in a preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parameter {
    pub id: ParameterId,
    pub required: bool,
}

impl Parameter {
    const fn required(id: ParameterId) -> Self {
        Self { id, required: true }
    }

    const fn optional(id: ParameterId) -> Self {
        Self {
            id,
            required: false,
        }
    }
}

/// Keep all submitted values out of debug output.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetInput {
    pub id: ParameterId,
    pub value: Secret,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetError {
    Missing(ParameterId),
    Invalid(ParameterId),
    Unexpected(ParameterId),
    Duplicate(ParameterId),
}

/// A literal exec draft and its independently protected row indices.
#[derive(Clone, PartialEq, Eq)]
pub struct PresetDraft {
    pub exec: ExecConfig,
    pub secret_args: Vec<usize>,
    pub secret_env: Vec<usize>,
}

impl fmt::Debug for PresetDraft {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.debug_struct("PresetDraft")
            .field("secret_args", &self.secret_args)
            .field("secret_env", &self.secret_env)
            .finish_non_exhaustive()
    }
}

/// Stage a preset. Apply and confirmation are the caller's responsibility.
///
/// Custom returns no preset values. Keep the current fields when switching to Custom.
pub fn render(id: PresetId, inputs: &[PresetInput]) -> Result<PresetDraft, PresetError> {
    let parameters = id.parameters();
    for (index, input) in inputs.iter().enumerate() {
        if !parameters.iter().any(|param| param.id == input.id) {
            return Err(PresetError::Unexpected(input.id));
        }
        if inputs[..index].iter().any(|earlier| earlier.id == input.id) {
            return Err(PresetError::Duplicate(input.id));
        }
        let value = input.value.expose();
        if !input.id.certificate_data()
            && !value.is_empty()
            && (value.trim().is_empty() || !input.id.accepts(value))
        {
            return Err(PresetError::Invalid(input.id));
        }
    }

    let inputs = Inputs(inputs);
    for param in parameters.iter().filter(|param| param.required) {
        inputs.required(param.id)?;
    }
    let mut draft = match id {
        PresetId::AwsEks => aws_eks(inputs)?,
        PresetId::Gke => preset(
            "gke-gcloud-auth-plugin",
            V1_BETA1,
            "Never",
            "https://docs.cloud.google.com/kubernetes-engine/docs/how-to/cluster-access-for-kubectl",
            &[],
        ),
        PresetId::AzureKubelogin => azure(inputs)?,
        PresetId::OidcLogin | PresetId::Deckhouse => oidc(id, inputs)?,
        PresetId::Teleport => teleport(inputs)?,
        PresetId::DigitalOcean => digital_ocean(inputs)?,
        PresetId::Custom => PresetDraft {
            exec: ExecConfig::default(),
            secret_args: Vec::new(),
            secret_env: Vec::new(),
        },
    };
    if id == PresetId::Gke {
        draft.exec.provide_cluster_info = Some(true);
        draft.exec.args = None;
        draft.exec.interactive_mode = None;
    }
    Ok(draft)
}

#[derive(Clone, Copy)]
struct Inputs<'a>(&'a [PresetInput]);

impl<'a> Inputs<'a> {
    fn optional(self, id: ParameterId) -> Option<&'a str> {
        self.0
            .iter()
            .find(|input| input.id == id)
            .map(|input| input.value.expose())
            .filter(|value| !value.is_empty())
    }

    fn required(self, id: ParameterId) -> Result<&'a str, PresetError> {
        self.optional(id).ok_or(PresetError::Missing(id))
    }
}

fn preset(
    command: &str,
    version: &str,
    interactive_mode: &str,
    install_hint: &str,
    args: &[&str],
) -> PresetDraft {
    PresetDraft {
        exec: ExecConfig {
            command: Some(command.to_owned()),
            args: Some(args.iter().map(|arg| (*arg).to_owned()).collect()),
            env: None,
            api_version: Some(version.to_owned()),
            install_hint: Some(install_hint.to_owned()),
            provide_cluster_info: Some(false),
            interactive_mode: Some(interactive_mode.to_owned()),
        },
        secret_args: Vec::new(),
        secret_env: Vec::new(),
    }
}

impl PresetDraft {
    fn flag(&mut self, flag: &str, value: &str, secret: bool) {
        let args = self.exec.args.get_or_insert_default();
        if secret {
            self.secret_args.push(args.len());
        }
        args.push(format!("{flag}={value}"));
    }
}

fn aws_eks(inputs: Inputs<'_>) -> Result<PresetDraft, PresetError> {
    use ParameterId::*;

    let mut draft = preset(
        "aws",
        V1_BETA1,
        "Never",
        "https://docs.aws.amazon.com/cli/latest/userguide/getting-started-install.html",
        &[
            "--region",
            inputs.required(AwsRegion)?,
            "eks",
            "get-token",
            "--cluster-name",
            inputs.required(EksClusterName)?,
            "--output",
            "json",
        ],
    );
    if let Some(role) = inputs.optional(AwsRoleArn) {
        draft.flag("--role-arn", role, false);
    }
    if let Some(profile) = inputs.optional(AwsProfile) {
        draft.exec.env = Some(vec![ExecEnvVar {
            name: Some("AWS_PROFILE".to_owned()),
            value: Some(Secret::new(profile)),
        }]);
    }
    Ok(draft)
}

fn azure(inputs: Inputs<'_>) -> Result<PresetDraft, PresetError> {
    use ParameterId::*;

    Ok(preset(
        "kubelogin",
        V1_BETA1,
        "IfAvailable",
        "https://azure.github.io/kubelogin/install.html",
        &[
            "get-token",
            "--environment",
            "AzurePublicCloud",
            "--server-id",
            inputs.required(AzureServerId)?,
            "--client-id",
            inputs.required(AzureClientId)?,
            "--tenant-id",
            inputs.required(AzureTenantId)?,
            "--login",
            "devicecode",
        ],
    ))
}

fn oidc(id: PresetId, inputs: Inputs<'_>) -> Result<PresetDraft, PresetError> {
    use ParameterId::*;

    let deckhouse = id == PresetId::Deckhouse;
    let mut draft = preset(
        "kubectl",
        if deckhouse { V1_BETA1 } else { V1 },
        "Never",
        "https://github.com/int128/kubelogin#setup",
        &["oidc-login", "get-token"],
    );
    draft.flag("--oidc-issuer-url", inputs.required(OidcIssuer)?, false);
    draft.flag("--oidc-client-id", inputs.required(OidcClientId)?, false);
    if let Some(secret) = inputs.optional(OidcClientSecret) {
        draft.flag("--oidc-client-secret", secret, true);
    }
    if deckhouse {
        for scope in [
            "email",
            "profile",
            "groups",
            "offline_access",
            "audience:server:client_id:kubernetes",
        ] {
            draft.flag("--oidc-extra-scope", scope, false);
        }
    }
    if let Some(ca) = inputs.optional(OidcCertificateAuthorityData) {
        draft.flag("--certificate-authority-data", &normalize_ca(ca)?, false);
    }
    Ok(draft)
}

/// Check the entire bundle and return single-line base64 for the argument.
fn normalize_ca(input: &str) -> Result<String, PresetError> {
    const MAX_BASE64_BYTES: usize = MAX_PEM_BYTES / 3 * 4;
    const MAX_INPUT_BYTES: usize = MAX_BASE64_BYTES * 2;
    let invalid = PresetError::Invalid(ParameterId::OidcCertificateAuthorityData);

    if input.len() > MAX_INPUT_BYTES
        || input
            .bytes()
            .filter(|byte| !matches!(byte, b'\r' | b'\n'))
            .count()
            > MAX_BASE64_BYTES
    {
        return Err(invalid);
    }
    let bytes = decode_data_field(input).map_err(|_| invalid)?;
    validate_pem(&bytes).map_err(|_| invalid)?;
    Ok(STANDARD.encode(bytes))
}

fn teleport(inputs: Inputs<'_>) -> Result<PresetDraft, PresetError> {
    use ParameterId::*;

    let mut draft = preset(
        "tsh",
        V1_BETA1,
        "IfAvailable",
        "https://goteleport.com/docs/connect-your-client/teleport-clients/tsh/",
        &["kube", "credentials"],
    );
    draft.flag(
        "--kube-cluster",
        inputs.required(TeleportKubeCluster)?,
        false,
    );
    draft.flag(
        "--teleport-cluster",
        inputs.required(TeleportCluster)?,
        false,
    );
    if let Some(proxy) = inputs.optional(TeleportProxy) {
        draft.flag("--proxy", proxy, false);
    }
    Ok(draft)
}

fn digital_ocean(inputs: Inputs<'_>) -> Result<PresetDraft, PresetError> {
    use ParameterId::*;

    let mut draft = preset(
        "doctl",
        V1_BETA1,
        "Never",
        "https://docs.digitalocean.com/reference/doctl/how-to/install/",
        &[
            "kubernetes",
            "cluster",
            "kubeconfig",
            "exec-credential",
            "--version=v1beta1",
        ],
    );
    if let Some(context) = inputs.optional(DigitalOceanContext) {
        draft.flag("--context", context, false);
    }
    draft
        .exec
        .args
        .get_or_insert_default()
        .push(inputs.required(DigitalOceanClusterId)?.to_owned());
    Ok(draft)
}
