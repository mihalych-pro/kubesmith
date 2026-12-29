use super::*;
use crate::inspect::time::UnixTime;
use crate::model::Kubeconfig;
use crate::validation::{Options, Severity, validate};
use serde_json::json;

use ParameterId::*;

const CA: &str = include_str!("../../tests/fixtures/inspect/ca.pem");

fn input(id: ParameterId, value: &str) -> PresetInput {
    PresetInput {
        id,
        value: Secret::new(value),
    }
}

fn args(draft: &PresetDraft) -> Vec<&str> {
    draft
        .exec
        .args
        .as_deref()
        .unwrap()
        .iter()
        .map(String::as_str)
        .collect()
}

fn validate_exec(exec: &ExecConfig) {
    let env = exec.env.as_ref().map(|vars| {
        vars.iter()
            .map(|variable| {
                json!({
                    "name": variable.name,
                    "value": variable.value.as_ref().map(Secret::expose)
                })
            })
            .collect::<Vec<_>>()
    });
    let text = json!({
        "apiVersion": "v1",
        "kind": "Config",
        "users": [{"name": "fictional-example", "user": {
            "exec": {
                "command": exec.command,
                "args": exec.args,
                "env": env,
                "apiVersion": exec.api_version,
                "installHint": exec.install_hint,
                "provideClusterInfo": exec.provide_cluster_info,
                "interactiveMode": exec.interactive_mode,
            }
        }}]
    })
    .to_string();
    let config = Kubeconfig::parse(&text).unwrap();
    let errors = validate(&config, &Options::new(UnixTime(0)));
    assert!(
        errors.iter().all(|item| item.severity != Severity::Error),
        "{errors:?}"
    );
}

#[test]
fn aws_eks_keeps_option_order_and_adds_the_selected_profile() {
    let draft = render(
        PresetId::AwsEks,
        &[
            input(EksClusterName, "fictional-eks"),
            input(AwsRegion, "us-west-2"),
            input(AwsProfile, "fictional profile"),
            input(AwsRoleArn, "arn:aws:iam::111122223333:role/Fictional"),
        ],
    )
    .unwrap();
    assert_eq!(draft.exec.command.as_deref(), Some("aws"));
    assert_eq!(draft.exec.api_version.as_deref(), Some(V1_BETA1));
    assert_eq!(
        args(&draft),
        [
            "--region",
            "us-west-2",
            "eks",
            "get-token",
            "--cluster-name",
            "fictional-eks",
            "--output",
            "json",
            "--role-arn=arn:aws:iam::111122223333:role/Fictional",
        ]
    );
    let env = &draft.exec.env.as_ref().unwrap()[0];
    assert_eq!(env.name.as_deref(), Some("AWS_PROFILE"));
    assert_eq!(
        env.value.as_ref().map(Secret::expose),
        Some("fictional profile")
    );
    validate_exec(&draft.exec);
}

#[test]
fn gke_uses_the_installed_credential_plugin_as_the_command() {
    let draft = render(PresetId::Gke, &[]).unwrap();
    assert_eq!(
        draft.exec.command.as_deref(),
        Some("gke-gcloud-auth-plugin")
    );
    assert_eq!(draft.exec.api_version.as_deref(), Some(V1_BETA1));
    assert!(draft.exec.args.is_none());
    assert!(draft.exec.env.is_none());
    assert_eq!(draft.exec.provide_cluster_info, Some(true));
    assert_eq!(draft.exec.interactive_mode, None);
    validate_exec(&draft.exec);
}

#[test]
fn azure_uses_the_device_code_flow_and_the_selected_tenant() {
    let draft = render(
        PresetId::AzureKubelogin,
        &[
            input(AzureServerId, "fictional-server-id"),
            input(AzureClientId, "fictional-client-id"),
            input(AzureTenantId, "fictional-tenant-id"),
        ],
    )
    .unwrap();
    assert_eq!(draft.exec.command.as_deref(), Some("kubelogin"));
    assert_eq!(draft.exec.api_version.as_deref(), Some(V1_BETA1));
    assert_eq!(
        args(&draft),
        [
            "get-token",
            "--environment",
            "AzurePublicCloud",
            "--server-id",
            "fictional-server-id",
            "--client-id",
            "fictional-client-id",
            "--tenant-id",
            "fictional-tenant-id",
            "--login",
            "devicecode",
        ]
    );
    validate_exec(&draft.exec);
}

#[test]
fn oidc_client_secret_is_a_single_explicitly_protected_argument() {
    let value = "fictional secret with spaces $()";
    let inputs = [
        input(OidcIssuer, "https://issuer.example.invalid/dex"),
        input(OidcClientId, "fictional-app"),
        input(OidcClientSecret, value),
    ];
    let draft = render(PresetId::OidcLogin, &inputs).unwrap();
    assert_eq!(draft.exec.command.as_deref(), Some("kubectl"));
    assert_eq!(draft.exec.api_version.as_deref(), Some(V1));
    assert_eq!(draft.exec.interactive_mode.as_deref(), Some("Never"));
    assert_eq!(
        args(&draft),
        [
            "oidc-login",
            "get-token",
            "--oidc-issuer-url=https://issuer.example.invalid/dex",
            "--oidc-client-id=fictional-app",
            &format!("--oidc-client-secret={value}"),
        ]
    );
    assert_eq!(draft.secret_args, [4]);
    assert!(!format!("{draft:?} {inputs:?}").contains(value));
    let public = render(PresetId::OidcLogin, &inputs[..2]).unwrap();
    assert!(public.secret_args.is_empty());
    assert_eq!(args(&public).len(), 4);
    validate_exec(&draft.exec);
}

#[test]
fn teleport_separates_the_two_cluster_names_and_the_proxy() {
    let draft = render(
        PresetId::Teleport,
        &[
            input(TeleportKubeCluster, "fictional-kube"),
            input(TeleportCluster, "fictional-leaf"),
            input(TeleportProxy, "proxy.example.invalid:443"),
        ],
    )
    .unwrap();
    assert_eq!(draft.exec.command.as_deref(), Some("tsh"));
    assert_eq!(draft.exec.api_version.as_deref(), Some(V1_BETA1));
    assert_eq!(
        args(&draft),
        [
            "kube",
            "credentials",
            "--kube-cluster=fictional-kube",
            "--teleport-cluster=fictional-leaf",
            "--proxy=proxy.example.invalid:443",
        ]
    );
    validate_exec(&draft.exec);
}

#[test]
fn digital_ocean_requests_the_same_response_version_as_client_go() {
    let cluster_id = "00000000-0000-4000-8000-000000000001";
    let draft = render(
        PresetId::DigitalOcean,
        &[
            input(DigitalOceanClusterId, cluster_id),
            input(DigitalOceanContext, "fictional team"),
        ],
    )
    .unwrap();
    assert_eq!(draft.exec.command.as_deref(), Some("doctl"));
    assert_eq!(draft.exec.api_version.as_deref(), Some(V1_BETA1));
    assert_eq!(
        args(&draft),
        [
            "kubernetes",
            "cluster",
            "kubeconfig",
            "exec-credential",
            "--version=v1beta1",
            "--context=fictional team",
            cluster_id,
        ]
    );
    validate_exec(&draft.exec);
}

#[test]
fn deckhouse_uses_the_documented_oidc_command_scopes_and_ca() {
    let base64 = STANDARD.encode(CA);
    let inputs = [
        input(OidcIssuer, "https://dex.example.invalid/"),
        input(OidcClientId, "fictional-generator"),
        input(OidcClientSecret, "fictional-deckhouse-secret"),
        input(OidcCertificateAuthorityData, &base64),
    ];
    let draft = render(PresetId::Deckhouse, &inputs).unwrap();
    assert_eq!(draft.exec.command.as_deref(), Some("kubectl"));
    assert_eq!(draft.exec.api_version.as_deref(), Some(V1_BETA1));
    assert_eq!(
        args(&draft),
        [
            "oidc-login",
            "get-token",
            "--oidc-issuer-url=https://dex.example.invalid/",
            "--oidc-client-id=fictional-generator",
            "--oidc-client-secret=fictional-deckhouse-secret",
            "--oidc-extra-scope=email",
            "--oidc-extra-scope=profile",
            "--oidc-extra-scope=groups",
            "--oidc-extra-scope=offline_access",
            "--oidc-extra-scope=audience:server:client_id:kubernetes",
            &format!("--certificate-authority-data={base64}"),
        ]
    );
    assert_eq!(draft.secret_args, [4]);
    assert_eq!(
        render(PresetId::Deckhouse, &inputs[..2]),
        Err(PresetError::Missing(OidcClientSecret))
    );
    validate_exec(&draft.exec);
}

#[test]
fn custom_leaves_the_user_free_to_enter_a_command() {
    let draft = render(PresetId::Custom, &[]).unwrap();
    assert_eq!(draft.exec, ExecConfig::default());
    assert!(draft.secret_args.is_empty());
    assert!(draft.secret_env.is_empty());
    assert_eq!(
        render(PresetId::Custom, &[input(AwsRegion, "us-west-2")]),
        Err(PresetError::Unexpected(AwsRegion))
    );
}

#[test]
fn required_inputs_cannot_be_omitted_duplicated_or_injected_as_flags() {
    assert_eq!(
        render(PresetId::AwsEks, &[input(AwsRegion, "us-west-2")]),
        Err(PresetError::Missing(EksClusterName))
    );
    assert_eq!(
        render(
            PresetId::AwsEks,
            &[
                input(EksClusterName, "fictional"),
                input(AwsRegion, "us-west-2"),
                input(AwsRegion, "us-west-1"),
            ],
        ),
        Err(PresetError::Duplicate(AwsRegion))
    );
    for id in ["--access-token", "fictional-display-name", "not-a-uuid"] {
        assert_eq!(
            render(PresetId::DigitalOcean, &[input(DigitalOceanClusterId, id)]),
            Err(PresetError::Invalid(DigitalOceanClusterId))
        );
    }
}

#[test]
fn invalid_issuers_and_credential_material_fail_without_returning_values() {
    let client = input(OidcClientId, "fictional");
    for url in [
        "issuer.example.invalid",
        "http://issuer.example.invalid/",
        "https://credential@example.invalid/",
        "https://issuer.example.invalid?credential=query",
        "https://issuer.example.invalid/#credential",
    ] {
        let reply = render(
            PresetId::OidcLogin,
            &[input(OidcIssuer, url), client.clone()],
        );
        assert_eq!(reply, Err(PresetError::Invalid(OidcIssuer)));
        assert!(!format!("{reply:?}").contains(url));
    }
    let issuer = input(OidcIssuer, "https://issuer.example.invalid/");
    let invalid_ca = input(OidcCertificateAuthorityData, "ZmFrZS1jZXJ0");
    assert_eq!(
        render(
            PresetId::OidcLogin,
            &[issuer.clone(), client.clone(), invalid_ca]
        ),
        Err(PresetError::Invalid(OidcCertificateAuthorityData))
    );
    assert_eq!(
        render(
            PresetId::OidcLogin,
            &[issuer, client, input(OidcClientSecret, "fictional\nvalue")]
        ),
        Err(PresetError::Invalid(OidcClientSecret))
    );
}

fn render_oidc_ca(id: PresetId, value: &str) -> Result<PresetDraft, PresetError> {
    render(
        id,
        &[
            input(OidcIssuer, "https://issuer.example.invalid/"),
            input(OidcClientId, "fictional"),
            input(OidcClientSecret, "fictional-client-secret"),
            input(OidcCertificateAuthorityData, value),
        ],
    )
}

fn check_wrapped_ca(id: PresetId) {
    let base64 = STANDARD.encode(CA);
    let wrapped = format!(
        "{}\r\n",
        base64
            .as_bytes()
            .chunks(76)
            .map(|line| std::str::from_utf8(line).unwrap())
            .collect::<Vec<_>>()
            .join("\r\n")
    );
    let plain = render_oidc_ca(id, &base64).unwrap();
    let ca_flag = format!("--certificate-authority-data={base64}");
    assert_eq!(args(&plain).last().copied(), Some(ca_flag.as_str()));
    assert_eq!(render_oidc_ca(id, &wrapped), Ok(plain.clone()));
    assert_eq!(render_oidc_ca(id, &format!("{base64}\n")), Ok(plain));
}

#[test]
fn oidc_normalizes_ca_with_crlf_and_trailing_lf() {
    check_wrapped_ca(PresetId::OidcLogin);
}

#[test]
fn deckhouse_normalizes_ca_with_crlf_and_trailing_lf() {
    check_wrapped_ca(PresetId::Deckhouse);
}

#[test]
fn ca_rejects_non_base64_controls_and_invalid_bundle_contents() {
    let base64 = STANDARD.encode(CA);
    let mixed = STANDARD.encode(format!("{CA}\nnot-a-certificate\n"));
    let invalid = [
        format!("\t{base64}"),
        format!("{}\u{2028}", base64),
        format!("{}\0", base64),
        format!("{base64} "),
        mixed,
    ];
    for id in [PresetId::OidcLogin, PresetId::Deckhouse] {
        for value in &invalid {
            assert_eq!(
                render_oidc_ca(id, value),
                Err(PresetError::Invalid(OidcCertificateAuthorityData))
            );
        }
    }
}

#[test]
fn wrapped_ca_remains_bounded_before_and_after_decoding() {
    let at_limit = format!("{CA}{}", "\n".repeat(MAX_PEM_BYTES - CA.len()));
    let base64 = STANDARD.encode(&at_limit);
    let wrapped = format!("{}\r\n{}", &base64[..76], &base64[76..]);
    let draft = render_oidc_ca(PresetId::OidcLogin, &wrapped).unwrap();
    assert!(args(&draft).last().unwrap().ends_with(&base64));

    let invalid = Err(PresetError::Invalid(OidcCertificateAuthorityData));
    let over_limit = STANDARD.encode(format!("{at_limit}\n"));
    assert_eq!(render_oidc_ca(PresetId::OidcLogin, &over_limit), invalid);

    let too_much_wrapping = format!(
        "{}{}",
        STANDARD.encode(CA),
        "\n".repeat(MAX_PEM_BYTES / 3 * 8)
    );
    assert_eq!(
        render_oidc_ca(PresetId::OidcLogin, &too_much_wrapping),
        invalid
    );
}
