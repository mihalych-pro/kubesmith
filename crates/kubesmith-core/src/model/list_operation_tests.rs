//! Behavior tests of the root field and list item operations. All values
//! are fictional.

use super::*;
use crate::yaml::{Scalar, YamlEditError};

/// A user with `args`, `env` and `as-groups`, and root extensions.
const LISTS: &str = "\
apiVersion: v1
kind: Config
preferences:
  colors: true
users:
- name: dev
  user:
    as-groups:
    - ops # the operators
    - dev
    exec:
      command: fictional-login
      args:
      - get-token # the action
      - --region
      - eu-1
      env:
      - name: API_KEY
        value: env-MARKER
        x-note: keep
    x-team: blue
- name: plain
  user:
    username: plain
extensions:
- name: ext-a
  extension: {level: 1}
";

fn parse(text: &str) -> Kubeconfig {
    Kubeconfig::parse(text).expect("text parses")
}

fn string(text: &str) -> ItemValue {
    ItemValue::String(text.to_owned())
}

fn applied(text: &str, operation: &Operation) -> String {
    let mut model = parse(text);
    model.apply(operation).expect("operation applies");
    model.document().render()
}

fn refused(text: &str, operation: &Operation) -> Refusal {
    let mut model = parse(text);
    let refusal = model.apply(operation).expect_err("operation is refused");
    assert_eq!(model.document().render(), text);
    refusal
}

fn user(model: &Kubeconfig, index: usize) -> AuthInfo {
    model.view().users.as_ref().expect("users")[index]
        .user
        .clone()
        .unwrap_or_default()
}

const ARGS: ListRef = ListRef::ExecArgs { user: 0 };

#[test]
fn moving_the_second_argument_first_swaps_two_lines_and_undo_restores_the_text() {
    let mut history = History::new(parse(LISTS), 10);
    history
        .apply(&Operation::MoveItem {
            list: ARGS,
            from: 1,
            to: 0,
        })
        .expect("move applies");
    assert_eq!(
        history.model().document().render(),
        LISTS.replace(
            "      - get-token # the action\n      - --region\n",
            "      - --region\n      - get-token # the action\n"
        )
    );
    assert!(history.undo().expect("undo reads"));
    assert_eq!(history.model().document().render(), LISTS);
}

#[test]
fn insert_item_puts_a_string_at_its_position_with_quotes_where_needed() {
    let after = applied(
        LISTS,
        &Operation::InsertItem {
            list: ARGS,
            index: 1,
            value: string("--verbose"),
        },
    );
    assert_eq!(
        after,
        LISTS.replace(
            "      - get-token # the action\n",
            "      - get-token # the action\n      - '--verbose'\n"
        )
    );
    let args = user(&parse(&after), 0).exec.and_then(|exec| exec.args);
    assert_eq!(
        args,
        Some(vec![
            "get-token".to_owned(),
            "--verbose".to_owned(),
            "--region".to_owned(),
            "eu-1".to_owned()
        ])
    );
}

#[test]
fn first_item_creates_the_list_and_its_parents() {
    let mut model = parse(LISTS);
    model
        .apply(&Operation::InsertItem {
            list: ListRef::ExecArgs { user: 1 },
            index: 0,
            value: string("get-token"),
        })
        .expect("insert applies");
    let exec = user(&model, 1).exec.expect("exec");
    assert_eq!(exec.args, Some(vec!["get-token".to_owned()]));
    assert_eq!(model.problems(), []);
}

#[test]
fn first_item_replaces_a_null_list_in_place() {
    for list_line in ["args: null", "args:", "args: ~"] {
        let text = format!(
            "users:\n- name: u\n  user:\n    exec:\n      {list_line}\n      command: login\n"
        );
        let after = applied(
            &text,
            &Operation::InsertItem {
                list: ListRef::ExecArgs { user: 0 },
                index: 0,
                value: string("a"),
            },
        );
        assert_eq!(
            after,
            "users:\n- name: u\n  user:\n    exec:\n      args:\n        - a\n      command: login\n",
            "{list_line}"
        );
    }
}

#[test]
fn insert_past_the_end_or_for_a_missing_user_is_refused() {
    assert_eq!(
        refused(
            LISTS,
            &Operation::InsertItem {
                list: ARGS,
                index: 4,
                value: string("x"),
            }
        ),
        Refusal::MissingItem { index: 4 }
    );
    assert_eq!(
        refused(
            LISTS,
            &Operation::InsertItem {
                list: ListRef::ExecArgs { user: 7 },
                index: 0,
                value: string("x"),
            }
        ),
        Refusal::MissingEntry(EntryRef {
            kind: EntryKind::User,
            index: 7
        })
    );
}

#[test]
fn remove_item_removes_its_line_only() {
    let after = applied(
        LISTS,
        &Operation::RemoveItem {
            list: ARGS,
            index: 1,
        },
    );
    assert_eq!(after, LISTS.replace("      - --region\n", ""));
}

#[test]
fn remove_or_move_of_a_missing_item_is_refused() {
    assert_eq!(
        refused(
            LISTS,
            &Operation::RemoveItem {
                list: ARGS,
                index: 3
            }
        ),
        Refusal::MissingItem { index: 3 }
    );
    assert_eq!(
        refused(
            LISTS,
            &Operation::RemoveItem {
                list: ListRef::ExecArgs { user: 1 },
                index: 0
            }
        ),
        Refusal::MissingItem { index: 0 }
    );
    assert_eq!(
        refused(
            LISTS,
            &Operation::MoveItem {
                list: ARGS,
                from: 0,
                to: 3
            }
        ),
        Refusal::MissingItem { index: 3 }
    );
}

#[test]
fn set_item_keeps_the_inline_comment() {
    let after = applied(
        LISTS,
        &Operation::SetItem {
            list: ListRef::ImpersonateGroups { user: 0 },
            index: 0,
            value: string("admins"),
        },
    );
    assert_eq!(
        after,
        LISTS.replace(
            "    - ops # the operators\n",
            "    - admins # the operators\n"
        )
    );
}

#[test]
fn env_items_are_inserted_and_set_with_their_unknown_keys() {
    let env = ListRef::ExecEnv { user: 0 };
    let after = applied(
        LISTS,
        &Operation::SetItem {
            list: env.clone(),
            index: 0,
            value: ItemValue::EnvVar {
                name: "TOKEN".to_owned(),
                value: Secret::new("new-MARKER"),
            },
        },
    );
    assert_eq!(
        after,
        LISTS
            .replace("name: API_KEY", "name: TOKEN")
            .replace("value: env-MARKER", "value: new-MARKER")
    );

    let mut model = parse(LISTS);
    model
        .apply(&Operation::InsertItem {
            list: env,
            index: 1,
            value: ItemValue::EnvVar {
                name: "REGION".to_owned(),
                value: Secret::new("true"),
            },
        })
        .expect("insert applies");
    let variables = user(&model, 0).exec.and_then(|exec| exec.env).expect("env");
    assert_eq!(variables.len(), 2);
    assert_eq!(variables[1].name.as_deref(), Some("REGION"));
    assert_eq!(
        variables[1].value.as_ref().map(Secret::expose),
        Some("true")
    );
    assert_eq!(model.extras().len(), 2);
}

#[test]
fn empty_env_or_extension_name_is_refused() {
    let refusal = refused(
        LISTS,
        &Operation::InsertItem {
            list: ListRef::ExecEnv { user: 0 },
            index: 0,
            value: ItemValue::EnvVar {
                name: String::new(),
                value: Secret::new("v"),
            },
        },
    );
    assert_eq!(refusal, Refusal::EmptyName);
}

#[test]
fn extension_items_keep_unique_names_like_kubectl() {
    let root = ListRef::Extensions(ExtensionOwner::Root);
    let refusal = refused(
        LISTS,
        &Operation::InsertItem {
            list: root.clone(),
            index: 1,
            value: ItemValue::Extension {
                name: "ext-a".to_owned(),
            },
        },
    );
    assert_eq!(refusal, Refusal::ItemNameInUse { index: 0 });

    let after = applied(
        LISTS,
        &Operation::SetItem {
            list: root.clone(),
            index: 0,
            value: ItemValue::Extension {
                name: "ext-b".to_owned(),
            },
        },
    );
    assert_eq!(after, LISTS.replace("- name: ext-a", "- name: ext-b"));

    let after = applied(
        LISTS,
        &Operation::InsertItem {
            list: root,
            index: 1,
            value: ItemValue::Extension {
                name: "ext-b".to_owned(),
            },
        },
    );
    assert_eq!(after, format!("{LISTS}- name: ext-b\n"));
}

#[test]
fn extension_list_of_an_entry_is_created_in_its_object() {
    let mut model = parse(LISTS);
    model
        .apply(&Operation::InsertItem {
            list: ListRef::Extensions(ExtensionOwner::Entry(EntryRef {
                kind: EntryKind::User,
                index: 1,
            })),
            index: 0,
            value: ItemValue::Extension {
                name: "ext-user".to_owned(),
            },
        })
        .expect("insert applies");
    let extensions = user(&model, 1).extensions.expect("extensions");
    assert_eq!(extensions[0].name.as_deref(), Some("ext-user"));
    assert_eq!(extensions[0].extension, None);
}

#[test]
fn item_of_the_wrong_kind_is_refused() {
    let refusal = refused(
        LISTS,
        &Operation::InsertItem {
            list: ListRef::ExecEnv { user: 0 },
            index: 0,
            value: string("x"),
        },
    );
    assert_eq!(
        refusal,
        Refusal::WrongType {
            expected: Expected::Mapping
        }
    );
    let refusal = refused(
        LISTS,
        &Operation::SetItem {
            list: ARGS,
            index: 0,
            value: ItemValue::Extension {
                name: "x".to_owned(),
            },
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
fn first_value_of_a_missing_user_extra_key_creates_the_mapping() {
    let mut model = parse(LISTS);
    model
        .apply(&Operation::InsertItem {
            list: ListRef::ImpersonateUserExtra {
                user: 1,
                key: "scopes".to_owned(),
            },
            index: 0,
            value: string("read"),
        })
        .expect("insert applies");
    assert_eq!(
        user(&model, 1).impersonate_user_extra,
        Some(vec![("scopes".to_owned(), vec!["read".to_owned()])])
    );
}

#[test]
fn item_list_that_holds_a_scalar_is_refused() {
    let text = "users:\n- name: u\n  user:\n    as-groups: text\n";
    let refusal = refused(
        text,
        &Operation::InsertItem {
            list: ListRef::ImpersonateGroups { user: 0 },
            index: 0,
            value: string("x"),
        },
    );
    assert_eq!(
        refusal,
        Refusal::WrongType {
            expected: Expected::Sequence
        }
    );
}

#[test]
fn moving_an_item_with_an_anchor_is_refused() {
    let text =
        "users:\n- name: u\n  user:\n    as-groups:\n    - &g ops\n    - dev\n    username: *g\n";
    let refusal = refused(
        text,
        &Operation::MoveItem {
            list: ListRef::ImpersonateGroups { user: 0 },
            from: 0,
            to: 1,
        },
    );
    assert_eq!(
        refusal,
        Refusal::Edit(YamlEditError::HasAnchor { depth: 5 })
    );
}

#[test]
fn root_fields_are_set_and_removed() {
    let after = applied(
        LISTS,
        &Operation::SetRootField {
            field: RootField::Kind,
            value: Scalar::String("Config".to_owned()),
        },
    );
    assert_eq!(after, LISTS);
    let after = applied(
        LISTS,
        &Operation::SetRootField {
            field: RootField::PreferencesColors,
            value: Scalar::Bool(false),
        },
    );
    assert_eq!(after, LISTS.replace("colors: true", "colors: false"));
    let after = applied(
        LISTS,
        &Operation::RemoveRootField {
            field: RootField::ApiVersion,
        },
    );
    assert_eq!(after, LISTS.replace("apiVersion: v1\n", ""));
    let after = applied(
        LISTS,
        &Operation::RemoveRootField {
            field: RootField::Extensions,
        },
    );
    assert_eq!(
        after,
        LISTS.replace("extensions:\n- name: ext-a\n  extension: {level: 1}\n", "")
    );
}

#[test]
fn preferences_colors_creates_missing_preferences() {
    let mut model = parse("kind: Config\n");
    model
        .apply(&Operation::SetRootField {
            field: RootField::PreferencesColors,
            value: Scalar::Bool(true),
        })
        .expect("set applies");
    assert_eq!(
        model
            .view()
            .preferences
            .as_ref()
            .and_then(|preferences| preferences.colors),
        Some(true)
    );
}

#[test]
fn root_field_with_a_value_of_the_wrong_type_is_refused() {
    assert_eq!(
        refused(
            LISTS,
            &Operation::SetRootField {
                field: RootField::PreferencesColors,
                value: Scalar::String("yes".to_owned()),
            }
        ),
        Refusal::WrongType {
            expected: Expected::Bool
        }
    );
    assert_eq!(
        refused(
            LISTS,
            &Operation::SetRootField {
                field: RootField::PreferencesExtensions,
                value: Scalar::String("x".to_owned()),
            }
        ),
        Refusal::WrongType {
            expected: Expected::Sequence
        }
    );
    assert!(matches!(
        refused(
            LISTS,
            &Operation::RemoveRootField {
                field: RootField::PreferencesExtensions
            }
        ),
        Refusal::Edit(YamlEditError::NotFound { .. })
    ));
}

/// kubectl v1.36.1 loads a file only with these values (2026-12-08); an
/// empty value takes the default of the loader.
#[test]
fn kind_and_api_version_take_only_the_values_that_kubectl_loads() {
    for (field, value) in [
        (RootField::Kind, "Config"),
        (RootField::Kind, ""),
        (RootField::ApiVersion, "v1"),
        (RootField::ApiVersion, ""),
    ] {
        let mut model = parse(LISTS);
        model
            .apply(&Operation::SetRootField {
                field,
                value: Scalar::String(value.to_owned()),
            })
            .unwrap_or_else(|refusal| panic!("{field:?} {value:?}: {refusal}"));
    }
    for (field, value, allowed) in [
        (RootField::Kind, "Other", &["Config", ""]),
        (RootField::Kind, "config", &["Config", ""]),
        (RootField::ApiVersion, "v2", &["v1", ""]),
        (RootField::ApiVersion, "apps/v1", &["v1", ""]),
    ] {
        let refusal = refused(
            LISTS,
            &Operation::SetRootField {
                field,
                value: Scalar::String(value.to_owned()),
            },
        );
        assert_eq!(
            refusal,
            Refusal::NotAllowed {
                allowed: allowed.as_slice()
            },
            "{value:?}"
        );
    }
}

#[test]
fn first_value_of_a_null_user_extra_key_makes_a_one_item_list() {
    for value in ["", " null", " ~"] {
        let text =
            format!("users:\n- name: u\n  user:\n    as-user-extra:\n      scopes:{value}\n");
        let mut model = parse(&text);
        model
            .apply(&Operation::InsertItem {
                list: ListRef::ImpersonateUserExtra {
                    user: 0,
                    key: "scopes".to_owned(),
                },
                index: 0,
                value: string("read"),
            })
            .unwrap_or_else(|refusal| panic!("{value:?}: {refusal}"));
        assert_eq!(
            user(&model, 0).impersonate_user_extra,
            Some(vec![("scopes".to_owned(), vec!["read".to_owned()])]),
            "{value:?}"
        );
    }
}

/// A user whose four string and item lists are empty flow sequences.
const EMPTY_LISTS: &str = "\
apiVersion: v1
kind: Config
users:
- name: u
  user:
    as-groups: []
    as-user-extra:
      scopes: []
    exec:
      command: fictional-login
      args: []
      env: []
";

/// kubectl v1.36.1 reads each result as a one-item list (2026-12-08).
#[test]
fn insert_into_an_existing_empty_list_gives_a_one_item_list() {
    let cases = [
        (
            ListRef::ImpersonateGroups { user: 0 },
            string("ops"),
            "    as-groups: []\n",
            "    as-groups:\n      - ops\n",
        ),
        (
            ListRef::ImpersonateUserExtra {
                user: 0,
                key: "scopes".to_owned(),
            },
            string("read"),
            "      scopes: []\n",
            "      scopes:\n        - read\n",
        ),
        (
            ListRef::ExecArgs { user: 0 },
            string("get-token"),
            "      args: []\n",
            "      args:\n        - get-token\n",
        ),
        (
            ListRef::ExecEnv { user: 0 },
            ItemValue::EnvVar {
                name: "REGION".to_owned(),
                value: Secret::new("eu-1"),
            },
            "      env: []\n",
            "      env:\n        - name: REGION\n          value: eu-1\n",
        ),
    ];
    let mut model = parse(EMPTY_LISTS);
    for (list, value, before, after) in cases {
        let operation = Operation::InsertItem {
            list,
            index: 0,
            value,
        };
        assert_eq!(
            applied(EMPTY_LISTS, &operation),
            EMPTY_LISTS.replace(before, after),
            "{before:?}"
        );
        model.apply(&operation).expect("insert applies");
    }
    let user = user(&model, 0);
    assert_eq!(user.impersonate_groups, Some(vec!["ops".to_owned()]));
    assert_eq!(
        user.impersonate_user_extra,
        Some(vec![("scopes".to_owned(), vec!["read".to_owned()])])
    );
    let exec = user.exec.expect("exec");
    assert_eq!(exec.args, Some(vec!["get-token".to_owned()]));
    let env = exec.env.expect("env");
    assert_eq!(env.len(), 1);
    assert_eq!(env[0].name.as_deref(), Some("REGION"));
    assert_eq!(env[0].value.as_ref().map(Secret::expose), Some("eu-1"));
}
