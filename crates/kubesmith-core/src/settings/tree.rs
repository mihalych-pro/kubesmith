//! The read of TOML and YAML settings text into one untyped tree, and the
//! typed read of the known keys from that tree.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

use toml_edit::DocumentMut;

use super::keys::{Key, Value, ValueKind, ValueProblem};
use super::problem::{Problem, ProblemKind, ProblemPlace};
use super::search::Format;
use crate::model::Value as YamlValue;
use crate::model::untyped::read_value;
use crate::yaml::{YamlDocument, YamlError};

/// An untyped value of a settings file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Tree {
    /// A TOML table or a YAML mapping, in the order of the file.
    Table(Vec<(String, Tree)>),
    /// A list.
    List(Vec<Tree>),
    /// A string.
    Text(String),
    /// An integer.
    Integer(i64),
    /// A boolean.
    Bool(bool),
    /// A YAML null.
    Null,
    /// Another value, for example a float or a TOML date.
    Other,
}

/// The editable document of a settings file.
#[derive(Clone)]
pub(super) enum Editable {
    /// A TOML document.
    Toml(DocumentMut),
    /// A YAML document.
    Yaml(YamlDocument),
}

/// Parse `text` of the format `format` into its editable document and its
/// tree. `file` names the file in a problem.
///
/// # Errors
///
/// Returns a syntax problem with the line and the column only.
pub(super) fn parse(format: Format, text: &str, file: &Path) -> Result<(Editable, Tree), Problem> {
    let syntax = |place| Problem {
        file: file.to_path_buf(),
        place,
        kind: ProblemKind::Syntax,
    };
    match format {
        Format::Toml => {
            let document = text.parse::<DocumentMut>().map_err(|error| {
                let offset = error.span().map_or(0, |span| span.start);
                let (line, column) = line_column(text, offset);
                syntax(ProblemPlace::Position { line, column })
            })?;
            let tree = toml_table(document.as_table());
            Ok((Editable::Toml(document), tree))
        }
        Format::Yaml => {
            let yaml_place = |error: YamlError| match error {
                YamlError::Syntax { line, column, .. } => ProblemPlace::Position { line, column },
                YamlError::MultipleDocuments => ProblemPlace::File,
            };
            let document = YamlDocument::parse(text).map_err(|error| syntax(yaml_place(error)))?;
            let value = read_value(text).map_err(|error| syntax(yaml_place(error)))?;
            Ok((Editable::Yaml(document), yaml_tree(value)))
        }
    }
}

/// Return the line and the column of the byte `offset` of `text`, both
/// starting at 1. The column counts characters.
fn line_column(text: &str, offset: usize) -> (usize, usize) {
    let mut offset = offset.min(text.len());
    while !text.is_char_boundary(offset) {
        offset -= 1;
    }
    let before = &text[..offset];
    let line = before.matches('\n').count() + 1;
    let line_start = before.rfind('\n').map_or(0, |position| position + 1);
    let column = before[line_start..].chars().count() + 1;
    (line, column)
}

/// Convert a TOML table into a tree.
fn toml_table(table: &dyn toml_edit::TableLike) -> Tree {
    Tree::Table(
        table
            .iter()
            .map(|(key, item)| (key.to_owned(), toml_item(item)))
            .collect(),
    )
}

/// Convert a TOML item into a tree.
fn toml_item(item: &toml_edit::Item) -> Tree {
    match item {
        toml_edit::Item::Value(value) => toml_value(value),
        toml_edit::Item::Table(table) => toml_table(table),
        toml_edit::Item::None | toml_edit::Item::ArrayOfTables(_) => Tree::Other,
    }
}

/// Convert a TOML value into a tree.
fn toml_value(value: &toml_edit::Value) -> Tree {
    match value {
        toml_edit::Value::String(text) => Tree::Text(text.value().clone()),
        toml_edit::Value::Integer(number) => Tree::Integer(*number.value()),
        toml_edit::Value::Boolean(flag) => Tree::Bool(*flag.value()),
        toml_edit::Value::Array(array) => Tree::List(array.iter().map(toml_value).collect()),
        toml_edit::Value::InlineTable(table) => toml_table(table),
        toml_edit::Value::Float(_) | toml_edit::Value::Datetime(_) => Tree::Other,
    }
}

/// Convert a value of the strict YAML read into a tree.
fn yaml_tree(value: YamlValue) -> Tree {
    match value {
        YamlValue::Null => Tree::Null,
        YamlValue::Bool(flag) => Tree::Bool(flag),
        YamlValue::Number(text) => text.parse().map_or(Tree::Other, Tree::Integer),
        YamlValue::String(text) => Tree::Text(text),
        YamlValue::Sequence(items) => Tree::List(items.into_iter().map(yaml_tree).collect()),
        YamlValue::Mapping(entries) => Tree::Table(
            entries
                .into_iter()
                .map(|(key, value)| (key, yaml_tree(value)))
                .collect(),
        ),
    }
}

/// The valid values of the known keys of one file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Layer {
    /// The valid values.
    pub(super) values: BTreeMap<Key, Value>,
    /// The keys that the file sets to a value that is not valid.
    pub(super) invalid: BTreeSet<Key>,
}

impl Layer {
    /// Return true when the file sets `key`, with a valid value or not.
    pub(super) fn has(&self, key: Key) -> bool {
        self.values.contains_key(&key) || self.invalid.contains(&key)
    }
}

/// Read the known keys of `root`. A wrong value of a key, or a section that
/// is not a table, adds a problem to `problems` and gives no value. A null
/// section or key counts as absent, except for `secrets.env_patterns`.
/// Unknown keys are not problems.
pub(super) fn read_layer(root: &Tree, file: &Path, problems: &mut Vec<Problem>) -> Layer {
    let mut layer = Layer::default();
    let mut problem = |place, kind| {
        problems.push(Problem {
            file: file.to_path_buf(),
            place,
            kind,
        });
    };
    let entries = match root {
        Tree::Table(entries) => entries.as_slice(),
        Tree::Null => &[],
        _ => {
            problem(ProblemPlace::File, ProblemKind::RootNotMapping);
            return layer;
        }
    };
    let mut bad_sections = BTreeSet::new();
    for key in Key::ALL {
        let section = match find(entries, key.section()) {
            None | Some(Tree::Null) => continue,
            Some(Tree::Table(section)) => section,
            Some(_) => {
                if bad_sections.insert(key.section()) {
                    problem(
                        ProblemPlace::Section(key.section()),
                        ProblemKind::SectionNotTable,
                    );
                }
                continue;
            }
        };
        match find(section, key.name()) {
            None => {}
            Some(Tree::Null) if key != Key::SecretEnvPatterns => {}
            Some(tree) => match typed_value(key, tree) {
                Ok(value) => {
                    layer.values.insert(key, value);
                }
                Err(value_problem) => {
                    layer.invalid.insert(key);
                    problem(ProblemPlace::Key(key), ProblemKind::Value(value_problem));
                }
            },
        }
    }
    layer
}

/// Return the value of the entry `name` of `entries`.
fn find<'a>(entries: &'a [(String, Tree)], name: &str) -> Option<&'a Tree> {
    entries
        .iter()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value)
}

/// Read the value of `key` from `tree` and check it.
fn typed_value(key: Key, tree: &Tree) -> Result<Value, ValueProblem> {
    let value = match (key.kind(), tree) {
        (ValueKind::Language, Tree::Text(text)) => {
            Value::Language(text.parse().map_err(|_| ValueProblem::NotAllowed)?)
        }
        (ValueKind::Theme, Tree::Text(text)) => {
            Value::Theme(text.parse().map_err(|_| ValueProblem::NotAllowed)?)
        }
        (ValueKind::Scheme, Tree::Text(text)) => Value::Scheme(text.clone()),
        (ValueKind::SchemeSource, Tree::Text(text)) => {
            Value::SchemeSource(text.parse().map_err(|_| ValueProblem::NotAllowed)?)
        }
        (ValueKind::ColorDepth, Tree::Text(text)) => {
            Value::ColorDepth(text.parse().map_err(|_| ValueProblem::NotAllowed)?)
        }
        (ValueKind::Bool, Tree::Bool(flag)) => Value::Bool(*flag),
        (ValueKind::Count, Tree::Integer(number)) => {
            Value::Count(usize::try_from(*number).map_err(|_| ValueProblem::NotAllowed)?)
        }
        (ValueKind::List, Tree::List(items)) => Value::List(
            items
                .iter()
                .map(|item| match item {
                    Tree::Text(text) => Ok(text.clone()),
                    _ => Err(ValueProblem::WrongType),
                })
                .collect::<Result<_, _>>()?,
        ),
        (ValueKind::Secret, Tree::Text(text)) => {
            Value::Secret(super::keys::SecretString::new(text))
        }
        _ => return Err(ValueProblem::WrongType),
    };
    key.check(&value)?;
    Ok(value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::Language;
    use crate::settings::types::{LanguageSetting, ThemeMode};

    /// Read `text` of `format` and return the layer and the problems.
    fn read(format: Format, text: &str) -> (Layer, Vec<Problem>) {
        let file = Path::new("/fictional/config");
        let (_, tree) = parse(format, text, file).unwrap();
        let mut problems = Vec::new();
        let layer = read_layer(&tree, file, &mut problems);
        (layer, problems)
    }

    /// Return the places and kinds of `problems`.
    fn places(problems: &[Problem]) -> Vec<(ProblemPlace, ProblemKind)> {
        problems
            .iter()
            .map(|problem| (problem.place, problem.kind))
            .collect()
    }

    #[test]
    fn toml_and_yaml_give_the_same_values() {
        let toml = "[general]\nlanguage = \"ru\"\n[appearance]\nmode = \"dark\"\n\
                    [files]\nmax_depth = 3\nignore = [\"*.tmp\"]\nread_only = true\n";
        let yaml = "general: {language: ru}\nappearance:\n  mode: dark\n\
                    files:\n  max_depth: 3\n  ignore: ['*.tmp']\n  read_only: yes\n";

        let (from_toml, toml_problems) = read(Format::Toml, toml);
        let (from_yaml, yaml_problems) = read(Format::Yaml, yaml);

        assert_eq!(toml_problems, []);
        assert_eq!(yaml_problems, []);
        assert_eq!(from_toml, from_yaml);
        assert_eq!(
            from_toml.values.get(&Key::Language),
            Some(&Value::Language(LanguageSetting::Fixed(Language::Ru)))
        );
        assert_eq!(
            from_toml.values.get(&Key::ThemeMode),
            Some(&Value::Theme(ThemeMode::Dark))
        );
        assert_eq!(from_toml.values.get(&Key::MaxDepth), Some(&Value::Count(3)));
        assert_eq!(
            from_toml.values.get(&Key::Ignore),
            Some(&Value::List(vec!["*.tmp".to_owned()]))
        );
        assert_eq!(
            from_toml.values.get(&Key::ReadOnly),
            Some(&Value::Bool(true))
        );
    }

    #[test]
    fn dotted_keys_and_inline_tables_are_sections() {
        let (layer, problems) = read(
            Format::Toml,
            "general.language = \"de\"\nappearance = { mode = \"light\" }\n",
        );
        assert_eq!(problems, []);
        assert_eq!(layer.values.len(), 2);
    }

    #[test]
    fn wrong_values_are_problems_and_give_no_value() {
        let toml = "[general]\nlanguage = \"fr\"\n[files]\nmax_depth = -1\n\
                    read_only = \"yes\"\nbackup_patterns = [\"[z-a]\"]\nignore = [1]\n\
                    [appearance]\nmode = 5\n";
        let (layer, problems) = read(Format::Toml, toml);

        assert!(layer.values.is_empty());
        assert_eq!(
            places(&problems),
            [
                (
                    ProblemPlace::Key(Key::Language),
                    ProblemKind::Value(ValueProblem::NotAllowed)
                ),
                (
                    ProblemPlace::Key(Key::ThemeMode),
                    ProblemKind::Value(ValueProblem::WrongType)
                ),
                (
                    ProblemPlace::Key(Key::MaxDepth),
                    ProblemKind::Value(ValueProblem::NotAllowed)
                ),
                (
                    ProblemPlace::Key(Key::Ignore),
                    ProblemKind::Value(ValueProblem::WrongType)
                ),
                (
                    ProblemPlace::Key(Key::BackupPatterns),
                    ProblemKind::Value(ValueProblem::InvalidPattern { index: Some(0) })
                ),
                (
                    ProblemPlace::Key(Key::ReadOnly),
                    ProblemKind::Value(ValueProblem::WrongType)
                ),
            ]
        );
        assert!(layer.has(Key::Language));
        assert!(!layer.has(Key::SourceFiles));
    }

    #[test]
    fn yaml_scalars_follow_go_yaml_v2_rules() {
        let (layer, problems) = read(
            Format::Yaml,
            "appearance:\n  mode: no\nfiles:\n  max_depth: 0\n",
        );
        assert!(layer.values.is_empty());
        assert_eq!(
            places(&problems),
            [
                (
                    ProblemPlace::Key(Key::ThemeMode),
                    ProblemKind::Value(ValueProblem::WrongType)
                ),
                (
                    ProblemPlace::Key(Key::MaxDepth),
                    ProblemKind::Value(ValueProblem::NotAllowed)
                ),
            ]
        );
    }

    #[test]
    fn section_that_is_not_a_table_is_one_problem() {
        let (layer, problems) = read(Format::Toml, "files = 3\n[general]\nlanguage = \"en\"\n");
        assert_eq!(layer.values.len(), 1);
        assert_eq!(
            places(&problems),
            [(ProblemPlace::Section("files"), ProblemKind::SectionNotTable)]
        );
    }

    #[test]
    fn null_sections_and_keys_are_absent_and_unknown_keys_are_kept_quietly() {
        let (layer, problems) = read(
            Format::Yaml,
            "general:\nfiles:\n  max_depth:\ntui: {mouse: true}\nappearance: {mode: dark, extra: 1}\n",
        );
        assert_eq!(problems, []);
        assert_eq!(layer.values.len(), 1);
    }

    #[test]
    fn empty_and_comment_only_files_are_empty() {
        for (format, text) in [
            (Format::Toml, ""),
            (Format::Toml, "# only a comment\n"),
            (Format::Yaml, ""),
            (Format::Yaml, "# only a comment\n"),
            (Format::Yaml, "---\n"),
        ] {
            let (layer, problems) = read(format, text);
            assert_eq!(layer, Layer::default(), "{text:?}");
            assert_eq!(problems, [], "{text:?}");
        }
    }

    #[test]
    fn yaml_root_that_is_not_a_mapping_is_a_problem() {
        let (layer, problems) = read(Format::Yaml, "- a\n");
        assert_eq!(layer, Layer::default());
        assert_eq!(
            places(&problems),
            [(ProblemPlace::File, ProblemKind::RootNotMapping)]
        );
    }

    #[test]
    fn syntax_errors_give_the_line_and_the_column_only() {
        let file = Path::new("/fictional/config.toml");
        for (format, text, line) in [
            (Format::Toml, "[general", 1),
            (Format::Toml, "a = 1\nb = \"secret-value", 2),
            (Format::Yaml, "a: 1\nb: [secret-value\n", 3),
            (Format::Yaml, "a: 1\na: 2\n", 2),
        ] {
            let problem = parse(format, text, file).err().unwrap();
            assert_eq!(problem.kind, ProblemKind::Syntax, "{text:?}");
            let ProblemPlace::Position { line: found, .. } = problem.place else {
                panic!("no position for {text:?}");
            };
            assert_eq!(found, line, "{text:?}");
            assert!(!problem.to_string().contains("secret-value"));
            assert!(!format!("{problem:?}").contains("secret-value"));
        }
    }

    #[test]
    fn line_column_counts_characters() {
        assert_eq!(line_column("ab\näö x", 8), (2, 4));
        assert_eq!(line_column("", 5), (1, 1));
        assert_eq!(line_column("ab", 2), (1, 3));
    }
}
