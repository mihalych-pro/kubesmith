use super::Change::{Remove, Set};
use super::*;
use crate::inspect::{
    secrets::{self, SecretPatterns},
    time::UnixTime,
};
use crate::model::History;
use crate::validation::{Code, Options, Severity, validate};
use base64::{Engine as _, engine::general_purpose::STANDARD};

const NOW: UnixTime = UnixTime(1_798_761_600);
const CA: &str = include_str!("../../tests/fixtures/inspect/ca.pem");
const EXPIRED: &str = include_str!("../../tests/fixtures/inspect/expired.pem");
const KEY: &str = include_str!("../../tests/fixtures/inspect/ca.key");

fn parsed(text: &str) -> Kubeconfig {
    Kubeconfig::parse(text).unwrap()
}
fn new_draft() -> Draft {
    Draft {
        name: Set("lab".into()),
        server: Set("https://lab.invalid".into()),
        ..Draft::default()
    }
}
fn current(model: &Kubeconfig) -> Detail {
    detail(model, 0, NOW, false).unwrap()
}
fn change(model: &Kubeconfig, draft: &Draft) -> Plan {
    plan(model, Target::Existing(0), draft, false).unwrap()
}
fn checked_group(model: Kubeconfig, plan: &Plan) -> History {
    let before = model.document().render();
    let mut history = History::new(model, 2);
    history.apply_group(&plan.operations).unwrap();
    let after = history.model().document().render();
    assert_ne!(before, after);
    assert_eq!(history.next_len(false), Some(before.len()));
    assert_eq!(history.next_len(true), None);
    assert!(history.undo().unwrap());
    assert_eq!(history.model().document().render(), before);
    assert_eq!(history.next_len(false), None);
    assert_eq!(history.next_len(true), Some(after.len()));
    assert!(!history.is_changed());
    assert!(history.redo().unwrap());
    assert_eq!(history.model().document().render(), after);
    history
}

#[test]
fn create_on_an_absent_or_empty_list_and_distinguish_false() {
    for text in [
        "apiVersion: v1\n",
        "{}\n",
        "clusters: []\n",
        "clusters: null\n",
    ] {
        let model = parsed(text);
        let draft = Draft {
            disable_compression: Set(false),
            ..new_draft()
        };
        let group = plan(&model, Target::New, &draft, false).unwrap();
        assert_eq!(group.index, 0);
        let history = checked_group(model, &group);
        let result = current(history.model());
        assert_eq!(result.name, Value::Present("lab".into()));
        assert_eq!(result.server, Value::Present("https://lab.invalid".into()));
        assert_eq!(result.insecure_skip_tls_verify, Value::Absent);
        assert_eq!(result.disable_compression, Value::Present(false));
        assert_eq!(result.extensions, Some(vec![]));
        assert_eq!(result.contexts, Some(vec![]));
        assert!(result.diagnostics.is_empty());
    }
}

#[test]
fn unsafe_targets_and_wrong_collections_are_unavailable() {
    for text in ["null", "[]", "clusters: wrong", "clusters: {}"] {
        let model = parsed(text);
        assert_eq!(
            plan(&model, Target::New, &new_draft(), false)
                .unwrap_err()
                .reason,
            Reason::Unavailable
        );
    }
    for text in [
        "clusters: [null]",
        "clusters: [{name: lab, cluster: false}]",
        "clusters: []",
    ] {
        assert_eq!(
            detail(&parsed(text), 0, NOW, false).unwrap_err().reason,
            Reason::Unavailable
        );
    }
    let model = parsed(
        "clusters: [{name: lab, cluster: {server: https://lab.invalid, extensions: false}}]\ncontexts: wrong\n",
    );
    let result = current(&model);
    assert!(result.extensions.is_none() && result.contexts.is_none());
    assert_ne!(result.diagnostics, vec![]);
}

#[test]
fn select_duplicate_after_invalid_sibling_and_leave_references_at_remaining_name() {
    let model = parsed(
        "clusters:\n- 42\n- name: lab\n  cluster: {server: one.invalid:443}\n- name: lab\n  cluster: {server: two.invalid:443}\ncontexts:\n- name: first\n  context: {cluster: lab}\n- context: {cluster: lab}\n",
    );
    for index in [1, 2] {
        let result = detail(&model, index, NOW, false).unwrap();
        assert!(result.ambiguous);
        assert_eq!(result.contexts, Some(vec![Some("first".into()), None]));
        assert!(
            result
                .diagnostics
                .iter()
                .any(|entry| entry.diagnostic.code == Code::DuplicateName)
        );
    }
    let group = plan(
        &model,
        Target::Existing(2),
        &Draft {
            name: Set("new".into()),
            ..Draft::default()
        },
        false,
    )
    .unwrap();
    let history = checked_group(model, &group);
    let result = detail(history.model(), 2, NOW, false).unwrap();
    assert_eq!(result.server, Value::Present("two.invalid:443".into()));
    assert_eq!(result.contexts, Some(vec![]));
    assert_eq!(
        detail(history.model(), 1, NOW, false)
            .unwrap()
            .contexts
            .unwrap()
            .len(),
        2
    );
    assert!(history.model().document().render().contains("- 42"));
}

#[test]
fn rename_and_multi_field_edit_keep_comments_extensions_and_unknown_fields() {
    let model = parsed(
        "# start\nclusters:\n- name: lab # retain\n  unknown1: fictional-value\n  cluster:\n    server: lab.invalid:443\n    unknown2: {token: fictional-marker}\n    extensions:\n    - name: ext\n      extension: {private: fictional-secret}\ncontexts:\n- name: alpha\n  context: {cluster: lab}\n- name: beta\n  context: {cluster: lab}\n",
    );
    let draft = Draft {
        name: Set("café".into()),
        server: Set("https://other.invalid".into()),
        disable_compression: Set(true),
        ..Draft::default()
    };
    let group = change(&model, &draft);
    let history = checked_group(model, &group);
    let result = current(history.model());
    assert_eq!(result.name, Value::Present("café".into()));
    assert_eq!(
        result.contexts,
        Some(vec![Some("alpha".into()), Some("beta".into())])
    );
    assert_eq!(result.extra_keys, ["unknown1", "unknown2"]);
    assert_eq!(result.extensions, Some(vec![Some("ext".into())]));
    let text = history.model().document().render();
    for kept in [
        "# start",
        "# retain",
        "fictional-value",
        "fictional-marker",
        "fictional-secret",
    ] {
        assert!(text.contains(kept));
    }
    assert_eq!(result.disable_compression, Value::Present(true));
    assert_eq!(
        result.server,
        Value::Present("https://other.invalid".into())
    );
}

#[test]
fn refusal_and_identical_values_preserve_redo_and_literal_bytes() {
    let text = "clusters:\n- name: lab\n  cluster:\n    server: 'lab.invalid:443'\n    disable-compression: off\n    tls-server-name: null\n";
    let model = parsed(text);
    let group = change(
        &model,
        &Draft {
            insecure_skip_tls_verify: Set(false),
            ..Draft::default()
        },
    );
    let mut history = checked_group(model, &group);
    assert!(history.undo().unwrap());
    let unchanged = Draft {
        server: Set("lab.invalid:443".into()),
        disable_compression: Set(false),
        proxy_url: Remove,
        ..Draft::default()
    };
    let empty = change(history.model(), &unchanged);
    assert!(empty.operations.is_empty());
    history.apply_group(&empty.operations).unwrap();
    assert_eq!(
        plan(history.model(), Target::New, &new_draft(), false).unwrap_err(),
        Field::Name.problem(Reason::Duplicate)
    );
    assert_eq!(history.model().document().render(), text);
    assert!(history.can_redo());
    assert!(history.redo().unwrap());
    assert!(
        history
            .model()
            .document()
            .render()
            .contains("server: 'lab.invalid:443'")
    );
    assert!(
        history
            .model()
            .document()
            .render()
            .contains("tls-server-name: null")
    );
}

#[test]
fn changed_values_must_be_valid_even_with_an_existing_error() {
    let model = parsed(
        "clusters: [{name: lab, cluster: {server: 'https://bad.invalid:99999', proxy-url: 'ftp://bad.invalid'}}]",
    );
    for invalid in [
        "host.invalid:443",
        "https://:443",
        "https://",
        "https://name.invalid:0",
        "https://name.invalid:",
        "http://host.invalid:65536",
        "https://bad port.invalid",
        "ftp://host.invalid",
        "https://name.invalid/%xy",
        "<masked>",
    ] {
        let draft = Draft {
            server: Set(invalid.into()),
            ..Draft::default()
        };
        assert_eq!(
            plan(&model, Target::Existing(0), &draft, false)
                .unwrap_err()
                .field,
            Field::Server
        );
    }
    for invalid in [
        "socks5:opaque",
        "ftp://proxy.invalid",
        "http://proxy.invalid:90000",
        "http://",
        "https://:1234",
    ] {
        let draft = Draft {
            proxy_url: Set(invalid.into()),
            ..Draft::default()
        };
        assert_eq!(
            plan(&model, Target::Existing(0), &draft, false)
                .unwrap_err()
                .field,
            Field::ProxyUrl
        );
    }
    for draft in [
        Draft {
            name: Set("   ".into()),
            ..new_draft()
        },
        Draft {
            name: Remove,
            ..new_draft()
        },
        Draft {
            server: Remove,
            ..new_draft()
        },
        Draft {
            server: Change::Keep,
            ..new_draft()
        },
    ] {
        assert_eq!(
            plan(&parsed("{}"), Target::New, &draft, false)
                .unwrap_err()
                .reason,
            Reason::Required
        );
    }
    let group = change(
        &model,
        &Draft {
            server: Set("HTTPS://[::1]:6443".into()),
            proxy_url: Set("socks5://proxy.invalid:1080".into()),
            ..Draft::default()
        },
    );
    let history = checked_group(model, &group);
    assert!(current(history.model()).diagnostics.is_empty());
}

#[test]
fn protected_addresses_are_kept_and_warn_about_data_retained_by_masked_export() {
    let model = parsed(
        "clusters:\n- name: lab\n  cluster:\n    server: https://dev:fictional-pass@lab.invalid/?key=fictional-query\n    proxy-url: socks5://proxy.invalid#fictional-fragment\n    certificate-authority: /fictional/private/ca.pem\n    private: fictional-secret\n",
    );
    let result = detail(&model, 0, NOW, true).unwrap();
    assert_eq!(result.server, Value::Protected);
    assert_eq!(result.proxy_url, Value::Protected);
    assert_eq!(result.certificate_authority, Value::Protected);
    assert!(result.server_query_or_fragment && result.proxy_query_or_fragment);
    assert_eq!(
        current(&model).certificate_authority,
        Value::Present("/fictional/private/ca.pem".into())
    );
    let draft = Draft {
        tls_server_name: Set("fictional-tls.invalid".into()),
        ..Draft::default()
    };
    let group = change(&model, &draft);
    assert!(group.effects.is_empty());
    let history = checked_group(model, &group);
    let copy = secrets::redact(history.model(), &SecretPatterns::default()).unwrap();
    let text = history.model().document().render();
    for value in [
        "fictional-pass",
        "fictional-query",
        "fictional-fragment",
        "fictional-secret",
    ] {
        assert!(text.contains(value));
    }
    assert!(!copy.text().contains("fictional-pass"));
    assert!(copy.text().contains("fictional-query") && copy.text().contains("fictional-fragment"));
    let replace = Draft {
        server: Set("https://fictional-user@host.invalid".into()),
        proxy_url: Remove,
        certificate_authority: Remove,
        ..Draft::default()
    };
    let review = plan(history.model(), Target::Existing(0), &replace, true).unwrap();
    assert_eq!(
        review.effects,
        [Field::Server, Field::ProxyUrl, Field::CertificateAuthority]
    );
    let debug = format!(
        "{result:?} {:?} {draft:?} {group:?} {replace:?} {review:?} {:?}",
        result.diagnostics,
        Bundle::Pem("fictional-input".into())
    );
    assert!(!debug.contains("fictional"));
}

#[test]
fn hide_ambiguous_urls_and_diagnostic_scheme_arguments() {
    for address in [
        "fictional-scheme://host.invalid?private",
        "user:fictional@host.invalid:8443",
        "https://fictional user@host.invalid",
        "https://host.invalid/#fictional",
    ] {
        let model = parsed(&format!(
            "clusters: [{{name: lab, cluster: {{server: '{address}'}}}}]"
        ));
        let result = current(&model);
        assert_eq!(result.server, Value::Protected);
        for finding in result.diagnostics {
            assert!(!format!("{:?}", finding.diagnostic).contains("fictional"));
        }
        assert_eq!(change(&model, &new_draft()).effects, [Field::Server]);
    }
}

#[test]
fn imported_conflict_reports_related_paths_and_both_repairs_are_undoable() {
    let text = "clusters:\n- name: lab\n  cluster:\n    server: lab.invalid:443\n    insecure-skip-tls-verify: true\n    certificate-authority: /fictional/not-read.pem\n";
    let model = parsed(text);
    let result = current(&model);
    let [finding] = result.diagnostics.as_slice() else {
        panic!("expected one TLS diagnostic")
    };
    assert_eq!(finding.field, Field::InsecureSkipTlsVerify);
    assert_eq!(finding.related, [Field::CertificateAuthority]);
    assert_eq!(finding.diagnostic.code, Code::TlsInsecureWithCa);
    for (draft, field) in [
        (
            Draft {
                insecure_skip_tls_verify: Set(false),
                ..Draft::default()
            },
            Field::InsecureSkipTlsVerify,
        ),
        (
            Draft {
                certificate_authority: Remove,
                ..Draft::default()
            },
            Field::CertificateAuthority,
        ),
    ] {
        let group = change(&model, &draft);
        assert_eq!(group.effects, [field]);
        assert_eq!(model.document().render(), text);
        let history = checked_group(model.clone(), &group);
        let diagnostics = validate(history.model(), &Options::new(NOW));
        assert!(
            diagnostics
                .iter()
                .all(|finding| finding.severity != Severity::Error)
        );
        if field == Field::CertificateAuthority {
            assert_eq!(diagnostics[0].code, Code::TlsInsecure);
        } else {
            assert!(diagnostics.is_empty());
        }
    }
}

#[test]
fn implicit_or_explicit_displacements_have_the_same_review_and_no_side_effects() {
    let text = "clusters:\n- name: lab\n  cluster:\n    server: lab.invalid:443\n    certificate-authority: ca.pem\n    certificate-authority-data: invalid-data\n";
    let model = parsed(text);
    assert_eq!(current(&model).certificate_authority_data, Value::Invalid);
    let enable = Draft {
        insecure_skip_tls_verify: Set(true),
        ..Draft::default()
    };
    let explicit = Draft {
        certificate_authority: Remove,
        certificate_authority_data: Remove,
        ..enable.clone()
    };
    let group = change(&model, &enable);
    assert_eq!(
        group.effects,
        [Field::CertificateAuthority, Field::CertificateAuthorityData]
    );
    assert_eq!(group, change(&model, &explicit));
    assert_ne!(enable, explicit);
    assert_eq!(model.document().render(), text);
    let history = checked_group(model, &group);
    let result = current(history.model());
    assert_eq!(result.diagnostics[0].diagnostic.code, Code::TlsInsecure);
    assert_eq!(result.certificate_authority, Value::Absent);
    assert_eq!(result.certificate_authority_data, Value::Absent);
    let replace = Draft {
        certificate_authority: Set("second.pem".into()),
        ..Draft::default()
    };
    let group = change(history.model(), &replace);
    assert_eq!(group.effects, [Field::InsecureSkipTlsVerify]);
    let history = checked_group(history.model().clone(), &group);
    let result = current(history.model());
    assert_eq!(result.insecure_skip_tls_verify, Value::Present(false));
    assert_eq!(
        result.certificate_authority,
        Value::Present("second.pem".into())
    );
    assert!(result.diagnostics.is_empty());
}

#[test]
fn a_new_bundle_displaces_both_conflicts_and_a_path_displaces_the_bundle() {
    let model = parsed(
        "clusters: [{name: lab, cluster: {server: 'lab.invalid:443', insecure-skip-tls-verify: true, certificate-authority: ca.pem}}]",
    );
    let draft = Draft {
        certificate_authority_data: Set(Bundle::Pem(CA.into())),
        ..Draft::default()
    };
    let group = change(&model, &draft);
    assert_eq!(
        group.effects,
        [Field::InsecureSkipTlsVerify, Field::CertificateAuthority]
    );
    let history = checked_group(model, &group);
    let result = current(history.model());
    assert_eq!(result.insecure_skip_tls_verify, Value::Present(false));
    assert_eq!(result.certificate_authority, Value::Absent);
    assert!(matches!(
        result.certificate_authority_data,
        Value::Present(_)
    ));
    let group = change(
        history.model(),
        &Draft {
            certificate_authority: Set("other.pem".into()),
            ..Draft::default()
        },
    );
    assert_eq!(group.effects, [Field::CertificateAuthorityData]);
    let history = checked_group(history.model().clone(), &group);
    assert_eq!(
        current(history.model()).certificate_authority_data,
        Value::Absent
    );
}

#[test]
fn incompatible_explicit_sets_are_refused_even_when_one_value_is_unchanged() {
    for skip in [true, false] {
        let model = parsed(&format!(
            "clusters: [{{name: lab, cluster: {{server: 'lab.invalid:443', insecure-skip-tls-verify: {skip}}}}}]"
        ));
        let draft = Draft {
            insecure_skip_tls_verify: Set(true),
            certificate_authority: Set("other.pem".into()),
            ..Draft::default()
        };
        assert_eq!(
            plan(&model, Target::Existing(0), &draft, false)
                .unwrap_err()
                .reason,
            Reason::Conflict
        );
    }
    let draft = Draft {
        certificate_authority: Set("other.pem".into()),
        certificate_authority_data: Set(Bundle::Pem(CA.into())),
        ..new_draft()
    };
    assert_eq!(
        plan(&parsed("{}"), Target::New, &draft, false)
            .unwrap_err()
            .reason,
        Reason::Conflict
    );
}

#[test]
fn strict_import_keeps_exact_pem_bytes_and_summarizes_first_certificate_and_any_expiry() {
    let pem = format!("{CA}\n{EXPIRED}").replace('\n', "\r\n");
    let text = STANDARD.encode(&pem);
    let first = crate::inspect::certificate::read_certificates(CA.as_bytes())
        .unwrap()
        .certificates
        .remove(0);
    for bundle in [
        Bundle::Pem(pem),
        Bundle::Base64(format!("{}\n{}", &text[..24], &text[24..])),
    ] {
        let model = parsed("{}");
        let draft = Draft {
            certificate_authority_data: Set(bundle),
            ..new_draft()
        };
        let group = plan(&model, Target::New, &draft, false).unwrap();
        let history = checked_group(model, &group);
        assert!(history.model().document().render().contains(&text));
        let result = current(history.model());
        let Value::Present(summary) = result.certificate_authority_data else {
            panic!("expected a summary")
        };
        assert_eq!(summary.count, 2);
        assert_eq!(summary.common_name, first.common_name);
        assert_eq!(summary.not_before, first.not_before);
        assert_eq!(summary.not_after, first.not_after);
        assert!(summary.expired);
        assert!(
            result
                .diagnostics
                .iter()
                .any(|finding| finding.diagnostic.code == Code::CertificateExpired)
        );
        assert!(change(history.model(), &draft).operations.is_empty());
    }
}

#[test]
fn strict_import_refuses_skipped_material_for_both_input_types() {
    let model = parsed("{}");
    for invalid in [
        String::new(),
        KEY.into(),
        format!("{CA}\n{KEY}"),
        format!("stray text\n{CA}"),
        format!("{CA}\nstray text"),
        format!("-----BEGIN CERTIFICATE-----\n{CA}"),
        format!("{CA}\n-----BEGIN CERTIFICATE-----"),
        format!("{CA}\n-----BEGIN CERTIFICATE-----\nYWJj\n-----END CERTIFICATE-----"),
        format!("{CA}\n-----BEGIN CERTIFICATE-----\nHeader: value\n-----END CERTIFICATE-----"),
        format!("{CA}\n-----BEGIN CERTIFICATE-----\n!\n-----END CERTIFICATE-----"),
    ] {
        assert_eq!(
            validate_pem(invalid.as_bytes()).unwrap_err().reason,
            Reason::Invalid
        );
        for input in [
            Bundle::Base64(STANDARD.encode(&invalid)),
            Bundle::Pem(invalid),
        ] {
            let draft = Draft {
                certificate_authority_data: Set(input),
                ..new_draft()
            };
            assert_eq!(
                plan(&model, Target::New, &draft, false).unwrap_err(),
                Field::CertificateAuthorityData.problem(Reason::Invalid)
            );
        }
    }
    assert!(Bundle::Base64("%%%".into()).encode().is_err());
}

#[test]
fn decoded_limit_is_inclusive_for_both_inputs() {
    let at_limit = format!("{CA}{}", " ".repeat(MAX_PEM_BYTES - CA.len()));
    validate_pem(at_limit.as_bytes()).unwrap();
    let encoded = STANDARD.encode(&at_limit);
    for bundle in [
        Bundle::Pem(at_limit.clone()),
        Bundle::Base64(encoded.clone()),
    ] {
        assert!(bundle.encode().unwrap() == encoded);
    }
    let over = format!("{at_limit} ");
    assert_eq!(
        validate_pem(over.as_bytes()).unwrap_err().reason,
        Reason::TooLarge
    );
    for bundle in [Bundle::Base64(STANDARD.encode(&over)), Bundle::Pem(over)] {
        assert_eq!(bundle.encode().unwrap_err().reason, Reason::TooLarge);
    }
}

#[test]
fn model_refuses_to_edit_a_referenced_anchor_or_replace_a_tree() {
    for text in [
        "clusters:\n- name: lab\n  cluster: &shared {server: old.invalid:443}\n- name: other\n  cluster: *shared\n",
        "clusters:\n- name: lab\n  cluster:\n    server: {key: fictional}\n",
        "source: &data {server: 'https://fictional@host.invalid'}\nclusters:\n- name: lab\n  cluster:\n    <<: *data\n",
    ] {
        let model = parsed(text);
        assert_eq!(
            plan(&model, Target::Existing(0), &new_draft(), false)
                .unwrap_err()
                .reason,
            Reason::Unavailable
        );
        assert_eq!(model.document().render(), text);
    }
}

#[test]
fn malformed_authority_requires_review_but_null_stays_untouched() {
    let model = parsed(
        "clusters:\n- name: lab\n  cluster:\n    server: lab.invalid:443\n    certificate-authority-data: 42\n    certificate-authority: null\n",
    );
    let draft = Draft {
        insecure_skip_tls_verify: Set(true),
        ..Draft::default()
    };
    let group = change(&model, &draft);
    assert_eq!(group.effects, [Field::CertificateAuthorityData]);
    let history = checked_group(model, &group);
    assert!(
        history
            .model()
            .document()
            .render()
            .contains("certificate-authority: null")
    );
    assert_eq!(
        current(history.model()).certificate_authority_data,
        Value::Absent
    );
}

#[test]
fn resubmitting_the_same_wrapped_authority_keeps_its_literal_yaml() {
    let encoded = STANDARD.encode(CA);
    let model = parsed(&format!(
        "clusters:\n- name: lab\n  cluster:\n    server: lab.invalid:443\n    certificate-authority-data: |\n      {}\n      {}\n",
        &encoded[..32],
        &encoded[32..]
    ));
    let draft = Draft {
        certificate_authority_data: Set(Bundle::Pem(CA.into())),
        ..Draft::default()
    };
    let group = change(&model, &draft);
    assert!(group.operations.is_empty() && group.effects.is_empty());
}

const INVALID_AUTHORITIES: &[&str] = &[
    "<server>:6443",
    "api.invalid\":6443",
    "api.invalid]:6443",
    "api.invalid>:6443",
    "[fe80::1%25en%22]:6443",
    "[fe80::1%25en%5d]:6443",
    "[fe80::1%25en]]:6443",
];

#[test]
fn unusable_hosts_are_refused_in_new_servers_and_proxies() {
    let model = parsed("{}");
    for authority in INVALID_AUTHORITIES {
        let draft = Draft {
            server: Set(format!("https://{authority}")),
            ..new_draft()
        };
        assert_eq!(
            plan(&model, Target::New, &draft, true).unwrap_err(),
            Field::Server.problem(Reason::Invalid)
        );
        let draft = Draft {
            proxy_url: Set(format!("socks5://{authority}")),
            ..new_draft()
        };
        assert_eq!(
            plan(&model, Target::New, &draft, true).unwrap_err(),
            Field::ProxyUrl.problem(Reason::Invalid)
        );
    }
}

#[test]
fn unusable_imported_hosts_are_protected_and_replacement_requires_review() {
    for authority in INVALID_AUTHORITIES {
        for prefix in ["https://", ""] {
            let model = parsed(&format!(
                "clusters:\n- name: lab\n  cluster:\n    server: '{prefix}{authority}'\n    proxy-url: 'https://{authority}'\n"
            ));
            let result = current(&model);
            assert_eq!(result.server, Value::Protected);
            assert_eq!(result.proxy_url, Value::Protected);
            let draft = Draft {
                proxy_url: Remove,
                ..new_draft()
            };
            assert_eq!(
                change(&model, &draft).effects,
                [Field::Server, Field::ProxyUrl]
            );
            let invalid = Draft {
                proxy_url: Set(format!("http://{authority}")),
                ..Draft::default()
            };
            assert_eq!(
                plan(&model, Target::Existing(0), &invalid, true).unwrap_err(),
                Field::ProxyUrl.problem(Reason::Invalid)
            );
        }
    }
}

#[test]
fn server_and_proxy_accept_ipv6_with_optional_ports_and_zone_ids() {
    for authority in [
        "[::1]",
        "[::1]:6443",
        "[fe80::1%25en0]:443",
        "10.0.0.1:6443",
    ] {
        let model = parsed("{}");
        let server = format!("https://{authority}/abc%20xyz");
        let proxy = format!("socks5://{authority}");
        let draft = Draft {
            server: Set(server.clone()),
            proxy_url: Set(proxy.clone()),
            ..new_draft()
        };
        let group = plan(&model, Target::New, &draft, true).unwrap();
        let history = checked_group(model, &group);
        let result = current(history.model());
        assert_eq!(result.server, Value::Present(server));
        assert_eq!(result.proxy_url, Value::Present(proxy));
        assert!(result.diagnostics.is_empty());
    }
}
