//! Property tests: generated kubeconfig-like documents survive a round trip,
//! and an edit of one scalar changes only the line of that scalar.

use proptest::prelude::*;

use super::{Scalar, YamlDocument, YamlPath};

/// A generated YAML node.
#[derive(Debug, Clone)]
enum Value {
    Scalar(String),
    Mapping(Vec<Entry>),
    Sequence(Vec<Value>),
}

/// A generated mapping entry with optional comments.
#[derive(Debug, Clone)]
struct Entry {
    key: String,
    value: Value,
    comment_above: Option<String>,
    inline_comment: Option<String>,
}

/// The line of one scalar in the emitted text.
#[derive(Debug)]
struct ScalarLine {
    path: YamlPath,
    /// Line index, starting at 0.
    line: usize,
    inline_comment: Option<String>,
}

/// A test-only emitter that writes block YAML and records the line of
/// each scalar.
#[derive(Default)]
struct Emitter {
    lines: Vec<String>,
    scalars: Vec<ScalarLine>,
}

impl Emitter {
    fn emit(entries: &[Entry]) -> (String, Vec<ScalarLine>) {
        let mut emitter = Self::default();
        emitter.entries(entries, 0, None, &YamlPath::root());
        let mut text = emitter.lines.join("\n");
        text.push('\n');
        (text, emitter.scalars)
    }

    fn push_scalar(&mut self, path: YamlPath, line: String, inline_comment: Option<String>) {
        self.scalars.push(ScalarLine {
            path,
            line: self.lines.len(),
            inline_comment,
        });
        self.lines.push(line);
    }

    /// Write the entries of a mapping with keys at column `indent`. When
    /// `dash` is set, the first key follows a sequence dash at that column.
    fn entries(&mut self, entries: &[Entry], indent: usize, dash: Option<usize>, path: &YamlPath) {
        let spaces = " ".repeat(indent);
        for (position, entry) in entries.iter().enumerate() {
            if let Some(comment) = &entry.comment_above {
                self.lines.push(format!("{spaces}# {comment}"));
            }
            let lead = match (position, dash) {
                (0, Some(column)) => format!("{}- ", " ".repeat(column)),
                _ => spaces.clone(),
            };
            let key = &entry.key;
            let path = path.clone().key(key);
            match &entry.value {
                Value::Scalar(text) => {
                    let mut line = format!("{lead}{key}: {text}");
                    if let Some(comment) = &entry.inline_comment {
                        line.push_str(&format!(" # {comment}"));
                    }
                    self.push_scalar(path, line, entry.inline_comment.clone());
                }
                Value::Mapping(children) if children.is_empty() => {
                    self.lines.push(format!("{lead}{key}: {{}}"));
                }
                Value::Sequence(items) if items.is_empty() => {
                    self.lines.push(format!("{lead}{key}: []"));
                }
                Value::Mapping(children) => {
                    self.lines.push(format!("{lead}{key}:"));
                    self.entries(children, indent + 2, None, &path);
                }
                Value::Sequence(items) => {
                    self.lines.push(format!("{lead}{key}:"));
                    self.items(items, indent + 2, &path);
                }
            }
        }
    }

    /// Write the items of a sequence with dashes at column `indent`.
    fn items(&mut self, items: &[Value], indent: usize, path: &YamlPath) {
        let spaces = " ".repeat(indent);
        for (index, item) in items.iter().enumerate() {
            let path = path.clone().index(index);
            match item {
                Value::Scalar(text) => self.push_scalar(path, format!("{spaces}- {text}"), None),
                Value::Mapping(children) if children.is_empty() => {
                    self.lines.push(format!("{spaces}- {{}}"));
                }
                Value::Sequence(children) if children.is_empty() => {
                    self.lines.push(format!("{spaces}- []"));
                }
                Value::Mapping(children) => self.entries(children, indent + 2, Some(indent), &path),
                Value::Sequence(children) => {
                    self.lines.push(format!("{spaces}-"));
                    self.items(children, indent + 2, &path);
                }
            }
        }
    }
}

fn comment() -> impl Strategy<Value = Option<String>> {
    prop::option::of("[a-zA-Z0-9 ]{0,12}")
}

fn entries(
    value: impl Strategy<Value = Value>,
    size: std::ops::Range<usize>,
) -> impl Strategy<Value = Vec<Entry>> {
    prop::collection::btree_map("[a-z][a-z0-9-]{0,8}", (value, comment(), comment()), size)
        .prop_map(|map| {
            map.into_iter()
                .map(|(key, (value, comment_above, inline_comment))| Entry {
                    key,
                    value,
                    comment_above,
                    inline_comment,
                })
                .collect()
        })
}

fn value() -> impl Strategy<Value = Value> {
    let leaf = "[a-z][a-z0-9./-]{0,12}".prop_map(Value::Scalar);
    leaf.prop_recursive(4, 48, 5, |inner| {
        prop_oneof![
            entries(inner.clone(), 0..5).prop_map(Value::Mapping),
            prop::collection::vec(inner, 0..5).prop_map(Value::Sequence),
        ]
    })
}

fn document() -> impl Strategy<Value = Vec<Entry>> {
    entries(value(), 1..6)
}

proptest! {
    #[test]
    fn generated_document_renders_unchanged(entries in document()) {
        let (text, _) = Emitter::emit(&entries);
        let document = YamlDocument::parse(&text).expect("generated text parses");
        prop_assert_eq!(document.render(), text.as_str());

        let crlf = text.replace('\n', "\r\n");
        let document = YamlDocument::parse(&crlf).expect("generated CRLF text parses");
        prop_assert_eq!(document.render(), crlf);
    }

    #[test]
    fn scalar_edit_changes_only_its_line(
        entries in document(),
        pick in any::<prop::sample::Index>(),
        new_value in "[ -~äöüß€日本]{0,20}",
    ) {
        let (text, scalars) = Emitter::emit(&entries);
        prop_assume!(!scalars.is_empty());
        let target = &scalars[pick.index(scalars.len())];

        let mut document = YamlDocument::parse(&text).expect("generated text parses");
        document
            .set_scalar(&target.path, Scalar::String(new_value.clone()))
            .expect("edit succeeds");
        let after = document.render();

        let before_lines: Vec<&str> = text.lines().collect();
        let after_lines: Vec<&str> = after.lines().collect();
        prop_assert_eq!(before_lines.len(), after_lines.len(), "text after edit:\n{}", after);
        for (index, (old, new)) in before_lines.iter().zip(&after_lines).enumerate() {
            if index != target.line {
                prop_assert_eq!(old, new, "line {} changed:\n{}", index + 1, after);
            }
        }
        if let Some(comment) = &target.inline_comment {
            let suffix = format!(" # {comment}");
            prop_assert!(
                after_lines[target.line].ends_with(&suffix),
                "inline comment lost:\n{}",
                after
            );
        }

        let reparsed = YamlDocument::parse(&after).expect("edited text parses");
        prop_assert_eq!(reparsed.scalar(&target.path), Some(Scalar::String(new_value)));
    }
}
