use super::*;
use crate::inspect::{secrets, time::UnixTime};
use crate::model::{History, Kubeconfig};

const NOW: UnixTime = UnixTime(1_800_000_000);
const BASIC: &str = "# fictional inputs\nusers:\n- name: person\n  user:\n    username: user\n    password: old-fictional-password\n    future: keep # unknown\ncontexts:\n- name: a\n  context: { user: person, cluster: server }\n- name: b\n  context: { user: person, cluster: server }\nclusters:\n- name: server\n  cluster: { server: 'https://host.invalid' }\n";
const EXEC: &str = "users:\n- name: person\n  user:\n    exec:\n      command: fictional-plugin\n      apiVersion: client.authentication.k8s.io/v1\n      interactiveMode: Never\n      provideClusterInfo: false\n      args:\n      - get-token # keep it\n      - --token\n      - fictional-positional-token\n      - --prefix=normal\n      env:\n      - name: SOME_TOKEN\n        value: fictional-env-token # preserve\n        unknown: preserve\n      - name: REGION\n        value: fictional-region\n";

fn set(text: &str) -> Change<String> {
    Change::Set(text.to_owned())
}

fn selected(draft: &Draft, text: &str) -> Result<Plan, Problem> {
    let model = Kubeconfig::parse(text).unwrap();
    plan(
        &model,
        Target::Existing(0),
        draft,
        NOW,
        false,
        &Policy::new(&SecretPatterns::default()),
    )
}

fn apply(text: &str, change: &Plan) -> String {
    let mut history = History::new(Kubeconfig::parse(text).unwrap(), 10);
    history.apply_group(&change.operations).unwrap();
    let applied = history.model().document().render();
    assert!(history.undo().unwrap());
    assert_eq!(history.model().document().render(), text);
    applied
}

fn args(order: &[usize]) -> Vec<ArgumentEdit> {
    order
        .iter()
        .map(|pos| ArgumentEdit {
            original: Some(*pos),
            ..ArgumentEdit::default()
        })
        .collect()
}

fn env(order: &[usize]) -> Vec<EnvironmentEdit> {
    order
        .iter()
        .map(|pos| EnvironmentEdit {
            original: Some(*pos),
            ..EnvironmentEdit::default()
        })
        .collect()
}

#[test]
fn projects_context_references_and_scoped_duplicate_names() {
    let text = BASIC.replace(
        "contexts:",
        "- name: person\n  user: {}\n- a-malformed-user\ncontexts:",
    );
    let model = Kubeconfig::parse(&text).unwrap();
    let patterns = SecretPatterns::default();
    let rules = Policy::new(&patterns);
    let output = detail(&model, 0, NOW, false, &rules).unwrap();
    assert_eq!(
        output.contexts,
        Some(vec![Some("a".into()), Some("b".into())])
    );
    assert!(output.ambiguous);
    assert_eq!(output.extra_keys, ["future"]);
    assert!(detail(&model, 2, NOW, false, &rules).is_err());
    let change = plan(
        &model,
        Target::Existing(0),
        &Draft {
            text: vec![(Field::Name, set("changed"))],
            ..Draft::default()
        },
        NOW,
        false,
        &rules,
    )
    .unwrap();
    let output = apply(&text, &change);
    assert_eq!(output.matches("user: person").count(), 2);
    assert!(output.contains("a-malformed-user"));
}

#[test]
fn rename_and_conflict_repair_update_both_references_in_one_group() {
    let draft = Draft {
        text: vec![
            (Field::Name, set("changed")),
            (Field::Token, set("fictional-token")),
            (Field::TokenFile, set("relative-token.txt")),
        ],
        ..Draft::default()
    };
    let change = selected(&draft, BASIC).unwrap();
    assert_eq!(
        change.effects,
        [
            Effect {
                field: Field::Username,
                row: None
            },
            Effect {
                field: Field::Password,
                row: None
            },
        ]
    );
    assert!(!format!("{draft:?} {change:?}").contains("fictional-token"));
    let output = apply(BASIC, &change);
    assert_eq!(output.matches("user: changed").count(), 2);
    assert!(output.contains("future: keep # unknown"));
    assert!(output.contains("# fictional inputs"));
    assert!(output.contains("tokenFile: relative-token.txt"));
    assert!(output.contains("token: fictional-token"));
    assert!(!output.contains("old-fictional-password"));
}

#[test]
fn creates_a_named_empty_user_when_the_list_is_absent() {
    let text = "# source\npreferences: {}\n";
    let model = Kubeconfig::parse(text).unwrap();
    let patterns = SecretPatterns::default();
    let rules = Policy::new(&patterns);
    let draft = Draft {
        text: vec![(Field::Name, set("new-user"))],
        ..Draft::default()
    };
    let change = plan(&model, Target::New, &draft, NOW, false, &rules).unwrap();
    let output = apply(text, &change);
    assert!(output.contains("user: {}"));
    assert!(output.contains("name: new-user"));
    assert!(output.contains("# source"));
}

#[test]
fn draft_without_changes_keeps_history_and_redo() {
    let model = Kubeconfig::parse(BASIC).unwrap();
    let change = selected(
        &Draft {
            text: vec![(Field::Name, set("changed"))],
            ..Draft::default()
        },
        BASIC,
    )
    .unwrap();
    let mut history = History::new(model, 10);
    history.apply_group(&change.operations).unwrap();
    assert!(history.undo().unwrap());
    let no_change = selected(
        &Draft {
            text: vec![(Field::Name, set("person"))],
            ..Draft::default()
        },
        BASIC,
    )
    .unwrap();
    assert!(no_change.operations.is_empty());
    assert!(
        selected(
            &Draft {
                text: vec![(Field::Name, Change::Remove)],
                ..Draft::default()
            },
            BASIC
        )
        .is_err()
    );
    history.apply_group(&no_change.operations).unwrap();
    assert!(history.redo().unwrap());
}

#[test]
fn presence_and_explicit_false_are_preserved() {
    let model = Kubeconfig::parse(EXEC).unwrap();
    let patterns = SecretPatterns::default();
    let rules = Policy::new(&patterns);
    let form = detail(&model, 0, NOW, true, &rules).unwrap();
    assert_eq!(form.provide_cluster_info, Value::Present(false));
    assert_ne!(form.provide_cluster_info, Value::Absent);
    let Value::Present(args) = form.arguments else {
        panic!("args");
    };
    assert_eq!(args[2].value, Value::Protected);
    let Value::Present(env) = form.environment else {
        panic!("env");
    };
    assert_eq!(env[1].value, Value::Protected);
    assert!(!format!("{env:?}").contains("fictional-region"));
}

#[test]
fn move_arguments_and_set_one_environment_name_preserves_comments_and_values() {
    let mut environment = env(&[0, 1]);
    environment[1].name = set("RENAMED");
    let draft = Draft {
        arguments: Change::Set(args(&[3, 0, 1, 2])),
        environment: Change::Set(environment),
        ..Draft::default()
    };
    let result = selected(&draft, EXEC).unwrap();
    let changed = apply(EXEC, &result);
    assert!(changed.contains("- --prefix=normal\n      - get-token # keep it"));
    assert!(changed.contains("fictional-env-token # preserve"));
    assert!(changed.contains("unknown: preserve"));
    assert!(changed.contains("name: RENAMED"));
    assert!(changed.contains("provideClusterInfo: false"));
}

#[test]
fn moving_an_automatic_secret_after_an_unrelated_flag_requires_protection() {
    let moved = args(&[0, 1, 3, 2]);
    let draft = |arguments| Draft {
        arguments: Change::Set(arguments),
        ..Draft::default()
    };
    assert_eq!(
        selected(&draft(moved.clone()), EXEC).unwrap_err(),
        Field::ExecArguments.problem(Reason::Conflict)
    );
    let mut protected = moved;
    protected[3].mode = Change::Set(Mode::Secret);
    let result = selected(&draft(protected), EXEC).unwrap();
    let changed = apply(EXEC, &result);
    assert!(changed.contains("fictional-positional-token"));
    let reopened = Kubeconfig::parse(&changed).unwrap();
    let redacted = secrets::redact(&reopened, &SecretPatterns::default()).unwrap();
    assert!(!redacted.text().contains("fictional-positional-token"));
}

#[test]
fn changing_env_name_keeps_old_secret_hidden() {
    let model = Kubeconfig::parse(EXEC).unwrap();
    let patterns = SecretPatterns::default();
    let env_names = |name: &str| name.ends_with("_TOKEN");
    let rules = Policy {
        environment_secret: Some(&env_names),
        ..Policy::new(&patterns)
    };
    let form = detail(&model, 0, NOW, true, &rules).unwrap();
    let Value::Present(env_rows) = form.environment else {
        panic!("env");
    };
    assert_eq!(env_rows[0].value, Value::Protected);
    assert_eq!(env_rows[1].value, Value::Present("fictional-region".into()));
    let mut entries = env(&[0, 1]);
    entries[0].name = set("REGION_ALT");
    let draft = |environment| Draft {
        environment: Change::Set(environment),
        ..Draft::default()
    };
    assert_eq!(
        plan(
            &model,
            Target::Existing(0),
            &draft(entries.clone()),
            NOW,
            true,
            &rules
        )
        .unwrap_err(),
        Field::ExecEnvironment.problem(Reason::Conflict)
    );
    entries[0].mode = Change::Set(Mode::Secret);
    let change = plan(
        &model,
        Target::Existing(0),
        &draft(entries),
        NOW,
        true,
        &rules,
    )
    .unwrap();
    let output = apply(EXEC, &change);
    assert!(output.contains("name: REGION_ALT"));
    assert!(output.contains("fictional-env-token"));
    let updated = Kubeconfig::parse(&output).unwrap();
    let form = detail(
        &updated,
        0,
        NOW,
        true,
        &Policy {
            reviewed_modes: true,
            ..rules
        },
    )
    .unwrap();
    let Value::Present(env_rows) = form.environment else {
        panic!("env");
    };
    assert_eq!(env_rows[0].value, Value::Protected);
}

#[test]
fn a_same_shape_external_reorder_masks_every_marked_collection_row() {
    let mut marks = args(&[0, 1, 2, 3]);
    marks[0].mode = Change::Set(Mode::Secret);
    let draft = Draft {
        arguments: Change::Set(marks),
        ..Draft::default()
    };
    let change = selected(&draft, EXEC).unwrap();
    let edited = apply(EXEC, &change);
    let external = edited
        .replace("get-token # keep it", "temporary-row")
        .replace("--prefix=normal", "get-token")
        .replace("temporary-row", "--prefix=normal");
    let model = Kubeconfig::parse(&external).unwrap();
    let patterns = SecretPatterns::default();
    let rules = Policy::new(&patterns);
    let output = detail(&model, 0, NOW, true, &rules).unwrap();
    assert!(output.modes_need_review);
    let Value::Present(args) = output.arguments else {
        panic!("arguments")
    };
    assert!(args.iter().all(|arg| arg.value == Value::Protected));
    let redacted = secrets::redact(&model, &patterns).unwrap();
    assert!(!redacted.text().contains("- get-token"));
    assert!(!redacted.text().contains("fictional-positional-token"));
}

#[test]
fn provider_and_impersonation_map_keys_rename_without_touching_other_values() {
    let text = "users:\n- name: person\n  user:\n    auth-provider:\n      name: oidc\n      config:\n        idp-issuer-url: https://issuer.invalid\n        client-id: fictional-client\n        key-before: fictional-old # preserve comment\n    as: impersonated\n    as-user-extra:\n      old: [one, two] # keep extra comment\n";
    let draft = Draft {
        provider_config: Change::Set(vec![
            ProviderEdit {
                original: Some(0),
                ..ProviderEdit::default()
            },
            ProviderEdit {
                original: Some(1),
                ..ProviderEdit::default()
            },
            ProviderEdit {
                original: Some(2),
                name: set("key-after"),
                ..ProviderEdit::default()
            },
        ]),
        user_extra: Change::Set(vec![ExtraEdit {
            original: Some(0),
            name: set("new"),
            ..ExtraEdit::default()
        }]),
        ..Draft::default()
    };
    let change = selected(&draft, text).unwrap();
    let output = apply(text, &change);
    assert!(output.contains("key-after: fictional-old # preserve comment"));
    assert!(output.contains("new: [one, two] # keep extra comment"));
    assert!(output.contains("client-id: fictional-client"));
}

#[test]
fn first_environment_and_arg_rows_parse_with_unknown_sibling_fields() {
    let draft = Draft {
        text: vec![
            (Field::ExecCommand, set("fictional-plugin")),
            (
                Field::ExecApiVersion,
                set("client.authentication.k8s.io/v1"),
            ),
            (Field::ExecInteractiveMode, set("Never")),
        ],
        arguments: Change::Set(vec![ArgumentEdit {
            value: set("fictional argument with spaces"),
            mode: Change::Set(Mode::Secret),
            ..ArgumentEdit::default()
        }]),
        environment: Change::Set(vec![EnvironmentEdit {
            name: set("FICTIONAL"),
            value: set("fictional-environment"),
            ..EnvironmentEdit::default()
        }]),
        ..Draft::default()
    };
    let change = selected(&draft, BASIC).unwrap();
    let text = apply(BASIC, &change);
    assert!(text.contains("fictional argument with spaces"));
    assert!(text.contains("fictional-environment"));
    assert!(text.contains("future: keep # unknown"));
}

#[test]
fn replacing_a_certificate_representation_requires_review_and_leaves_other_errors() {
    let source = "users:\n- name: person\n  user:\n    client-certificate-data: fictional-invalid-data\n    client-key: key.pem\n    as-groups: [group]\n";
    let draft = Draft {
        text: vec![(Field::ClientCertificate, set("selected-cert.pem"))],
        ..Draft::default()
    };
    let change = selected(&draft, source).unwrap();
    assert_eq!(
        change.effects,
        [Effect {
            field: Field::ClientCertificateData,
            row: None
        }]
    );
    let changed = apply(source, &change);
    assert!(changed.contains("client-certificate: selected-cert.pem"));
    assert!(changed.contains("as-groups: [group]"));
    assert!(!changed.contains("fictional-invalid-data"));
    let invalid = Draft {
        text: vec![
            (Field::ClientCertificate, set("selected-cert.pem")),
            (Field::ClientCertificateData, set("invalid")),
        ],
        ..Draft::default()
    };
    assert_eq!(
        selected(&invalid, source).unwrap_err(),
        Field::ClientCertificateData.problem(Reason::Conflict)
    );
}

#[test]
fn reviewed_positions_restore_nonsecret_argument_output() {
    let mut marks = args(&[0, 1, 2, 3]);
    marks[0].mode = Change::Set(Mode::Secret);
    let change = selected(
        &Draft {
            arguments: Change::Set(marks),
            ..Draft::default()
        },
        EXEC,
    )
    .unwrap();
    let edited = apply(EXEC, &change);
    let model = Kubeconfig::parse(&edited).unwrap();
    let patterns = SecretPatterns::default();
    let rules = Policy::new(&patterns);
    let review = plan(
        &model,
        Target::Existing(0),
        &Draft {
            review_modes: true,
            ..Draft::default()
        },
        NOW,
        false,
        &rules,
    )
    .unwrap();
    assert!(review.operations.is_empty());
    assert_eq!(
        review.effects,
        [Effect {
            field: Field::Extensions,
            row: None
        }]
    );
    let unreviewed = secrets::redact(&model, &patterns).unwrap();
    assert!(!unreviewed.text().contains("--prefix=normal"));
    let approved = secrets::redact_with_user_review(&model, &patterns, &[0]).unwrap();
    assert!(approved.text().contains("--prefix=normal"));
    assert!(!approved.text().contains("- get-token"));
    assert!(!approved.text().contains("fictional-positional-token"));
}

#[test]
fn unknown_argument_policy_masks_all_values_with_no_exported_prefixes() {
    let model = Kubeconfig::parse(EXEC).unwrap();
    let policy = Policy {
        argument_patterns: None,
        environment_secret: None,
        reviewed_modes: false,
    };
    let detail = detail(&model, 0, NOW, false, &policy).unwrap();
    let Value::Present(args) = detail.arguments else {
        panic!("args");
    };
    assert!(
        args.iter()
            .all(|arg| arg.value == Value::Protected && arg.prefix == Value::Absent)
    );
}

#[test]
fn replacing_provider_with_exec_reviews_the_full_removed_subtree() {
    let text = "users:\n- name: person\n  user:\n    auth-provider:\n      name: oidc\n      config: {idp-issuer-url: https://issuer.invalid, client-id: fictional-client, client-secret: fictional-secret}\n    x-preserve: true\n";
    let draft = Draft {
        text: vec![
            (Field::ExecCommand, set("fictional-plugin")),
            (
                Field::ExecApiVersion,
                set("client.authentication.k8s.io/v1"),
            ),
            (Field::ExecInteractiveMode, set("Never")),
        ],
        arguments: Change::Set(vec![ArgumentEdit {
            value: set("fictional literal arg"),
            ..ArgumentEdit::default()
        }]),
        ..Draft::default()
    };
    let change = selected(&draft, text).unwrap();
    assert_eq!(
        change.effects,
        [Effect {
            field: Field::Provider,
            row: None
        }]
    );
    let result = apply(text, &change);
    assert!(!result.contains("auth-provider"));
    assert!(!result.contains("fictional-secret"));
    assert!(result.contains("x-preserve: true"));
    assert!(result.contains("fictional literal arg"));
}

#[test]
fn removing_a_manual_mark_cannot_disclose_the_secret_part_of_an_inline_flag() {
    let source = EXEC.replace("--prefix=normal", "--token=fictional-inline-token");
    let mut marks = args(&[0, 1, 2, 3]);
    marks[3].mode = Change::Set(Mode::Secret);
    let initial = selected(
        &Draft {
            arguments: Change::Set(marks),
            ..Draft::default()
        },
        &source,
    )
    .unwrap();
    let marked = apply(&source, &initial);
    let model = Kubeconfig::parse(&marked).unwrap();
    let patterns = SecretPatterns::default();
    let trusted = Policy {
        reviewed_modes: true,
        ..Policy::new(&patterns)
    };
    let mut rows = args(&[0, 1, 2, 3]);
    rows[3].mode = Change::Set(Mode::Text);
    rows[3].value = set("--public=fictional-inline-token");
    let draft = Draft {
        arguments: Change::Set(rows),
        ..Draft::default()
    };
    assert_eq!(
        plan(&model, Target::Existing(0), &draft, NOW, false, &trusted).unwrap_err(),
        Field::ExecArguments.problem(Reason::Conflict)
    );
}

#[test]
fn clearing_exec_includes_its_row_metadata_in_one_change() {
    let mut marks = args(&[0, 1, 2, 3]);
    marks[1].mode = Change::Set(Mode::Secret);
    let marked = apply(
        EXEC,
        &selected(
            &Draft {
                arguments: Change::Set(marks),
                ..Draft::default()
            },
            EXEC,
        )
        .unwrap(),
    );
    let change = selected(
        &Draft {
            clear_exec: true,
            provide_cluster_info: Change::Remove,
            arguments: Change::Remove,
            environment: Change::Remove,
            ..Draft::default()
        },
        &marked,
    )
    .unwrap();
    assert_eq!(
        change.effects,
        [Effect {
            field: Field::Exec,
            row: None
        }]
    );
    let output = apply(&marked, &change);
    assert!(!output.contains("exec:"));
    assert!(!output.contains("kubesmith.pro.mihalych/exec-value-types"));
}

#[test]
fn redaction_refuses_a_malformed_argument_collection_with_secret_metadata() {
    let source = "users:\n- name: person\n  user:\n    exec:\n      command: fictional-command\n      args: fictional_secret_marker_9\n    extensions:\n    - name: kubesmith.pro.mihalych/exec-value-types\n      extension: {version: '1', args: s, env: ''}\n";
    let model = Kubeconfig::parse(source).unwrap();
    let result = secrets::redact(&model, &SecretPatterns::default()).unwrap_err();
    assert!(matches!(result, secrets::RedactError::CannotReplace { .. }));
    assert!(!format!("{result:?} {result}").contains("fictional_secret_marker_9"));
}

#[test]
fn renaming_a_user_does_not_introduce_its_existing_missing_command_error() {
    let source = "users:\n- name: person\n  user:\n    exec:\n      apiVersion: client.authentication.k8s.io/v1\n      interactiveMode: Never\n";
    let change = selected(
        &Draft {
            text: vec![(Field::Name, set("new-person"))],
            ..Draft::default()
        },
        source,
    )
    .unwrap();
    let applied = apply(source, &change);
    assert_eq!(applied, source.replace("name: person", "name: new-person"));
}

#[test]
fn recognized_argument_masks_are_never_written_into_a_working_credential() {
    let source = EXEC.replace("--prefix=normal", "--token=fictional-inline-token");
    for placeholder in ["<masked>", "<redacted>"] {
        let mut inline = args(&[0, 1, 2, 3]);
        inline[3].value = set(&format!("--token={placeholder}"));
        let problem = selected(
            &Draft {
                arguments: Change::Set(inline),
                ..Draft::default()
            },
            &source,
        )
        .unwrap_err();
        assert_eq!(problem, Field::ExecArguments.problem(Reason::Invalid));

        let mut following = args(&[0, 1, 2, 3]);
        following[2].value = set(placeholder);
        assert!(
            selected(
                &Draft {
                    arguments: Change::Set(following),
                    ..Draft::default()
                },
                &source
            )
            .is_err()
        );
    }
}

#[test]
fn untouched_imported_argument_placeholders_stay_as_they_are() {
    let source = EXEC
        .replace("--prefix=normal", "--token=<redacted>")
        .replace("fictional-positional-token", "<masked>");
    let mut rows = args(&[0, 1, 2, 3]);
    rows[0].value = set("new-command-argument");
    let change = selected(
        &Draft {
            arguments: Change::Set(rows),
            ..Draft::default()
        },
        &source,
    )
    .unwrap();
    let applied = apply(&source, &change);
    assert_eq!(
        applied,
        source.replace("get-token # keep it", "new-command-argument # keep it")
    );
}

#[test]
fn manually_protected_argument_cannot_store_a_placeholder() {
    for placeholder in ["<masked>", "<redacted>"] {
        let mut rows = args(&[0, 1, 2, 3]);
        rows[3].value = set(&format!("--worker-config={placeholder}"));
        rows[3].mode = Change::Set(Mode::Secret);
        assert_eq!(
            selected(
                &Draft {
                    arguments: Change::Set(rows),
                    ..Draft::default()
                },
                EXEC
            )
            .unwrap_err(),
            Field::ExecArguments.problem(Reason::Invalid)
        );
    }
}

#[test]
fn rename_admission_consumes_only_the_same_error_for_the_selected_user() {
    use crate::validation::{self, Code, Options};

    let source = "users:\n- name: person\n  user:\n    exec: {apiVersion: client.authentication.k8s.io/v1, interactiveMode: Never}\n- name: person\n  user:\n    exec: {apiVersion: client.authentication.k8s.io/v1, interactiveMode: Never}\n";
    let model = Kubeconfig::parse(source).unwrap();
    let plan = selected(
        &Draft {
            text: vec![(Field::Name, set("new-person"))],
            ..Draft::default()
        },
        source,
    )
    .unwrap();
    let changed = Kubeconfig::parse(&apply(source, &plan)).unwrap();
    let before = validation::validate(&model, &Options::new(NOW));
    let after = validation::validate(&changed, &Options::new(NOW));
    assert!(plan.introduced_errors(&model, &before, &after).is_empty());

    let repeated = after
        .iter()
        .find(|item| {
            item.code == Code::ExecCommandMissing
                && item.path.segments().starts_with(item_path(0).segments())
        })
        .unwrap()
        .clone();
    let mut unrelated = after
        .iter()
        .find(|item| {
            item.code == Code::ExecCommandMissing
                && item.path.segments().starts_with(item_path(1).segments())
        })
        .unwrap()
        .clone();
    let (_, display) = unrelated
        .args
        .iter_mut()
        .find(|(key, _)| *key == "user")
        .unwrap();
    assert_eq!(display, "person");
    "new-person".clone_into(display);
    let changed_related = repeated.clone().related(Field::ExecApiVersion.path(0));
    let extra = [repeated, unrelated, changed_related];
    let adversarial = after.into_iter().chain(extra.clone()).collect::<Vec<_>>();
    assert_eq!(plan.introduced_errors(&model, &before, &adversarial), extra);
}

#[test]
fn replacing_a_marked_inline_argument_cannot_move_its_secret_into_a_visible_prefix() {
    let source = EXEC.replace("--prefix=normal", "--token=fictional-inline-token");
    let mut marks = args(&[0, 1, 2, 3]);
    marks[3].mode = Change::Set(Mode::Secret);
    let initial = selected(
        &Draft {
            arguments: Change::Set(marks),
            ..Draft::default()
        },
        &source,
    )
    .unwrap();
    let marked = apply(&source, &initial);
    let model = Kubeconfig::parse(&marked).unwrap();
    let patterns = SecretPatterns::new(&["*".to_owned()]).unwrap();
    let policy = Policy {
        reviewed_modes: true,
        ..Policy::new(&patterns)
    };
    for (value, expected) in [
        ("--fictional-inline-token=changed", Reason::Conflict),
        ("--token=<masked>", Reason::Invalid),
        ("--token=<redacted>", Reason::Invalid),
    ] {
        let mut rows = args(&[0, 1, 2, 3]);
        rows[3].value = set(value);
        let draft = Draft {
            arguments: Change::Set(rows),
            ..Draft::default()
        };
        assert_eq!(
            plan(&model, Target::Existing(0), &draft, NOW, false, &policy).unwrap_err(),
            Field::ExecArguments.problem(expected)
        );
    }
    let mut rows = args(&[0, 1, 2, 3]);
    rows[3].value = set("--token=changed");
    let draft = Draft {
        arguments: Change::Set(rows),
        ..Draft::default()
    };
    let plan = plan(&model, Target::Existing(0), &draft, NOW, false, &policy).unwrap();
    assert!(plan.effects.contains(&Effect {
        field: Field::ExecArguments,
        row: Some(3)
    }));
}
