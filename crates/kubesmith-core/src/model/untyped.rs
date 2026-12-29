//! The strict read of the text into an untyped [`Value`] tree, as kubectl
//! reads it.
//!
//! A first pass with the YAML parser of `serde-saphyr` collects every
//! scalar with its style, tag and text. Then `serde-saphyr` reads the
//! structure: it refuses invalid YAML that the lossless parser accepts and
//! alias bombs, and it expands aliases. The model gives each scalar the
//! type that go-yaml v2 gives, applies merge keys in the order of go-yaml
//! v2, and refuses duplicate keys.

use std::collections::HashMap;
use std::fmt;

use serde::de::{self, Deserialize, Deserializer, MapAccess, SeqAccess, Visitor};
use serde_saphyr::budget::BudgetBreach;
use serde_saphyr::granit_parser::{ErrorKind, Event, Parser, ScalarStyle, ScanError};
use serde_saphyr::{Budget, Location, Options, Spanned};

use super::resolve::{PlainType, plain_type, tagged_type};
use super::types::Value;
use crate::yaml::{SyntaxProblem, YamlError};

/// The nesting limit of `serde-saphyr`. Each YAML level costs two: one for
/// the collection and one for the span wrapper of the model. So the model
/// reads about 256 levels, like the flow limit of the lossless parser.
const MAX_DEPTH: usize = 512;

/// The stack size of the thread of the strict read. The parser recurses
/// once per nesting level and uses about 40 KiB per level in a debug build,
/// so the limit of [`MAX_DEPTH`] needs about 10 MiB. The system reserves the
/// stack and uses memory only for the part that the read touches.
const READ_STACK_BYTES: usize = 64 * 1024 * 1024;

/// Read `text` into an untyped value. Empty text gives [`Value::Null`].
///
/// # Errors
///
/// Returns [`YamlError::Syntax`] with the line and the column only, because
/// the messages of the parsers can quote the text. The class is
/// [`SyntaxProblem::NestedTooDeeply`] for too deep nesting and
/// [`SyntaxProblem::Other`] for all other errors: invalid YAML, a duplicate
/// key, a merge key with a value that is not a mapping, a scalar that does
/// not have the type of its tag, a `!!binary` or `!!timestamp` scalar, and
/// text that breaks a size limit of `serde-saphyr`, for example an alias
/// bomb.
pub(crate) fn read_value(text: &str) -> Result<Value, YamlError> {
    std::thread::scope(|scope| {
        let reader = std::thread::Builder::new()
            .name("kubesmith-yaml-read".to_owned())
            .stack_size(READ_STACK_BYTES)
            .spawn_scoped(scope, || read_value_on_this_thread(text));
        match reader {
            Ok(handle) => handle
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic)),
            // Without a new thread the read runs here, with a smaller stack.
            Err(_) => read_value_on_this_thread(text),
        }
    })
}

/// Read `text` as [`read_value`] does, on the current thread.
fn read_value_on_this_thread(text: &str) -> Result<Value, YamlError> {
    let scalars = scalars(text)?;
    let root = serde_saphyr::from_str_with_options::<Option<Spanned<Node>>>(text, options())
        .map_err(|error| saphyr_error(&error))?;
    match root {
        Some(node) => Converter { scalars: &scalars }.value(&node),
        None => Ok(Value::Null),
    }
}

/// Return the options of the strict read.
fn options() -> Options {
    // `Options` and `Budget` are non-exhaustive, so the fields change after `default`.
    let mut budget = Budget::default();
    // The ratio of aliases to anchors refuses valid files, for example many
    // users that share one `exec` anchor. The absolute limits on aliases,
    // events and nodes still stop an alias bomb.
    budget.enforce_alias_anchor_ratio = false;
    budget.max_depth = MAX_DEPTH;
    let mut options = Options::default();
    options.budget = Some(budget);
    // The model checks duplicate keys and applies merge keys itself.
    options.duplicate_keys = serde_saphyr::DuplicateKeyPolicy::PassThrough;
    options.merge_keys = serde_saphyr::MergeKeyPolicy::AsOrdinary;
    // An error must not carry a snippet of the text.
    options.with_snippet = false;
    options.crop_radius = 0;
    // `.inf` and `.nan` reach the visitor as text instead of an error.
    options.non_finite_float_policy = serde_saphyr::NonFiniteFloatPolicy::AsString;
    options
}

/// Map an error of `serde-saphyr` to a syntax error with its position only.
fn saphyr_error(error: &serde_saphyr::Error) -> YamlError {
    let problem = match error {
        serde_saphyr::Error::Budget {
            breach: BudgetBreach::Depth { .. },
            ..
        } => SyntaxProblem::NestedTooDeeply,
        _ => SyntaxProblem::Other,
    };
    let (line, column) = error
        .location()
        .map_or((1, 1), |location| (location.line(), location.column()));
    syntax_error(line, column, problem)
}

/// Return a syntax error at `line` and `column`, both starting at 1.
fn syntax_error(line: u64, column: u64, problem: SyntaxProblem) -> YamlError {
    YamlError::Syntax {
        line: usize::try_from(line).unwrap_or(usize::MAX),
        column: usize::try_from(column).unwrap_or(usize::MAX),
        problem,
    }
}

/// Return a syntax error of the class `Other` at `location`.
fn error_at(location: Location) -> YamlError {
    syntax_error(location.line(), location.column(), SyntaxProblem::Other)
}

/// A scalar as the parser reads it.
struct ScalarInfo {
    /// The text after escape processing.
    text: String,
    /// True for a plain scalar, false for a quoted or block scalar.
    plain: bool,
    /// True for an omitted value, for example after `key:`.
    omitted: bool,
    /// The tag in its long form, if any.
    tag: Option<String>,
}

/// The start and the length of a node in characters.
type SpanKey = (u64, u64);

/// Return a syntax error at the position of the parser error `error`.
fn parser_error(error: &ScanError) -> YamlError {
    let marker = error.marker();
    let line = u64::try_from(marker.line()).unwrap_or(u64::MAX);
    let column = u64::try_from(marker.col()).unwrap_or(u64::MAX);
    let problem = match error.kind() {
        ErrorKind::RecursionLimitExceeded => SyntaxProblem::NestedTooDeeply,
        _ => SyntaxProblem::Other,
    };
    // The parser counts columns from 0.
    syntax_error(line, column.saturating_add(1), problem)
}

/// A scalar of a text, after escape processing and line folding.
///
/// `Debug` shows only the line and the length, because the text can be a
/// secret.
pub(crate) struct LineScalar {
    /// The line where the scalar starts, starting at 1. For a block scalar
    /// it is the first line of the content.
    pub(crate) line: usize,
    /// The text of the scalar.
    pub(crate) text: String,
}

impl fmt::Debug for LineScalar {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LineScalar")
            .field("line", &self.line)
            .field("len", &self.text.len())
            .finish()
    }
}

/// Return every scalar of `text`, keys included, in the order of the text.
/// An alias gives no scalar.
///
/// # Errors
///
/// Returns a syntax error at the position of the parser error.
pub(crate) fn line_scalars(text: &str) -> Result<Vec<LineScalar>, YamlError> {
    let mut found = Vec::new();
    for item in Parser::new_from_str(text) {
        let (event, span) = item.map_err(|error| parser_error(&error))?;
        if let Event::Scalar { value, .. } = event {
            found.push(LineScalar {
                line: span.start.line(),
                text: value.into_owned(),
            });
        }
    }
    Ok(found)
}

/// Return every scalar of `text` by its span.
///
/// # Errors
///
/// Returns a syntax error at the position of the parser error.
fn scalars(text: &str) -> Result<HashMap<SpanKey, ScalarInfo>, YamlError> {
    let mut scalars = HashMap::new();
    for item in Parser::new_from_str(text) {
        let (event, span) = item.map_err(|error| parser_error(&error))?;
        if let Event::Scalar {
            value, style, tag, ..
        } = event
        {
            let start = u64::try_from(span.start.index()).unwrap_or(u64::MAX);
            let end = u64::try_from(span.end.index()).unwrap_or(u64::MAX);
            let (plain, omitted) = match style {
                ScalarStyle::Plain { implicit, .. } => (true, implicit),
                _ => (false, false),
            };
            let info = ScalarInfo {
                text: value.into_owned(),
                plain,
                omitted,
                tag: tag.map(|tag| format!("{}{}", tag.handle(), tag.suffix())),
            };
            scalars.insert((start, end.saturating_sub(start)), info);
        }
    }
    Ok(scalars)
}

/// A node as `serde-saphyr` gives it.
enum Node {
    /// A scalar. Its type comes from the [`ScalarInfo`] at its span.
    Scalar,
    Sequence(Vec<Spanned<Node>>),
    Mapping(Vec<(Spanned<Key>, Spanned<Node>)>),
}

/// A mapping key. A key must be a scalar, as in kubectl.
struct Key;

/// Converts nodes to values with the scalar information of the first pass.
struct Converter<'a> {
    scalars: &'a HashMap<SpanKey, ScalarInfo>,
}

impl Converter<'_> {
    /// Convert `node` to a [`Value`].
    fn value(&self, node: &Spanned<Node>) -> Result<Value, YamlError> {
        match &node.value {
            Node::Scalar => self.scalar(node.defined),
            Node::Sequence(items) => items
                .iter()
                .map(|item| self.value(item))
                .collect::<Result<_, _>>()
                .map(Value::Sequence),
            Node::Mapping(entries) => self.mapping(entries).map(Value::Mapping),
        }
    }

    /// Convert the entries of a mapping as go-yaml v2 does: in the order of
    /// the text, a merge key copies the keys of its mappings over the keys
    /// before it, and a later key replaces the value of a merged key.
    fn mapping(
        &self,
        entries: &[(Spanned<Key>, Spanned<Node>)],
    ) -> Result<Vec<(String, Value)>, YamlError> {
        let mut result = Entries::default();
        let mut written = HashMap::new();
        for (key, value) in entries {
            let info = self.info(key.defined)?;
            if is_merge(info) {
                self.merge(value, &mut result)?;
                continue;
            }
            if written.insert(info.text.as_str(), ()).is_some() {
                return Err(error_at(key.referenced));
            }
            result.set(info.text.clone(), self.value(value)?);
        }
        Ok(result.entries)
    }

    /// Copy the keys of the merge value `node` into `result`. In a sequence
    /// of mappings, an earlier mapping wins, so the mappings apply from the
    /// last to the first.
    fn merge(&self, node: &Spanned<Node>, result: &mut Entries) -> Result<(), YamlError> {
        let mappings: Vec<&Spanned<Node>> = match &node.value {
            Node::Mapping(_) => vec![node],
            Node::Sequence(items) => items.iter().rev().collect(),
            Node::Scalar => return Err(error_at(node.referenced)),
        };
        for mapping in mappings {
            let Node::Mapping(entries) = &mapping.value else {
                return Err(error_at(mapping.referenced));
            };
            for (key, value) in self.mapping(entries)? {
                result.set(key, value);
            }
        }
        Ok(())
    }

    /// Return the value of the scalar at `location`.
    fn scalar(&self, location: Location) -> Result<Value, YamlError> {
        let info = self.info(location)?;
        let found = match &info.tag {
            Some(tag) => tagged_type(tag, &info.text).map_err(|_| error_at(location))?,
            None if info.omitted => PlainType::Null,
            None if info.plain => plain_type(&info.text),
            None => PlainType::String,
        };
        Ok(match found {
            PlainType::Null => Value::Null,
            PlainType::Bool(flag) => Value::Bool(flag),
            PlainType::Integer | PlainType::Float => Value::Number(info.text.clone()),
            PlainType::String => Value::String(info.text.clone()),
        })
    }

    /// Return the scalar information at `location`.
    ///
    /// # Errors
    ///
    /// Returns a syntax error when the first pass has no scalar there. Both
    /// passes use the same parser, so this does not occur for valid input.
    fn info(&self, location: Location) -> Result<&ScalarInfo, YamlError> {
        let span = location.span();
        self.scalars
            .get(&(span.offset(), span.len()))
            .ok_or_else(|| error_at(location))
    }
}

/// Return true when the key `info` is a merge key of go-yaml v2: a plain
/// `<<` without a tag, or `<<` with the tag `!!merge`.
fn is_merge(info: &ScalarInfo) -> bool {
    info.text == "<<"
        && match &info.tag {
            None => info.plain,
            Some(tag) => tag == "tag:yaml.org,2002:merge",
        }
}

/// Mapping entries in the order of their first key, with fast lookup.
#[derive(Default)]
struct Entries {
    entries: Vec<(String, Value)>,
    positions: HashMap<String, usize>,
}

impl Entries {
    /// Set `key` to `value`. A key that exists keeps its position.
    fn set(&mut self, key: String, value: Value) {
        match self.positions.get(&key) {
            Some(&position) => self.entries[position].1 = value,
            None => {
                self.positions.insert(key.clone(), self.entries.len());
                self.entries.push((key, value));
            }
        }
    }
}

impl<'de> Deserialize<'de> for Node {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(NodeVisitor)
    }
}

/// Builds a [`Node`] from any YAML node.
struct NodeVisitor;

impl<'de> Visitor<'de> for NodeVisitor {
    type Value = Node;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a YAML node")
    }

    fn visit_bool<E>(self, _value: bool) -> Result<Node, E> {
        Ok(Node::Scalar)
    }

    fn visit_i64<E>(self, _value: i64) -> Result<Node, E> {
        Ok(Node::Scalar)
    }

    fn visit_i128<E>(self, _value: i128) -> Result<Node, E> {
        Ok(Node::Scalar)
    }

    fn visit_u64<E>(self, _value: u64) -> Result<Node, E> {
        Ok(Node::Scalar)
    }

    fn visit_u128<E>(self, _value: u128) -> Result<Node, E> {
        Ok(Node::Scalar)
    }

    fn visit_f64<E>(self, _value: f64) -> Result<Node, E> {
        Ok(Node::Scalar)
    }

    fn visit_str<E>(self, _value: &str) -> Result<Node, E> {
        Ok(Node::Scalar)
    }

    fn visit_bytes<E>(self, _value: &[u8]) -> Result<Node, E> {
        Ok(Node::Scalar)
    }

    fn visit_unit<E>(self) -> Result<Node, E> {
        Ok(Node::Scalar)
    }

    fn visit_none<E>(self) -> Result<Node, E> {
        Ok(Node::Scalar)
    }

    fn visit_some<D: Deserializer<'de>>(self, deserializer: D) -> Result<Node, D::Error> {
        Node::deserialize(deserializer)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, mut access: A) -> Result<Node, A::Error> {
        let mut items = Vec::new();
        while let Some(item) = access.next_element()? {
            items.push(item);
        }
        Ok(Node::Sequence(items))
    }

    fn visit_map<A: MapAccess<'de>>(self, mut access: A) -> Result<Node, A::Error> {
        let mut entries = Vec::new();
        while let Some(entry) = access.next_entry()? {
            entries.push(entry);
        }
        Ok(Node::Mapping(entries))
    }
}

impl<'de> Deserialize<'de> for Key {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_any(KeyVisitor)
    }
}

/// Accepts a scalar key and refuses a collection.
struct KeyVisitor;

impl<'de> Visitor<'de> for KeyVisitor {
    type Value = Key;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a scalar mapping key")
    }

    fn visit_bool<E>(self, _value: bool) -> Result<Key, E> {
        Ok(Key)
    }

    fn visit_i64<E>(self, _value: i64) -> Result<Key, E> {
        Ok(Key)
    }

    fn visit_i128<E>(self, _value: i128) -> Result<Key, E> {
        Ok(Key)
    }

    fn visit_u64<E>(self, _value: u64) -> Result<Key, E> {
        Ok(Key)
    }

    fn visit_u128<E>(self, _value: u128) -> Result<Key, E> {
        Ok(Key)
    }

    fn visit_f64<E>(self, _value: f64) -> Result<Key, E> {
        Ok(Key)
    }

    fn visit_str<E>(self, _value: &str) -> Result<Key, E> {
        Ok(Key)
    }

    fn visit_bytes<E>(self, _value: &[u8]) -> Result<Key, E> {
        Ok(Key)
    }

    fn visit_unit<E>(self) -> Result<Key, E> {
        Ok(Key)
    }

    fn visit_none<E>(self) -> Result<Key, E> {
        Ok(Key)
    }

    fn visit_seq<A: SeqAccess<'de>>(self, _access: A) -> Result<Key, A::Error> {
        Err(de::Error::custom("a mapping key must be a scalar"))
    }

    fn visit_map<A: MapAccess<'de>>(self, _access: A) -> Result<Key, A::Error> {
        Err(de::Error::custom("a mapping key must be a scalar"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn line_scalars_decode_every_style_and_give_the_start_line() {
        let text = "a: 'it''s'\nb: \"x\\\"y\\u006F\"\nc: >-\n  one\n  two\nd: &s plain\ne: *s\n";
        let scalars = line_scalars(text).expect("valid text");
        let found: Vec<(usize, &str)> = scalars
            .iter()
            .map(|scalar| (scalar.line, scalar.text.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                (1, "a"),
                (1, "it's"),
                (2, "b"),
                (2, "x\"yo"),
                (3, "c"),
                (4, "one two"),
                (6, "d"),
                (6, "plain"),
                (7, "e"),
            ]
        );
    }

    #[test]
    fn debug_of_a_line_scalar_hides_the_text() {
        let scalar = LineScalar {
            line: 3,
            text: "fictional-MARKER".to_owned(),
        };
        assert_eq!(format!("{scalar:?}"), "LineScalar { line: 3, len: 16 }");
    }

    fn mapping(text: &str) -> Vec<(String, Value)> {
        match read_value(text).expect("text reads") {
            Value::Mapping(entries) => entries,
            other => panic!("not a mapping: {other:?}"),
        }
    }

    fn value_of(text: &str, key: &str) -> Value {
        mapping(text)
            .into_iter()
            .find(|(name, _)| name == key)
            .map(|(_, value)| value)
            .expect("key exists")
    }

    #[test]
    fn plain_scalars_get_the_go_yaml_type() {
        let text = "a: yes\nb: off\nc: 0755\nd: yES\ne: ~\nf: 2001-12-14\ng: 1_\n";
        assert_eq!(value_of(text, "a"), Value::Bool(true));
        assert_eq!(value_of(text, "b"), Value::Bool(false));
        assert_eq!(value_of(text, "c"), Value::Number("0755".to_owned()));
        assert_eq!(value_of(text, "d"), Value::String("yES".to_owned()));
        assert_eq!(value_of(text, "e"), Value::Null);
        assert_eq!(value_of(text, "g"), Value::Number("1_".to_owned()));
    }

    #[test]
    fn quoted_block_and_str_tagged_scalars_are_strings() {
        let text = "a: 'yes'\nb: \"0755\"\nc: !!str on\nd: |-\n  true\ne: >-\n  017\n";
        for (key, expected) in [
            ("a", "yes"),
            ("b", "0755"),
            ("c", "on"),
            ("d", "true"),
            ("e", "017"),
        ] {
            assert_eq!(
                value_of(text, key),
                Value::String(expected.to_owned()),
                "{key}"
            );
        }
    }

    #[test]
    fn tagged_scalars_get_the_go_yaml_type() {
        let text = "a: !!bool yes\nb: !foo 0755\nc: !!int \"12\"\nd: !!null ~\ne: !!str\n";
        assert_eq!(value_of(text, "a"), Value::Bool(true));
        assert_eq!(value_of(text, "b"), Value::String("0755".to_owned()));
        assert_eq!(value_of(text, "c"), Value::Number("12".to_owned()));
        assert_eq!(value_of(text, "d"), Value::Null);
        assert_eq!(value_of(text, "e"), Value::String(String::new()));
    }

    #[test]
    fn tagged_scalars_that_kubectl_refuses_are_errors_at_their_position() {
        for (text, column) in [
            ("a: 1\nb: !!bool tRUE\n", 11),
            ("a: 1\nb: !!null x\n", 11),
            ("a: 1\nb: !!binary ZGV2\n", 13),
            ("a: 1\nb: !!timestamp 2001-12-14\n", 16),
        ] {
            assert_eq!(
                read_value(text),
                Err(YamlError::Syntax {
                    line: 2,
                    column,
                    problem: SyntaxProblem::Other
                }),
                "{text:?}"
            );
        }
    }

    #[test]
    fn too_deep_nesting_is_nested_too_deeply() {
        let block: String = (0..300)
            .map(|level| format!("{}- \n", "  ".repeat(level)))
            .collect();
        let flow = format!("a: {}{}\n", "[".repeat(300), "]".repeat(300));
        for text in [block, flow] {
            assert!(
                matches!(
                    read_value(&text),
                    Err(YamlError::Syntax {
                        problem: SyntaxProblem::NestedTooDeeply,
                        ..
                    })
                ),
                "{:?}",
                read_value(&text)
            );
        }
    }

    #[test]
    fn deep_nesting_within_the_limit_reads() {
        let depth = 250;
        let text = format!("a: {}x{}\n", "[".repeat(depth), "]".repeat(depth));
        let mut value = value_of(&text, "a");
        for _ in 0..depth {
            let Value::Sequence(mut items) = value else {
                panic!("a sequence at every level");
            };
            value = items.remove(0);
        }
        assert_eq!(value, Value::String("x".to_owned()));
    }

    #[test]
    fn many_aliases_of_one_anchor_read() {
        let mut text = String::from("base: &base {command: fictional-login}\nusers:\n");
        for index in 0..300 {
            text.push_str(&format!("- name: u{index}\n  exec: *base\n"));
        }
        let Value::Sequence(users) = value_of(&text, "users") else {
            panic!("users is a sequence");
        };
        assert_eq!(users.len(), 300);
    }

    #[test]
    fn alias_bomb_is_refused() {
        let mut text = String::from("a: &a [x,x,x,x,x,x,x,x,x,x]\n");
        let names = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
        for pair in names.windows(2) {
            let alias = format!("*{}", pair[0]);
            text.push_str(&format!(
                "{}: &{} [{}]\n",
                pair[1],
                pair[1],
                vec![alias; 10].join(",")
            ));
        }
        assert!(matches!(read_value(&text), Err(YamlError::Syntax { .. })));
    }

    #[test]
    fn anchored_and_aliased_plain_scalars_get_the_go_yaml_type() {
        let text = "a: &flag on\nb: *flag\nc: &text yES\nd: *text\n";
        assert_eq!(value_of(text, "a"), Value::Bool(true));
        assert_eq!(value_of(text, "b"), Value::Bool(true));
        assert_eq!(value_of(text, "d"), Value::String("yES".to_owned()));
    }

    #[test]
    fn merge_keys_are_expanded() {
        let text = "base: &base\n  server: https://a.example.invalid\n  colors: yes\nother:\n  <<: *base\n  server: https://b.example.invalid\n";
        let Value::Mapping(other) = value_of(text, "other") else {
            panic!("other is a mapping");
        };
        assert!(other.contains(&(
            "server".to_owned(),
            Value::String("https://b.example.invalid".to_owned())
        )));
        assert!(other.contains(&("colors".to_owned(), Value::Bool(true))));
        assert_eq!(other.len(), 2);
    }

    #[test]
    fn plain_keys_keep_their_written_text() {
        let keys: Vec<String> = mapping("1.0: a\ntrue: b\n'quoted': c\nyES: d\n")
            .into_iter()
            .map(|(key, _)| key)
            .collect();
        assert_eq!(keys, ["1.0", "true", "quoted", "yES"]);
    }

    #[test]
    fn empty_values_stay_null_before_the_next_key() {
        for text in [
            "a:\nb: yes\n",
            "a:\n\nb: yes\n",
            "{a: , b: yes}\n",
            "{a:, b: yes}\n",
            "a: !!str\nb: yes\n",
        ] {
            let entries = mapping(text);
            assert_eq!(entries[1], ("b".to_owned(), Value::Bool(true)), "{text:?}");
            assert_ne!(entries[0].1, Value::String("b".to_owned()), "{text:?}");
        }
        assert_eq!(value_of("a:\nb: yes\n", "a"), Value::Null);
        let Value::Sequence(items) = value_of("list:\n-\n- yes\n", "list") else {
            panic!("list is a sequence");
        };
        assert_eq!(items, [Value::Null, Value::Bool(true)]);
    }

    #[test]
    fn plain_scalars_after_multi_byte_characters_are_found() {
        let text = "größe: 'äöü'\nnote: \"日本語\"\na: yES\nb: 0755\n";
        assert_eq!(value_of(text, "a"), Value::String("yES".to_owned()));
        assert_eq!(value_of(text, "b"), Value::Number("0755".to_owned()));
        assert_eq!(value_of(text, "größe"), Value::String("äöü".to_owned()));
    }

    #[test]
    fn multi_line_plain_scalar_is_folded() {
        assert_eq!(
            value_of("a: one\n  two\n", "a"),
            Value::String("one two".to_owned())
        );
    }

    #[test]
    fn empty_and_comment_only_text_is_null() {
        assert_eq!(read_value(""), Ok(Value::Null));
        assert_eq!(read_value("# only a comment\n"), Ok(Value::Null));
    }

    #[test]
    fn duplicate_key_is_a_syntax_error_without_the_key() {
        let error = read_value("a: 1\nsecret-MARKER: x\nsecret-MARKER: y\n").unwrap_err();
        assert_eq!(
            error,
            YamlError::Syntax {
                line: 3,
                column: 1,
                problem: SyntaxProblem::Other
            }
        );
        assert!(!error.to_string().contains("MARKER"));
    }

    #[test]
    fn collection_key_is_a_syntax_error() {
        assert!(matches!(
            read_value("? [a, b]\n: c\n"),
            Err(YamlError::Syntax { line: 1, .. })
        ));
    }

    #[test]
    fn large_numbers_read_as_numbers() {
        assert_eq!(
            value_of("a: 99999999999999999999999\n", "a"),
            Value::Number("99999999999999999999999".to_owned())
        );
    }
}
