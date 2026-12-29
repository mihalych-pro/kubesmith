//! The structural layer: the type problems and the unknown keys of the model.
//!
//! The typed read of the model already checks every structural keyword of the schema (`type`,
//! `properties`, `items`). kubectl refuses a file with a value of the wrong type, so a type
//! problem is an error. kubectl drops an unknown key when it writes, so it is a warning.

use std::cmp::Ordering;

use super::{Code, Diagnostic};
use crate::model::{Expected, ExtraField, Kubeconfig, TypeProblem, Value, untyped};
use crate::yaml::{PathSegment, YamlPath};

/// Return the structural diagnostics of `model` in the order of the file.
pub(super) fn diagnostics(model: &Kubeconfig) -> Vec<Diagnostic> {
    let problems = model.problems();
    let extras = model.extras();
    if problems.is_empty() || extras.is_empty() {
        return problems
            .iter()
            .map(type_problem)
            .chain(extras.iter().map(unknown_field))
            .collect();
    }
    // Both lists are in the order of the file. The merge needs the key order of each mapping,
    // which only the untyped value of the document has.
    let root = untyped::read_value(&model.document().render()).unwrap_or(Value::Null);
    merge(problems, extras, |problem, extra| {
        file_order(&root, &problem.path, &extra.path)
    })
}

/// Merge the type problems and the unknown keys. `order` compares a problem with a key. On a
/// tie the problem comes first.
fn merge(
    problems: &[TypeProblem],
    extras: &[ExtraField],
    order: impl Fn(&TypeProblem, &ExtraField) -> Ordering,
) -> Vec<Diagnostic> {
    let mut merged = Vec::with_capacity(problems.len() + extras.len());
    let (mut problems, mut extras) = (problems.iter().peekable(), extras.iter().peekable());
    loop {
        let take_problem = match (problems.peek(), extras.peek()) {
            (Some(problem), Some(extra)) => order(problem, extra) != Ordering::Greater,
            (Some(_), None) => true,
            (None, Some(_)) => false,
            (None, None) => break,
        };
        let diagnostic = if take_problem {
            problems.next().map(type_problem)
        } else {
            extras.next().map(unknown_field)
        };
        merged.extend(diagnostic);
    }
    merged
}

/// Compare two paths by the position of their nodes in `root`.
///
/// Indexes compare as numbers. Keys of one mapping compare by their position in it. A key that
/// `root` does not have compares as equal. A parent comes before its children.
fn file_order(root: &Value, left: &YamlPath, right: &YamlPath) -> Ordering {
    let mut node = Some(root);
    for (a, b) in left.segments().iter().zip(right.segments()) {
        if a != b {
            return match (a, b) {
                (PathSegment::Index(a), PathSegment::Index(b)) => a.cmp(b),
                (PathSegment::Key(a), PathSegment::Key(b)) => {
                    match (key_position(node, a), key_position(node, b)) {
                        (Some(a), Some(b)) => a.cmp(&b),
                        _ => Ordering::Equal,
                    }
                }
                _ => Ordering::Equal,
            };
        }
        node = node.and_then(|node| child(node, a));
    }
    left.segments().len().cmp(&right.segments().len())
}

/// Return the position of `key` in the mapping `node`.
fn key_position(node: Option<&Value>, key: &str) -> Option<usize> {
    match node? {
        Value::Mapping(entries) => entries.iter().position(|(name, _)| name == key),
        _ => None,
    }
}

/// Return the child of `node` at `segment`.
fn child<'a>(node: &'a Value, segment: &PathSegment) -> Option<&'a Value> {
    match (node, segment) {
        (Value::Mapping(entries), PathSegment::Key(key)) => entries
            .iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value),
        (Value::Sequence(items), PathSegment::Index(index)) => items.get(*index),
        _ => None,
    }
}

/// Return the error for a value of the wrong type. A root that is not a mapping has its own
/// code, because it has no field name.
fn type_problem(problem: &TypeProblem) -> Diagnostic {
    if problem.path.segments().is_empty() {
        return Diagnostic::new(Code::DocumentNotMapping, problem.path.clone());
    }
    let code = match problem.expected {
        Expected::String => Code::TypeNotString,
        Expected::Bool => Code::TypeNotBool,
        Expected::Mapping => Code::TypeNotMapping,
        Expected::Sequence => Code::TypeNotSequence,
    };
    Diagnostic::new(code, problem.path.clone()).arg("field", field_label(&problem.path))
}

/// Return the warning for a key that the schema does not know.
fn unknown_field(extra: &ExtraField) -> Diagnostic {
    Diagnostic::new(Code::UnknownField, extra.path.clone()).arg("field", field_key(&extra.path))
}

/// Return the last key of `path` with the indexes that follow it, for example `clusters[0]` or
/// `as-groups[1]`. A path without keys gives only its indexes.
fn field_label(path: &YamlPath) -> String {
    let segments = path.segments();
    let start = segments
        .iter()
        .rposition(|segment| matches!(segment, PathSegment::Key(_)))
        .unwrap_or(0);
    segments[start..]
        .iter()
        .map(|segment| match segment {
            PathSegment::Key(key) => key.clone(),
            PathSegment::Index(index) => format!("[{index}]"),
        })
        .collect()
}

/// Return the last key of `path`, or the empty text for the root.
fn field_key(path: &YamlPath) -> String {
    path.segments()
        .iter()
        .rev()
        .find_map(|segment| match segment {
            PathSegment::Key(key) => Some(key.clone()),
            PathSegment::Index(_) => None,
        })
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(keys: &[&str]) -> YamlPath {
        keys.iter()
            .fold(YamlPath::root(), |path, key| match key.parse() {
                Ok(index) => path.index(index),
                Err(_) => path.key(*key),
            })
    }

    fn model(text: &str) -> Kubeconfig {
        Kubeconfig::parse(text).unwrap()
    }

    fn codes_and_paths(diagnostics: &[Diagnostic]) -> Vec<(Code, YamlPath)> {
        diagnostics
            .iter()
            .map(|diagnostic| (diagnostic.code, diagnostic.path.clone()))
            .collect()
    }

    #[test]
    fn each_expected_kind_has_its_code_and_keeps_the_model_path() {
        let text = "clusters:\n- name: [x]\n  cluster:\n    server: {a: b}\n    \
                    insecure-skip-tls-verify: [true]\n    extensions: text\n- plain\n";
        let found = diagnostics(&model(text));
        assert_eq!(
            codes_and_paths(&found),
            [
                (Code::TypeNotString, path(&["clusters", "0", "name"])),
                (
                    Code::TypeNotString,
                    path(&["clusters", "0", "cluster", "server"])
                ),
                (
                    Code::TypeNotBool,
                    path(&["clusters", "0", "cluster", "insecure-skip-tls-verify"])
                ),
                (
                    Code::TypeNotSequence,
                    path(&["clusters", "0", "cluster", "extensions"])
                ),
                (Code::TypeNotMapping, path(&["clusters", "1"])),
            ]
        );
        assert_eq!(found[0].arg_value("field"), Some("name"));
        assert_eq!(found[4].arg_value("field"), Some("clusters[1]"));
        assert!(
            found
                .iter()
                .all(|diagnostic| diagnostic.severity == super::super::Severity::Error)
        );
    }

    #[test]
    fn a_list_item_of_the_wrong_type_names_the_item() {
        let found = diagnostics(&model(
            "users:\n- name: dev\n  user:\n    as-groups: [[admins], ok]\n",
        ));
        assert_eq!(
            codes_and_paths(&found),
            [(
                Code::TypeNotString,
                path(&["users", "0", "user", "as-groups", "0"])
            )]
        );
        assert_eq!(found[0].arg_value("field"), Some("as-groups[0]"));
    }

    #[test]
    fn a_root_that_is_not_a_mapping_has_its_own_code_without_arguments() {
        for text in ["- dev\n", "plain text\n"] {
            let found = diagnostics(&model(text));
            assert_eq!(
                codes_and_paths(&found),
                [(Code::DocumentNotMapping, YamlPath::root())],
                "{text}"
            );
            assert!(found[0].args.is_empty());
        }
    }

    #[test]
    fn an_unknown_key_is_a_warning_with_the_model_path() {
        let found = diagnostics(&model(
            "clusters:\n- name: dev\n  cluster:\n    server: https://dev.example.invalid\n    x-team: blue\n",
        ));
        assert_eq!(
            codes_and_paths(&found),
            [(
                Code::UnknownField,
                path(&["clusters", "0", "cluster", "x-team"])
            )]
        );
        assert_eq!(found[0].severity, super::super::Severity::Warning);
        assert_eq!(found[0].arg_value("field"), Some("x-team"));
    }

    #[test]
    fn problems_and_unknown_keys_merge_in_file_order() {
        let text = "x-first: 1\nclusters:\n- name: dev\n  x-mid: 2\n  cluster:\n    server: [a]\n    \
                    x-inner: 3\n- name: [b]\ncurrent-context: [c]\nx-last: 4\n";
        assert_eq!(
            codes_and_paths(&diagnostics(&model(text))),
            [
                (Code::UnknownField, path(&["x-first"])),
                (Code::UnknownField, path(&["clusters", "0", "x-mid"])),
                (
                    Code::TypeNotString,
                    path(&["clusters", "0", "cluster", "server"])
                ),
                (
                    Code::UnknownField,
                    path(&["clusters", "0", "cluster", "x-inner"])
                ),
                (Code::TypeNotString, path(&["clusters", "1", "name"])),
                (Code::TypeNotString, path(&["current-context"])),
                (Code::UnknownField, path(&["x-last"])),
            ]
        );
    }

    #[test]
    fn merge_follows_the_keys_of_a_merge_key_mapping() {
        let text = "base: &base\n  x-shared: 1\nclusters:\n- name: dev\n  cluster:\n    <<: *base\n    \
                    server: [a]\n";
        let found = codes_and_paths(&diagnostics(&model(text)));
        assert_eq!(found.first(), Some(&(Code::UnknownField, path(&["base"]))));
        assert!(found.contains(&(
            Code::TypeNotString,
            path(&["clusters", "0", "cluster", "server"])
        )));
        assert_eq!(found.len(), 3);
    }

    #[test]
    fn file_order_puts_a_parent_before_its_child_and_ties_unknown_keys() {
        let root = Value::Mapping(vec![("a".to_owned(), Value::Null)]);
        assert_eq!(
            file_order(&root, &path(&["a"]), &path(&["a", "b"])),
            Ordering::Less
        );
        assert_eq!(
            file_order(&root, &path(&["x"]), &path(&["y"])),
            Ordering::Equal
        );
        assert_eq!(
            file_order(&root, &path(&["a", "2"]), &path(&["a", "10"])),
            Ordering::Less
        );
    }

    #[test]
    fn a_valid_document_has_no_structural_diagnostic() {
        let text = "apiVersion: v1\nkind: Config\nclusters:\n- name: dev\n  cluster:\n    server: https://dev.example.invalid\n";
        assert!(diagnostics(&model(text)).is_empty());
    }
}
