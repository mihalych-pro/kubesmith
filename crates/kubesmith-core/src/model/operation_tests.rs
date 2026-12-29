//! Behavior tests of the edit operations. All values are fictional.

use super::*;
use crate::yaml::{Scalar, YamlEditError};

/// Two clusters, two users and three contexts. The user `dev` has the same
/// name as the cluster `dev`, so a rename of one must not touch the other.
const REFERENCES: &str = "\
apiVersion: v1
kind: Config
clusters:
- name: dev # the development cluster
  cluster:
    server: https://dev.example.invalid
    x-team: blue
- name: prod
  cluster:
    server: https://prod.example.invalid
users:
- name: dev
  user:
    token: fictional-token
- name: ops
  user:
    username: ops
contexts:
- name: dev
  context:
    cluster: dev
    user: dev
- name: dev-ops
  context:
    cluster: dev
    user: ops
- name: prod
  context:
    cluster: prod
    user: ops
current-context: dev
";

fn parse(text: &str) -> Kubeconfig {
    Kubeconfig::parse(text).expect("text parses")
}

fn cluster(index: usize) -> EntryRef {
    EntryRef {
        kind: EntryKind::Cluster,
        index,
    }
}

fn user(index: usize) -> EntryRef {
    EntryRef {
        kind: EntryKind::User,
        index,
    }
}

fn context(index: usize) -> EntryRef {
    EntryRef {
        kind: EntryKind::Context,
        index,
    }
}

fn field(path: &str) -> YamlPath {
    path.split('.').fold(YamlPath::root(), YamlPath::key)
}

fn string(text: &str) -> Scalar {
    Scalar::String(text.to_owned())
}

/// Apply `operation` to `text` and return the new text.
fn applied(text: &str, operation: &Operation) -> String {
    let mut model = parse(text);
    model.apply(operation).expect("operation applies");
    model.document().render()
}

/// Apply `operation` to `text`, check that the text stays unchanged and
/// return the refusal.
fn refused(text: &str, operation: &Operation) -> Refusal {
    let mut model = parse(text);
    let refusal = model.apply(operation).expect_err("operation is refused");
    assert_eq!(model.document().render(), text);
    refusal
}

#[test]
fn rename_cluster_changes_its_name_and_its_references_only() {
    let after = applied(
        REFERENCES,
        &Operation::RenameEntry {
            entry: cluster(0),
            to: "dev-eu".to_owned(),
        },
    );
    let expected = REFERENCES
        .replace("- name: dev # the", "- name: dev-eu # the")
        .replace("    cluster: dev\n", "    cluster: dev-eu\n");
    assert_eq!(after, expected);
    assert_eq!(expected.matches("cluster: dev-eu\n").count(), 2);
}

#[test]
fn rename_user_changes_the_user_references_only() {
    let after = applied(
        REFERENCES,
        &Operation::RenameEntry {
            entry: user(0),
            to: "alice".to_owned(),
        },
    );
    let expected = REFERENCES
        .replace("users:\n- name: dev\n", "users:\n- name: alice\n")
        .replace("    user: dev\n", "    user: alice\n");
    assert_eq!(after, expected);
}

#[test]
fn rename_context_changes_current_context() {
    let after = applied(
        REFERENCES,
        &Operation::RenameEntry {
            entry: context(0),
            to: "local".to_owned(),
        },
    );
    let expected = REFERENCES
        .replace("contexts:\n- name: dev\n", "contexts:\n- name: local\n")
        .replace("current-context: dev\n", "current-context: local\n");
    assert_eq!(after, expected);
}

#[test]
fn rename_to_a_name_in_use_is_refused() {
    let refusal = refused(
        REFERENCES,
        &Operation::RenameEntry {
            entry: cluster(0),
            to: "prod".to_owned(),
        },
    );
    assert_eq!(refusal, Refusal::NameInUse { other: cluster(1) });
}

#[test]
fn rename_to_an_empty_name_is_refused() {
    let refusal = refused(
        REFERENCES,
        &Operation::RenameEntry {
            entry: cluster(0),
            to: String::new(),
        },
    );
    assert_eq!(refusal, Refusal::EmptyName);
}

#[test]
fn rename_to_the_same_name_changes_nothing() {
    let after = applied(
        REFERENCES,
        &Operation::RenameEntry {
            entry: cluster(0),
            to: "dev".to_owned(),
        },
    );
    assert_eq!(after, REFERENCES);
}

#[test]
fn rename_of_one_duplicate_name_keeps_the_references() {
    let text = "\
clusters:
- name: dev
- name: dev
contexts:
- name: c
  context:
    cluster: dev
";
    let after = applied(
        text,
        &Operation::RenameEntry {
            entry: cluster(1),
            to: "dev-2".to_owned(),
        },
    );
    assert_eq!(
        after,
        text.replacen(
            "- name: dev\n- name: dev\n",
            "- name: dev\n- name: dev-2\n",
            1
        )
    );
}

#[test]
fn removal_of_a_used_user_reports_two_contexts_and_changes_nothing() {
    let operation = Operation::RemoveEntry {
        entry: user(1),
        confirmed: false,
    };
    let refusal = refused(REFERENCES, &operation);
    let references = vec![
        YamlPath::root()
            .key("contexts")
            .index(1)
            .key("context")
            .key("user"),
        YamlPath::root()
            .key("contexts")
            .index(2)
            .key("context")
            .key("user"),
    ];
    assert_eq!(refusal, Refusal::DanglingReferences(references.clone()));
    assert_eq!(
        parse(REFERENCES).dangling_references(user(1)),
        Ok(references)
    );
}

#[test]
fn confirmed_removal_removes_only_the_entry() {
    let after = applied(
        REFERENCES,
        &Operation::RemoveEntry {
            entry: user(1),
            confirmed: true,
        },
    );
    assert_eq!(
        after,
        REFERENCES.replace("- name: ops\n  user:\n    username: ops\n", "")
    );
}

#[test]
fn removal_without_references_needs_no_confirmation() {
    let text = "clusters:\n- name: a\n- name: b\n";
    let after = applied(
        text,
        &Operation::RemoveEntry {
            entry: cluster(0),
            confirmed: false,
        },
    );
    assert_eq!(after, "clusters:\n- name: b\n");
}

#[test]
fn removal_of_a_context_reports_current_context() {
    assert_eq!(
        parse(REFERENCES).dangling_references(context(0)),
        Ok(vec![YamlPath::root().key("current-context")])
    );
}

#[test]
fn every_operation_on_a_missing_entry_is_refused() {
    let missing = cluster(5);
    for operation in [
        Operation::SetField {
            entry: missing,
            field: field("server"),
            value: string("https://x.example.invalid"),
        },
        Operation::RemoveField {
            entry: missing,
            field: field("server"),
        },
        Operation::DuplicateEntry {
            entry: missing,
            name: "copy".to_owned(),
        },
        Operation::RemoveEntry {
            entry: missing,
            confirmed: true,
        },
        Operation::RenameEntry {
            entry: missing,
            to: "other".to_owned(),
        },
    ] {
        assert_eq!(
            refused(REFERENCES, &operation),
            Refusal::MissingEntry(missing)
        );
    }
    assert_eq!(
        refused(
            REFERENCES,
            &Operation::SetCurrentContext { context: Some(9) }
        ),
        Refusal::MissingEntry(context(9))
    );
}

#[test]
fn set_field_changes_only_its_line_and_keeps_comments_and_unknown_keys() {
    let after = applied(
        REFERENCES,
        &Operation::SetField {
            entry: cluster(0),
            field: field("server"),
            value: string("https://eu.example.invalid"),
        },
    );
    assert_eq!(
        after,
        REFERENCES.replace("https://dev.example.invalid", "https://eu.example.invalid")
    );
}

#[test]
fn set_field_adds_missing_parent_mappings() {
    let mut model = parse("users:\n- name: u\n");
    model
        .apply(&Operation::SetField {
            entry: user(0),
            field: field("exec.command"),
            value: string("fictional-login"),
        })
        .expect("operation applies");
    let exec = model.view().users.as_ref().expect("users")[0]
        .user
        .as_ref()
        .and_then(|user| user.exec.as_ref())
        .expect("exec");
    assert_eq!(exec.command.as_deref(), Some("fictional-login"));
    assert_eq!(model.extras(), []);
    assert_eq!(model.problems(), []);
}

#[test]
fn set_field_replaces_a_null_object() {
    let mut model = parse("clusters:\n- name: a\n  cluster: null\n");
    model
        .apply(&Operation::SetField {
            entry: cluster(0),
            field: field("server"),
            value: string("https://a.example.invalid"),
        })
        .expect("operation applies");
    let server = model.view().clusters.as_ref().expect("clusters")[0]
        .cluster
        .as_ref()
        .and_then(|cluster| cluster.server.clone());
    assert_eq!(server.as_deref(), Some("https://a.example.invalid"));
}

#[test]
fn set_field_with_a_value_of_the_wrong_type_is_refused() {
    let refusal = refused(
        REFERENCES,
        &Operation::SetField {
            entry: cluster(0),
            field: field("insecure-skip-tls-verify"),
            value: string("yes"),
        },
    );
    assert_eq!(
        refusal,
        Refusal::WrongType {
            expected: Expected::Bool
        }
    );

    let refusal = refused(
        REFERENCES,
        &Operation::SetField {
            entry: cluster(0),
            field: field("server"),
            value: Scalar::Bool(true),
        },
    );
    assert_eq!(
        refusal,
        Refusal::WrongType {
            expected: Expected::String
        }
    );
}

#[test]
fn set_field_that_a_later_merge_key_overrides_is_refused() {
    let text = "\
x-base: &base
  server: https://shared.example.invalid
clusters:
- name: a
  cluster:
    server: https://a.example.invalid
    <<: *base
";
    let refusal = refused(
        text,
        &Operation::SetField {
            entry: cluster(0),
            field: field("server"),
            value: string("https://b.example.invalid"),
        },
    );
    assert_eq!(refusal, Refusal::NoEffect);
}

#[test]
fn edited_text_that_fails_the_strict_read_is_refused() {
    let mut model = parse(REFERENCES);
    // The lossless parser accepts this text, the strict read refuses it.
    let document = crate::yaml::YamlDocument::parse("a: b: c\n").expect("lossless parse");
    let refusal = model
        .commit(document, &[], false)
        .expect_err("commit is refused");
    assert_eq!(
        refusal,
        Refusal::Invalid(crate::yaml::YamlError::Syntax {
            line: 1,
            column: 5,
            problem: crate::yaml::SyntaxProblem::Other
        })
    );
    assert_eq!(model.document().render(), REFERENCES);
}

#[test]
fn set_field_with_an_empty_or_index_path_is_refused() {
    for path in [YamlPath::root(), YamlPath::root().index(0)] {
        let refusal = refused(
            REFERENCES,
            &Operation::SetField {
                entry: cluster(0),
                field: path,
                value: string("x"),
            },
        );
        assert_eq!(refusal, Refusal::InvalidField);
    }
}

#[test]
fn remove_field_removes_its_line() {
    let after = applied(
        REFERENCES,
        &Operation::RemoveField {
            entry: cluster(0),
            field: field("x-team"),
        },
    );
    assert_eq!(after, REFERENCES.replace("    x-team: blue\n", ""));
}

#[test]
fn remove_of_a_missing_field_is_refused() {
    let refusal = refused(
        REFERENCES,
        &Operation::RemoveField {
            entry: cluster(1),
            field: field("proxy-url"),
        },
    );
    assert!(
        matches!(refusal, Refusal::Edit(YamlEditError::NotFound { .. })),
        "{refusal:?}"
    );
}

#[test]
fn add_entry_appends_a_named_entry_with_an_empty_object() {
    let after = applied(
        REFERENCES,
        &Operation::AddEntry {
            kind: EntryKind::User,
            name: "carol".to_owned(),
        },
    );
    assert_eq!(
        after,
        REFERENCES.replace(
            "    username: ops\n",
            "    username: ops\n- name: carol\n  user: {}\n"
        )
    );
}

#[test]
fn add_entry_creates_a_missing_null_or_empty_list() {
    for text in [
        "kind: Config\n",
        "kind: Config\nclusters: null\n",
        "kind: Config\nclusters: []\n",
    ] {
        let mut model = parse(text);
        model
            .apply(&Operation::AddEntry {
                kind: EntryKind::Cluster,
                name: "dev".to_owned(),
            })
            .expect("operation applies");
        let clusters = model.view().clusters.as_ref().expect("clusters");
        assert_eq!(clusters.len(), 1, "{text:?}");
        assert_eq!(clusters[0].name.as_deref(), Some("dev"), "{text:?}");
        assert_eq!(clusters[0].cluster, Some(Cluster::default()), "{text:?}");
        assert!(
            model.document().render().starts_with("kind: Config\n"),
            "{text:?}"
        );
    }
}

#[test]
fn add_entry_with_a_name_in_use_or_an_empty_name_is_refused() {
    let refusal = refused(
        REFERENCES,
        &Operation::AddEntry {
            kind: EntryKind::Context,
            name: "prod".to_owned(),
        },
    );
    assert_eq!(refusal, Refusal::NameInUse { other: context(2) });
    let refusal = refused(
        REFERENCES,
        &Operation::AddEntry {
            kind: EntryKind::Context,
            name: String::new(),
        },
    );
    assert_eq!(refusal, Refusal::EmptyName);
}

#[test]
fn duplicate_entry_copies_the_text_with_a_new_name() {
    let after = applied(
        REFERENCES,
        &Operation::DuplicateEntry {
            entry: cluster(0),
            name: "dev-copy".to_owned(),
        },
    );
    let copy = "- name: dev-copy # the development cluster\n  cluster:\n    server: https://dev.example.invalid\n    x-team: blue\n";
    assert_eq!(
        after,
        REFERENCES.replace(
            "    server: https://prod.example.invalid\n",
            &format!("    server: https://prod.example.invalid\n{copy}")
        )
    );
    let model = parse(&after);
    assert_eq!(model.extras().len(), 2);
}

#[test]
fn duplicate_of_an_entry_with_an_anchor_is_refused() {
    let text = "clusters:\n- name: a\n  cluster: &a {server: x}\n";
    let refusal = refused(
        text,
        &Operation::DuplicateEntry {
            entry: cluster(0),
            name: "b".to_owned(),
        },
    );
    assert_eq!(
        refusal,
        Refusal::Edit(YamlEditError::HasAnchor { depth: 2 })
    );
}

#[test]
fn set_current_context_writes_the_name_of_the_context() {
    let after = applied(
        REFERENCES,
        &Operation::SetCurrentContext { context: Some(2) },
    );
    assert_eq!(
        after,
        REFERENCES.replace("current-context: dev\n", "current-context: prod\n")
    );
    let after = applied(REFERENCES, &Operation::SetCurrentContext { context: None });
    assert_eq!(after, REFERENCES.replace("current-context: dev\n", ""));
}

#[test]
fn set_current_context_to_an_unnamed_context_is_refused() {
    let text = "contexts:\n- context: {cluster: a}\n";
    assert_eq!(
        refused(text, &Operation::SetCurrentContext { context: Some(0) }),
        Refusal::Unnamed(context(0))
    );
}

#[test]
fn removal_of_a_missing_current_context_changes_nothing() {
    let text = "contexts: []\n";
    assert_eq!(
        applied(text, &Operation::SetCurrentContext { context: None }),
        text
    );
}

#[test]
fn refusal_messages_hold_no_values() {
    let refusal = refused(
        REFERENCES,
        &Operation::RenameEntry {
            entry: cluster(0),
            to: "prod".to_owned(),
        },
    );
    let message = refusal.to_string();
    assert_eq!(
        message,
        "the cluster entry at position 1 has the name already"
    );
}

#[test]
fn set_field_does_not_add_an_unknown_field() {
    let refusal = refused(
        REFERENCES,
        &Operation::SetField {
            entry: cluster(0),
            field: field("token"),
            value: string("fictional"),
        },
    );
    assert_eq!(refusal, Refusal::UnknownField);
}

#[test]
fn set_field_changes_an_unknown_field_that_exists() {
    let after = applied(
        REFERENCES,
        &Operation::SetField {
            entry: cluster(0),
            field: field("x-team"),
            value: string("green"),
        },
    );
    assert_eq!(after, REFERENCES.replace("x-team: blue", "x-team: green"));
}

#[test]
fn remove_field_removes_a_list_item_that_is_not_the_last() {
    let text = "\
users:
- name: u
  user:
    as-groups: [a, b, c]
    exec:
      command: login
      args:
      - a
      - b
      - c
      env:
      - name: A
        value: x
      - name: B
        value: y
";
    for (field, expected) in [
        (
            YamlPath::root().key("as-groups").index(0),
            text.replace("[a, b, c]", "[b, c]"),
        ),
        (
            YamlPath::root().key("exec").key("args").index(0),
            text.replace("      - a\n      - b\n", "      - b\n"),
        ),
        (
            YamlPath::root().key("exec").key("env").index(0),
            text.replace("      - name: A\n        value: x\n", ""),
        ),
    ] {
        let after = applied(
            text,
            &Operation::RemoveField {
                entry: user(0),
                field: field.clone(),
            },
        );
        assert_eq!(after, expected, "{field:?}");
    }
}

/// Files that kubectl `config set-cluster` fills: empty, only a comment, a
/// lone document start marker and a null root.
const EMPTY_ROOTS: [&str; 4] = ["", "# my kubeconfig\n", "---\n", "null\n"];

#[test]
fn first_entry_of_an_empty_file_makes_a_kubeconfig_and_keeps_the_comment() {
    for text in EMPTY_ROOTS {
        let mut model = parse(text);
        model
            .apply(&Operation::AddEntry {
                kind: EntryKind::Cluster,
                name: "dev".to_owned(),
            })
            .unwrap_or_else(|refusal| panic!("{text:?}: {refusal}"));
        let view = model.view();
        assert_eq!(view.api_version.as_deref(), Some("v1"), "{text:?}");
        assert_eq!(view.kind.as_deref(), Some("Config"), "{text:?}");
        let clusters = view.clusters.as_ref().expect("clusters");
        assert_eq!(clusters[0].name.as_deref(), Some("dev"), "{text:?}");
        let rendered = model.document().render();
        assert!(
            rendered.starts_with(text.trim_end_matches("null\n")),
            "{text:?}: {rendered}"
        );
    }
}

#[test]
fn root_field_and_root_extension_of_an_empty_file_work() {
    for text in EMPTY_ROOTS {
        let mut model = parse(text);
        model
            .apply(&Operation::SetRootField {
                field: RootField::PreferencesColors,
                value: Scalar::Bool(true),
            })
            .unwrap_or_else(|refusal| panic!("{text:?}: {refusal}"));
        assert_eq!(
            model.view().preferences.as_ref().and_then(|p| p.colors),
            Some(true)
        );

        let mut model = parse(text);
        model
            .apply(&Operation::InsertItem {
                list: ListRef::Extensions(ExtensionOwner::Root),
                index: 0,
                value: ItemValue::Extension {
                    name: "ext".to_owned(),
                },
            })
            .unwrap_or_else(|refusal| panic!("{text:?}: {refusal}"));
        assert_eq!(model.view().extensions.as_ref().map(Vec::len), Some(1));
    }
}

#[test]
fn rename_with_many_references_takes_one_parse() {
    // Before the batch edit, each reference parsed the whole text again:
    // 300 references took about 6 seconds in a debug build.
    let mut text = String::from("clusters:\n- name: dev\ncontexts:\n");
    for index in 0..300 {
        text.push_str(&format!("- name: c{index}\n  context:\n    cluster: dev\n"));
    }
    let mut model = parse(&text);
    let started = std::time::Instant::now();
    model
        .apply(&Operation::RenameEntry {
            entry: cluster(0),
            to: "dev-eu".to_owned(),
        })
        .expect("rename applies");
    let elapsed = started.elapsed();
    assert_eq!(
        model.document().render(),
        text.replace(": dev\n", ": dev-eu\n")
    );
    assert!(elapsed < std::time::Duration::from_secs(3), "{elapsed:?}");
}
