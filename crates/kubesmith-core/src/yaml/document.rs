//! The lossless YAML document and its edit operations.

use std::fmt;

use yaml_edit::{Parse, ParseErrorKind, PositionedParseError, YamlFile, YamlNode};

use super::error::{NodeKind, SyntaxProblem, YamlEditError, YamlError};
use super::path::{PathSegment, Scalar, YamlPath};
use super::plain::{self, Context};

/// One YAML document that renders back to its input text when no edit was made.
///
/// Edits change only the node at their path. Comments, key order, unknown
/// fields, anchors and formatting outside that node stay as they are.
///
/// `Debug` shows only the length of the text, because the text can hold
/// tokens and keys. There is no `Display`, so a format string cannot print
/// the document by accident. Use [`YamlDocument::render`] to get the text.
#[derive(Clone)]
pub struct YamlDocument {
    parsed: Parse<YamlFile>,
}

// Check at compile time that threads can move and share a document.
const _: () = {
    const fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<YamlDocument>();
};

/// The value of one entry of [`YamlDocument::fill_empty_root`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootValue<'a> {
    /// A string, written plain or quoted by the scalar rules.
    Text(&'a str),
    /// An empty mapping, written `{}`.
    EmptyMapping,
}

/// A node of the syntax tree, grouped by the kinds that paths and edits use.
enum Node {
    Mapping(yaml_edit::Mapping),
    Sequence(yaml_edit::Sequence),
    Scalar(yaml_edit::Scalar),
    /// An alias or a tagged node. Paths do not go through it.
    Other,
}

impl From<YamlNode> for Node {
    fn from(node: YamlNode) -> Self {
        match node {
            YamlNode::Mapping(mapping) => Self::Mapping(mapping),
            YamlNode::Sequence(sequence) => Self::Sequence(sequence),
            YamlNode::Scalar(scalar) => Self::Scalar(scalar),
            YamlNode::Alias(_) | YamlNode::TaggedNode(_) => Self::Other,
        }
    }
}

impl YamlDocument {
    /// Parse `text` as one YAML document.
    ///
    /// Empty text gives an empty document. Comments and directives before
    /// the document start marker `---` and comments after the end marker
    /// `...` are part of the document text and render back unchanged.
    ///
    /// # Errors
    ///
    /// Returns [`YamlError::Syntax`] with the position of the first syntax
    /// error, or [`YamlError::MultipleDocuments`] when `text` holds more
    /// than one document.
    pub fn parse(text: &str) -> Result<Self, YamlError> {
        let parsed = YamlFile::parse(text);
        check_parsed(text, &parsed)?;
        Ok(Self { parsed })
    }

    /// Return the text of the document.
    pub fn render(&self) -> String {
        self.parsed.tree().to_string()
    }

    /// Return the scalar at `path`, or `None` when the path does not lead to
    /// a scalar or the scalar is null.
    ///
    /// A quoted or block scalar is a string. A plain scalar is a boolean or
    /// an integer when YAML 1.2 reads it so, and a string in all other cases.
    pub fn scalar(&self, path: &YamlPath) -> Option<Scalar> {
        match resolve(&self.parsed.tree(), path.segments()) {
            Ok(Node::Scalar(scalar)) => scalar_value(&scalar),
            _ => None,
        }
    }

    /// Return the kind of the node at `path`, or `None` when no node is
    /// there. A null value is a scalar. An alias or a tagged node gives
    /// `None`, because paths do not go through it.
    pub fn node_kind(&self, path: &YamlPath) -> Option<NodeKind> {
        match resolve(&self.parsed.tree(), path.segments()).ok()? {
            Node::Mapping(_) => Some(NodeKind::Mapping),
            Node::Sequence(_) => Some(NodeKind::Sequence),
            Node::Scalar(_) => Some(NodeKind::Scalar),
            Node::Other => None,
        }
    }

    /// Return true when the node at `path` is an alias or a tagged node.
    pub fn is_alias_or_tagged(&self, path: &YamlPath) -> bool {
        matches!(
            resolve(&self.parsed.tree(), path.segments()),
            Ok(Node::Other)
        )
    }

    /// Return true when the node at `path`, or a node inside it, defines an
    /// anchor. An edit that replaces such a node can break the aliases of
    /// the anchor. The root path gives false.
    pub fn has_anchor(&self, path: &YamlPath) -> bool {
        child_node(&self.parsed.tree(), path).is_ok_and(|node| defines_anchor(&node))
    }

    /// Return true when the node at `path` itself defines an anchor and an
    /// alias in the document refers to it. An edit inside such a node
    /// changes the value of the alias too. An anchor on a node inside it
    /// does not count. The root path gives false.
    pub fn has_referenced_anchor(&self, path: &YamlPath) -> bool {
        let Ok(node) = child_node(&self.parsed.tree(), path) else {
            return false;
        };
        let Some(name) = own_anchor(&node) else {
            return false;
        };
        let reference = format!("*{name}");
        let root = yaml_edit::AsYaml::as_node(&node).and_then(|syntax| syntax.ancestors().last());
        root.is_some_and(|root| {
            root.descendants_with_tokens().any(|element| {
                element.kind() == yaml_edit::SyntaxKind::REFERENCE
                    && element
                        .as_token()
                        .is_some_and(|token| token.text() == reference)
            })
        })
    }

    /// Replace the alias or the tagged node at `path` with a null scalar in
    /// its place. The key keeps its position and its inline comment, so a
    /// later edit sets the new value there. A tagged block collection goes
    /// away with all its lines. Return true when the text changed, and false
    /// when the node is not an alias or a tagged node.
    ///
    /// # Errors
    ///
    /// Returns an error when the path is empty, the node does not exist or a
    /// parent node has the wrong kind, and [`YamlEditError::InvalidResult`]
    /// when the new text does not hold the same entries with a null at
    /// `path`. The document is then unchanged.
    pub fn replace_with_null(&mut self, path: &YamlPath) -> Result<bool, YamlEditError> {
        let file = self.parsed.tree();
        let node = child_node(&file, path)?;
        if !matches!(node, YamlNode::Alias(_) | YamlNode::TaggedNode(_)) {
            return Ok(false);
        }
        let range = own_text_range(&node).ok_or(YamlEditError::NotFound {
            depth: path.segments().len(),
        })?;
        self.replace_range_with_null(path, range)?;
        Ok(true)
    }

    /// Replace the bytes `range` of the node at `path` with `null`. Keep the
    /// result only when the node at `path` is then null and its parent has
    /// the same number of entries.
    fn replace_range_with_null(
        &mut self,
        path: &YamlPath,
        (start, end): (usize, usize),
    ) -> Result<(), YamlEditError> {
        let (parent, _) = split_last(path)?;
        let siblings = entry_count(&self.parsed.tree(), parent);
        let text = self.render();
        let mut changed = self.clone();
        changed.replace_text(&format!("{}null{}", &text[..start], &text[end..]))?;
        let is_null =
            changed.node_kind(path) == Some(NodeKind::Scalar) && changed.scalar(path).is_none();
        if !is_null || entry_count(&changed.parsed.tree(), parent) != siblings {
            return Err(YamlEditError::InvalidResult);
        }
        *self = changed;
        Ok(())
    }

    /// Return the number of entries of the mapping or the number of items of
    /// the sequence at `path`. Return `None` when the node at `path` is not
    /// a mapping or a sequence.
    pub fn child_count(&self, path: &YamlPath) -> Option<usize> {
        entry_count(&self.parsed.tree(), path.segments())
    }

    /// Return the keys of the mapping at `path` in the order of the file.
    /// Return `None` when the node at `path` is not a mapping.
    ///
    /// A key that is not a scalar is left out. A merge key `<<` is a key
    /// like any other: the function does not follow it.
    pub fn keys(&self, path: &YamlPath) -> Option<Vec<String>> {
        let Node::Mapping(mapping) = resolve(&self.parsed.tree(), path.segments()).ok()? else {
            return None;
        };
        let keys = mapping
            .keys()
            .filter_map(|key| key.as_scalar().map(yaml_edit::Scalar::as_string))
            .collect();
        Some(keys)
    }

    /// Set the scalar at `path` to `value`.
    ///
    /// The last segment of `path` is a key of a mapping or an index of a
    /// sequence. A missing key is added at the end of its mapping. An empty
    /// flow mapping `{}` in a block collection becomes a block mapping when
    /// it gets its first key. A string that looks like another type is
    /// written with quotes.
    ///
    /// # Errors
    ///
    /// Returns an error when the path is empty, a parent node is missing or
    /// has the wrong kind, the index is out of range, or the current value is
    /// not a scalar. The document is then unchanged.
    pub fn set_scalar(&mut self, path: &YamlPath, value: Scalar) -> Result<(), YamlEditError> {
        self.edit(|file| set_scalar_in(file, path, value, Current::ScalarOrMissing))
    }

    /// Apply several edits of `edits` to one tree and parse the text once,
    /// after the last edit. This is much faster than single edits when an
    /// operation changes many nodes of a large document.
    ///
    /// # Errors
    ///
    /// Returns the first error of `edits`, or [`YamlEditError::InvalidResult`]
    /// when the new text does not parse. The document is then unchanged.
    pub fn batch(
        &mut self,
        edits: impl FnOnce(&YamlBatch<'_>) -> Result<(), YamlEditError>,
    ) -> Result<(), YamlEditError> {
        self.edit(|file| edits(&YamlBatch { file }))
    }

    /// Rename a mapping key without replacing another entry.
    pub(crate) fn rename_key(
        &mut self,
        parent: &YamlPath,
        from: &str,
        to: &str,
    ) -> Result<(), YamlEditError> {
        self.edit(|file| {
            let path = parent.segments();
            let Node::Mapping(mapping) = resolve(file, path)? else {
                return Err(wrong_parent(&PathSegment::Key(from.to_owned()), path.len()));
            };
            let depth = path.len() + 1;
            if mapping.get(to).is_some() {
                return Err(YamlEditError::KeyExists { depth });
            }
            if mapping.rename_key(from, to) {
                Ok(())
            } else {
                Err(YamlEditError::NotFound { depth })
            }
        })
    }

    /// Remove the mapping entry or the sequence item at `path`.
    ///
    /// The lines of the node and its inline comment go away with it.
    ///
    /// # Errors
    ///
    /// Returns an error when the path is empty, the node does not exist or a
    /// parent node has the wrong kind. The document is then unchanged.
    pub fn remove(&mut self, path: &YamlPath) -> Result<(), YamlEditError> {
        let (parent_path, last) = split_last(path)?;
        self.edit(|file| {
            let depth = parent_path.len();
            let removed = match (resolve(file, parent_path)?, last) {
                (Node::Mapping(mapping), PathSegment::Key(key)) => {
                    mapping.remove(key.as_str()).is_some()
                }
                (Node::Sequence(sequence), PathSegment::Index(index)) => {
                    sequence.remove(*index).is_some()
                }
                (_, segment) => return Err(wrong_parent(segment, depth)),
            };
            if removed {
                Ok(())
            } else {
                Err(YamlEditError::NotFound { depth: depth + 1 })
            }
        })
    }

    /// Append an empty mapping as the last item of the sequence at `path`.
    ///
    /// Later edits fill the new mapping. Until then it renders as `{}`.
    /// An empty flow sequence `[]` in a block collection becomes a block
    /// sequence.
    ///
    /// # Errors
    ///
    /// Returns an error when the node at `path` is missing or is not a
    /// sequence. The document is then unchanged.
    pub fn push_mapping(&mut self, path: &YamlPath) -> Result<(), YamlEditError> {
        self.edit(|file| {
            sequence_to_fill(file, path.segments())?.push(yaml_edit::Mapping::new());
            Ok(())
        })
    }

    /// Add an empty mapping under a key. The last segment of `path` is the
    /// key and its parent is a mapping. The key is missing or holds null.
    /// A null value is replaced in its place.
    ///
    /// Later edits fill the new mapping. Until then it renders as `{}`.
    /// This makes the parent mappings that a later [`set_scalar`] needs.
    ///
    /// # Errors
    ///
    /// Returns an error when the path is empty, the parent is missing or is
    /// not a mapping, or the key holds a value other than null. The document
    /// is then unchanged.
    ///
    /// [`set_scalar`]: YamlDocument::set_scalar
    pub fn insert_mapping(&mut self, path: &YamlPath) -> Result<(), YamlEditError> {
        self.insert_empty(path, yaml_edit::Mapping::new())
    }

    /// Add an empty sequence under a key. The last segment of `path` is the
    /// key and its parent is a mapping. The key is missing or holds null.
    /// A null value is replaced in its place.
    ///
    /// Later edits fill the new sequence. Until then it renders as `[]`.
    ///
    /// # Errors
    ///
    /// Returns an error when the path is empty, the parent is missing or is
    /// not a mapping, or the key holds a value other than null. The document
    /// is then unchanged.
    pub fn insert_sequence(&mut self, path: &YamlPath) -> Result<(), YamlEditError> {
        self.insert_empty(path, yaml_edit::Sequence::new())
    }

    /// Append a copy of the sequence item at `path` as the last item of the
    /// same sequence. The copy keeps the text of the item, with its
    /// comments, and gets the indentation of the new position.
    ///
    /// # Errors
    ///
    /// Returns an error when the last segment of `path` is not an index, the
    /// item is missing, or the item defines an anchor. A copy of an anchor
    /// would change the target of later aliases. The document is then
    /// unchanged.
    pub fn push_copy(&mut self, path: &YamlPath) -> Result<(), YamlEditError> {
        let (parent_path, last) = split_last(path)?;
        self.edit(|file| {
            let depth = parent_path.len();
            let (Node::Sequence(sequence), PathSegment::Index(index)) =
                (resolve(file, parent_path)?, last)
            else {
                return Err(wrong_parent(last, depth));
            };
            let item = sequence
                .get(*index)
                .ok_or(YamlEditError::NotFound { depth: depth + 1 })?;
            if defines_anchor(&item) {
                return Err(YamlEditError::HasAnchor { depth: depth + 1 });
            }
            sequence.push(item);
            Ok(())
        })
    }

    /// Insert the scalar `value` as a new sequence item. The last segment of
    /// `path` is the index of the new item; the index equal to the length of
    /// the sequence appends the item. Later items move one position up.
    ///
    /// An empty flow sequence `[]` in a block collection becomes a block
    /// sequence. A string that looks like another type is written with
    /// quotes.
    ///
    /// # Errors
    ///
    /// Returns an error when the last segment is not an index, the parent is
    /// missing or is not a sequence, or the index is past the end. The
    /// document is then unchanged.
    pub fn insert_scalar(&mut self, path: &YamlPath, value: Scalar) -> Result<(), YamlEditError> {
        self.insert_item(path, |sequence, index| match value {
            Scalar::String(text) => {
                let context = context_of(sequence.is_flow_style());
                sequence.insert(index, string_value(&text, context));
            }
            Scalar::Bool(flag) => sequence.insert(index, flag),
            Scalar::Integer(number) => sequence.insert(index, number),
        })
    }

    /// Insert an empty mapping as a new sequence item, as
    /// [`insert_scalar`](YamlDocument::insert_scalar) does for a scalar.
    /// Later edits fill the new mapping. Until then it renders as `{}`.
    ///
    /// # Errors
    ///
    /// The errors of [`insert_scalar`](YamlDocument::insert_scalar).
    pub fn insert_mapping_item(&mut self, path: &YamlPath) -> Result<(), YamlEditError> {
        self.insert_item(path, |sequence, index| {
            sequence.insert(index, yaml_edit::Mapping::new());
        })
    }

    /// Move the sequence item at `path` to the position `to` of the same
    /// sequence. `to` is the position in the sequence after the move. In a
    /// block sequence the item keeps its text with its inline comment, and
    /// comment lines between items stay where they are.
    ///
    /// # Errors
    ///
    /// Returns an error when the last segment of `path` is not an index, the
    /// item is missing, `to` is past the last item, or the item defines an
    /// anchor. The document is then unchanged.
    pub fn move_item(&mut self, path: &YamlPath, to: usize) -> Result<(), YamlEditError> {
        let (parent_path, last) = split_last(path)?;
        let depth = parent_path.len();
        let file = self.parsed.tree();
        let (Node::Sequence(sequence), PathSegment::Index(from)) =
            (resolve(&file, parent_path)?, last)
        else {
            return Err(wrong_parent(last, depth));
        };
        let item = sequence
            .get(*from)
            .ok_or(YamlEditError::NotFound { depth: depth + 1 })?;
        if to >= sequence.len() {
            return Err(YamlEditError::NotFound { depth: depth + 1 });
        }
        if defines_anchor(&item) {
            return Err(YamlEditError::HasAnchor { depth: depth + 1 });
        }
        if *from == to {
            return Ok(());
        }
        if sequence.is_flow_style() {
            sequence.remove(*from);
            sequence.insert(to, item);
            return self.replace_text(&file.to_string());
        }
        let text = self.render();
        let moved = move_entry_text(&text, &entry_ranges(&sequence), *from, to);
        self.replace_text(&moved)
    }

    /// Insert a new item with `insert` at the index at the end of `path`.
    fn insert_item(
        &mut self,
        path: &YamlPath,
        insert: impl FnOnce(&yaml_edit::Sequence, usize),
    ) -> Result<(), YamlEditError> {
        let (parent_path, last) = split_last(path)?;
        self.edit(|file| {
            let depth = parent_path.len();
            let PathSegment::Index(index) = last else {
                return Err(YamlEditError::WrongKind {
                    depth,
                    expected: NodeKind::Sequence,
                });
            };
            let sequence = sequence_to_fill(file, parent_path)?;
            if *index > sequence.len() {
                return Err(YamlEditError::NotFound { depth: depth + 1 });
            }
            insert(&sequence, *index);
            Ok(())
        })
    }

    /// Make the root a block mapping with `entries` when the document has
    /// no root node or a null root, for example an empty file, a file with
    /// only comments, a lone `---` or `null`. Comments and markers stay.
    /// Return true when the text changed, and false when the root is a
    /// mapping already.
    ///
    /// A string that looks like another type is written with quotes. An
    /// empty mapping is written `{}`. It becomes a block mapping when a later
    /// edit gives it its first key.
    ///
    /// # Errors
    ///
    /// Returns [`YamlEditError::WrongKind`] when the root is a sequence or a
    /// scalar other than null, and [`YamlEditError::InvalidResult`] when the
    /// new text does not parse. The document is then unchanged.
    pub fn fill_empty_root(
        &mut self,
        entries: &[(&str, RootValue<'_>)],
    ) -> Result<bool, YamlEditError> {
        let text = self.render();
        let lines: Vec<String> = entries
            .iter()
            .map(|(key, value)| {
                let value = match value {
                    RootValue::Text(text) => plain_or_quoted(text),
                    RootValue::EmptyMapping => "{}".to_owned(),
                };
                format!("{}: {value}", plain_or_quoted(key))
            })
            .collect();
        let mapping = lines.join("\n");
        let root = self
            .parsed
            .tree()
            .document()
            .and_then(|document| document_root(&document));
        let filled = match root {
            None => {
                // The mapping goes before a document end marker `...`.
                let end = document_end_marker(&text).unwrap_or(text.len());
                let (before, after) = text.split_at(end);
                let separator = if before.is_empty() || before.ends_with('\n') {
                    ""
                } else {
                    "\n"
                };
                format!("{before}{separator}{mapping}\n{after}")
            }
            Some(Node::Mapping(_)) => return Ok(false),
            Some(Node::Scalar(scalar)) if scalar_value(&scalar).is_none() => {
                let range = yaml_edit::AsYaml::as_node(&scalar)
                    .map(|node| node.text_range())
                    .ok_or(YamlEditError::NotFound { depth: 0 })?;
                let (start, end) = (usize::from(range.start()), usize::from(range.end()));
                let before = &text[..start];
                let after = &text[end..];
                // The mapping starts on its own line, also after `--- `.
                let before = match before.trim_end_matches(' ') {
                    trimmed if trimmed.is_empty() || trimmed.ends_with('\n') => trimmed.to_owned(),
                    trimmed => format!("{trimmed}\n"),
                };
                let end_of_line = if after.is_empty() { "\n" } else { "" };
                format!("{before}{mapping}{end_of_line}{after}")
            }
            Some(_) => {
                return Err(YamlEditError::WrongKind {
                    depth: 0,
                    expected: NodeKind::Mapping,
                });
            }
        };
        self.replace_text(&filled)?;
        Ok(true)
    }

    /// Put the empty collection `value` under the key at the end of `path`.
    fn insert_empty(
        &mut self,
        path: &YamlPath,
        value: impl yaml_edit::AsYaml,
    ) -> Result<(), YamlEditError> {
        let (parent_path, last) = split_last(path)?;
        self.edit(|file| {
            let depth = parent_path.len();
            let PathSegment::Key(key) = last else {
                return Err(YamlEditError::WrongKind {
                    depth,
                    expected: NodeKind::Mapping,
                });
            };
            let mapping = mapping_to_fill(file, parent_path)?;
            if let Some(current) = mapping.get(key.as_str()) {
                let is_null = current
                    .as_scalar()
                    .is_some_and(|scalar| scalar_value(scalar).is_none());
                if !is_null {
                    return Err(YamlEditError::KeyExists { depth: depth + 1 });
                }
            }
            mapping.set(key.as_str(), value);
            Ok(())
        })
    }

    /// Apply `change` to a new mutable tree and keep the result only when
    /// `change` succeeds and the new text parses as one document.
    fn edit(
        &mut self,
        change: impl FnOnce(&YamlFile) -> Result<(), YamlEditError>,
    ) -> Result<(), YamlEditError> {
        // Each call of `tree` makes a separate tree. A change to it does
        // not touch `self.parsed`.
        let file = self.parsed.tree();
        change(&file)?;
        self.replace_text(&file.to_string())
    }
}

impl YamlDocument {
    /// Keep `text` as the new text when it parses as one document.
    fn replace_text(&mut self, text: &str) -> Result<(), YamlEditError> {
        let parsed = YamlFile::parse(text);
        check_parsed(text, &parsed).map_err(|_| YamlEditError::InvalidResult)?;
        self.parsed = parsed;
        Ok(())
    }
}

/// Return the byte ranges of the entries of a block sequence. An entry
/// starts at its dash and ends after its line break, with its inline comment.
fn entry_ranges(sequence: &yaml_edit::Sequence) -> Vec<std::ops::Range<usize>> {
    yaml_edit::AsYaml::as_node(sequence)
        .map(|node| {
            node.children()
                .filter(|child| child.kind() == yaml_edit::SyntaxKind::SEQUENCE_ENTRY)
                .map(|child| {
                    let range = child.text_range();
                    usize::from(range.start())..usize::from(range.end())
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Return `text` with the entry at `from` moved to the position `to`. The
/// entries change places; each place keeps its own line break.
fn move_entry_text(
    text: &str,
    ranges: &[std::ops::Range<usize>],
    from: usize,
    to: usize,
) -> String {
    let mut order: Vec<usize> = (0..ranges.len()).collect();
    let moved = order.remove(from);
    order.insert(to, moved);
    let mut result = String::with_capacity(text.len());
    let mut position = 0;
    for (slot, source) in ranges.iter().zip(&order) {
        result.push_str(&text[position..slot.start]);
        let line_break = line_break_of(&text[slot.clone()]);
        let entry = &text[ranges[*source].clone()];
        result.push_str(&entry[..entry.len() - line_break_of(entry).len()]);
        result.push_str(line_break);
        position = slot.end;
    }
    result.push_str(&text[position..]);
    result
}

/// Return the line break at the end of `text`: `\r\n`, `\n` or nothing.
fn line_break_of(text: &str) -> &str {
    if text.ends_with("\r\n") {
        "\r\n"
    } else if text.ends_with('\n') {
        "\n"
    } else {
        ""
    }
}

impl fmt::Debug for YamlDocument {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("YamlDocument")
            .field("len", &self.render().len())
            .finish()
    }
}

/// The kinds of current value that [`set_scalar_in`] accepts.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Current {
    /// The current value is a scalar. A missing key is added.
    ScalarOrMissing,
    /// The current node exists. It can be of any kind.
    AnyExisting,
}

/// Set the node at `path` of `file` to the scalar `value`. `current` tells
/// which current values the edit accepts.
fn set_scalar_in(
    file: &YamlFile,
    path: &YamlPath,
    value: Scalar,
    current: Current,
) -> Result<(), YamlEditError> {
    let (parent_path, last) = split_last(path)?;
    let depth = parent_path.len();
    match last {
        PathSegment::Key(key) => {
            let mapping = mapping_to_fill(file, parent_path)?;
            match (mapping.get(key.as_str()), current) {
                (Some(node), Current::ScalarOrMissing) => expect_scalar(node, depth + 1)?,
                (None, Current::AnyExisting) => {
                    return Err(YamlEditError::NotFound { depth: depth + 1 });
                }
                _ => {}
            }
            match value {
                Scalar::String(text) => {
                    let context = context_of(mapping.is_flow_style());
                    mapping.set(key.as_str(), string_value(&text, context));
                }
                Scalar::Bool(flag) => mapping.set(key.as_str(), flag),
                Scalar::Integer(number) => mapping.set(key.as_str(), number),
            }
            Ok(())
        }
        PathSegment::Index(index) => {
            let Node::Sequence(sequence) = resolve(file, parent_path)? else {
                return Err(wrong_parent(last, depth));
            };
            let node = sequence
                .get(*index)
                .ok_or(YamlEditError::NotFound { depth: depth + 1 })?;
            if current == Current::ScalarOrMissing {
                expect_scalar(node, depth + 1)?;
            }
            match value {
                Scalar::String(text) => {
                    let context = context_of(sequence.is_flow_style());
                    sequence.set(*index, string_value(&text, context))
                }
                Scalar::Bool(flag) => sequence.set(*index, flag),
                Scalar::Integer(number) => sequence.set(*index, number),
            };
            Ok(())
        }
    }
}

/// Edits of one [`YamlDocument::batch`]. The edits apply to one tree; the
/// text is parsed once, after the last edit.
pub struct YamlBatch<'a> {
    file: &'a YamlFile,
}

impl YamlBatch<'_> {
    /// Set the scalar at `path` to `value`, as [`YamlDocument::set_scalar`]
    /// does.
    ///
    /// # Errors
    ///
    /// The errors of [`YamlDocument::set_scalar`].
    pub fn set_scalar(&self, path: &YamlPath, value: Scalar) -> Result<(), YamlEditError> {
        set_scalar_in(self.file, path, value, Current::ScalarOrMissing)
    }

    /// Put the scalar `value` in place of the node at `path`. The node can
    /// be a scalar, a mapping, a sequence, an alias or a tagged node. The
    /// entry keeps its place in its collection.
    ///
    /// # Errors
    ///
    /// Returns [`YamlEditError::NotFound`] when no node is at `path`, for
    /// example when a key of the file is not a string and the path cannot
    /// address it. The other errors are those of
    /// [`YamlDocument::set_scalar`].
    pub fn replace_with_scalar(&self, path: &YamlPath, value: Scalar) -> Result<(), YamlEditError> {
        set_scalar_in(self.file, path, value, Current::AnyExisting)
    }
}

/// Return an error for the first syntax error of `parsed`, or when `parsed`
/// holds more than one document.
fn check_parsed(text: &str, parsed: &Parse<YamlFile>) -> Result<(), YamlError> {
    if let Some(error) = parsed.positioned_errors().first() {
        let position = yaml_edit::byte_offset_to_line_column(text, error.range.start as usize);
        return Err(YamlError::Syntax {
            line: position.line,
            column: position.column,
            problem: classify(error),
        });
    }
    if parsed.tree().documents().nth(1).is_some() {
        return Err(YamlError::MultipleDocuments);
    }
    Ok(())
}

/// Map a parser error to its class.
///
/// The message of the parser often quotes the document text, so it is
/// never shown. Only the fixed start of the message selects the class.
fn classify(error: &PositionedParseError) -> SyntaxProblem {
    match error.kind {
        ParseErrorKind::UnterminatedString => SyntaxProblem::UnterminatedString,
        ParseErrorKind::UnclosedFlowSequence => SyntaxProblem::UnclosedFlowSequence,
        ParseErrorKind::UnclosedFlowMapping => SyntaxProblem::UnclosedFlowMapping,
        ParseErrorKind::Other => {
            let message = error.message.as_str();
            if message.starts_with("Unexpected token in ") {
                SyntaxProblem::UnexpectedToken
            } else if message.starts_with("Content after the document end marker") {
                SyntaxProblem::ContentAfterDocumentEnd
            } else if message.starts_with("Content after the document could not be parsed") {
                SyntaxProblem::ContentAfterDocument
            } else if message.starts_with("Collection nested too deeply") {
                SyntaxProblem::NestedTooDeeply
            } else {
                SyntaxProblem::Other
            }
        }
    }
}

/// Split `path` into the path of the parent and the last segment.
fn split_last(path: &YamlPath) -> Result<(&[PathSegment], &PathSegment), YamlEditError> {
    path.segments()
        .split_last()
        .map(|(last, parent)| (parent, last))
        .ok_or(YamlEditError::EmptyPath)
}

/// Return the node at the end of `path`, as its parent mapping or sequence
/// holds it. The root path is an error.
fn child_node(file: &YamlFile, path: &YamlPath) -> Result<YamlNode, YamlEditError> {
    let (parent_path, last) = split_last(path)?;
    let depth = parent_path.len();
    let child = match (resolve(file, parent_path)?, last) {
        (Node::Mapping(mapping), PathSegment::Key(key)) => mapping.get(key.as_str()),
        (Node::Sequence(sequence), PathSegment::Index(index)) => sequence.get(*index),
        (_, segment) => return Err(wrong_parent(segment, depth)),
    };
    child.ok_or(YamlEditError::NotFound { depth: depth + 1 })
}

/// Return the number of entries or items of the collection at `segments`.
fn entry_count(file: &YamlFile, segments: &[PathSegment]) -> Option<usize> {
    match resolve(file, segments).ok()? {
        Node::Mapping(mapping) => Some(mapping.len()),
        Node::Sequence(sequence) => Some(sequence.len()),
        Node::Scalar(_) | Node::Other => None,
    }
}

/// Return the byte range of the own text of `node`: from its start to the
/// end of its last token that is not a space, a line break, an indent or a
/// comment. The syntax range of a block collection also covers the line
/// break and the indent before the next entry, which belong to that entry.
fn own_text_range(node: &YamlNode) -> Option<(usize, usize)> {
    let syntax = yaml_edit::AsYaml::as_node(node)?;
    let start = usize::from(syntax.text_range().start());
    let end = syntax
        .descendants_with_tokens()
        .filter_map(|element| element.into_token())
        .filter(|token| {
            !matches!(
                token.kind(),
                yaml_edit::SyntaxKind::WHITESPACE
                    | yaml_edit::SyntaxKind::NEWLINE
                    | yaml_edit::SyntaxKind::INDENT
                    | yaml_edit::SyntaxKind::COMMENT
            )
        })
        .last()
        .map_or(start, |token| usize::from(token.text_range().end()));
    Some((start, end))
}

/// Return the name of the anchor that `node` itself defines. The anchor is
/// a token of the sequence entry or the mapping value that holds the node,
/// next to the node.
fn own_anchor(node: &YamlNode) -> Option<String> {
    let syntax = yaml_edit::AsYaml::as_node(node)?;
    let holder = syntax
        .parent()
        .filter(|parent| {
            matches!(
                parent.kind(),
                yaml_edit::SyntaxKind::SEQUENCE_ENTRY | yaml_edit::SyntaxKind::VALUE
            )
        })
        .unwrap_or_else(|| syntax.clone());
    holder
        .children_with_tokens()
        .filter_map(|element| element.into_token())
        .find(|token| token.kind() == yaml_edit::SyntaxKind::ANCHOR)
        .map(|token| token.text().trim_start_matches('&').to_owned())
}

/// Follow `segments` from the document root and return the node at the end.
fn resolve(file: &YamlFile, segments: &[PathSegment]) -> Result<Node, YamlEditError> {
    let mut node = file
        .document()
        .and_then(|document| document_root(&document))
        .ok_or(YamlEditError::NotFound { depth: 0 })?;
    for (depth, segment) in segments.iter().enumerate() {
        let child = match (&node, segment) {
            (Node::Mapping(mapping), PathSegment::Key(key)) => mapping.get(key.as_str()),
            (Node::Sequence(sequence), PathSegment::Index(index)) => sequence.get(*index),
            (_, segment) => return Err(wrong_parent(segment, depth)),
        };
        node = child
            .map(Node::from)
            .ok_or(YamlEditError::NotFound { depth: depth + 1 })?;
    }
    Ok(node)
}

/// Return the mapping at `path`, ready to get a new entry.
///
/// An empty flow mapping `{}` in a block collection is first replaced by an
/// empty block mapping. The new entries then go on their own lines.
fn mapping_to_fill(
    file: &YamlFile,
    path: &[PathSegment],
) -> Result<yaml_edit::Mapping, YamlEditError> {
    let Node::Mapping(mapping) = resolve(file, path)? else {
        return Err(YamlEditError::WrongKind {
            depth: path.len(),
            expected: NodeKind::Mapping,
        });
    };
    if !(mapping.is_empty() && mapping.is_flow_style()) {
        return Ok(mapping);
    }
    let replaced = replace_in_block_parent(file, path, yaml_edit::Mapping::new())?;
    Ok(replaced
        .as_ref()
        .and_then(YamlNode::as_mapping)
        .cloned()
        .unwrap_or(mapping))
}

/// Return the sequence at `path`, ready to get a new item.
///
/// An empty flow sequence `[]` in a block collection is first replaced by an
/// empty block sequence. The new items then go on their own lines.
fn sequence_to_fill(
    file: &YamlFile,
    path: &[PathSegment],
) -> Result<yaml_edit::Sequence, YamlEditError> {
    let Node::Sequence(sequence) = resolve(file, path)? else {
        return Err(YamlEditError::WrongKind {
            depth: path.len(),
            expected: NodeKind::Sequence,
        });
    };
    if !(sequence.is_empty() && sequence.is_flow_style()) {
        return Ok(sequence);
    }
    let replaced = replace_in_block_parent(file, path, yaml_edit::Sequence::new())?;
    Ok(replaced
        .as_ref()
        .and_then(YamlNode::as_sequence)
        .cloned()
        .unwrap_or(sequence))
}

/// Put `value` in place of the node at `path` when the parent of that node
/// is a block collection, and return the new node. Return `None` and change
/// nothing when the node is the document root or its parent is a flow
/// collection.
fn replace_in_block_parent(
    file: &YamlFile,
    path: &[PathSegment],
    value: impl yaml_edit::AsYaml,
) -> Result<Option<YamlNode>, YamlEditError> {
    let Some((last, parent_path)) = path.split_last() else {
        return Ok(None);
    };
    let replaced = match (resolve(file, parent_path)?, last) {
        (Node::Mapping(parent), PathSegment::Key(key)) if !parent.is_flow_style() => {
            parent.set(key.as_str(), value);
            parent.get(key.as_str())
        }
        (Node::Sequence(parent), PathSegment::Index(index)) if !parent.is_flow_style() => {
            parent.set(*index, value);
            parent.get(*index)
        }
        _ => None,
    };
    Ok(replaced)
}

/// Return the root node of `document`, or `None` for an empty document.
fn document_root(document: &yaml_edit::Document) -> Option<Node> {
    if let Some(mapping) = document.as_mapping() {
        Some(Node::Mapping(mapping))
    } else if let Some(sequence) = document.as_sequence() {
        Some(Node::Sequence(sequence))
    } else if let Some(scalar) = document.as_scalar() {
        Some(Node::Scalar(scalar))
    } else if document.as_tagged().is_some() {
        Some(Node::Other)
    } else {
        None
    }
}

/// Return the byte position of the first line that is a document end marker
/// `...`, or `None` when no line is one. Use it only for a text without a
/// root node, where every line is a comment, a directive or a marker.
fn document_end_marker(text: &str) -> Option<usize> {
    let mut position = 0;
    for line in text.split_inclusive('\n') {
        if let Some(rest) = line.strip_prefix("...")
            && (rest.is_empty() || rest.starts_with([' ', '\t', '#', '\r', '\n']))
        {
            return Some(position);
        }
        position += line.len();
    }
    None
}

/// Return true when the sequence item or mapping value `node` defines an
/// anchor. The anchor of a scalar is in the sequence entry or the mapping
/// value next to the scalar, so the check covers that whole parent.
fn defines_anchor(node: &YamlNode) -> bool {
    yaml_edit::AsYaml::as_node(node).is_some_and(|syntax| {
        let entry = syntax
            .parent()
            .filter(|parent| {
                matches!(
                    parent.kind(),
                    yaml_edit::SyntaxKind::SEQUENCE_ENTRY | yaml_edit::SyntaxKind::VALUE
                )
            })
            .unwrap_or_else(|| syntax.clone());
        entry
            .descendants_with_tokens()
            .any(|element| element.kind() == yaml_edit::SyntaxKind::ANCHOR)
    })
}

/// Return `text` as a plain scalar of a block mapping, or in single quotes
/// when the plain form would read as another type.
fn plain_or_quoted(text: &str) -> String {
    if plain::can_be_plain(text, Context::Block) {
        text.to_owned()
    } else {
        format!("'{}'", text.replace('\'', "''"))
    }
}

/// Return the error for a parent at `depth` that cannot hold `segment`.
fn wrong_parent(segment: &PathSegment, depth: usize) -> YamlEditError {
    let expected = match segment {
        PathSegment::Key(_) => NodeKind::Mapping,
        PathSegment::Index(_) => NodeKind::Sequence,
    };
    YamlEditError::WrongKind { depth, expected }
}

/// Return an error when `node` at `depth` is not a scalar.
fn expect_scalar(node: YamlNode, depth: usize) -> Result<(), YamlEditError> {
    if node.is_scalar() {
        Ok(())
    } else {
        Err(YamlEditError::WrongKind {
            depth,
            expected: NodeKind::Scalar,
        })
    }
}

/// Return the context of a scalar in a collection with this flow style.
fn context_of(is_flow_style: bool) -> Context {
    if is_flow_style {
        Context::Flow
    } else {
        Context::Block
    }
}

/// Return the scalar node for the string `text` in `context`.
///
/// A string that passes [`plain::can_be_plain`] stays plain. A multi-line
/// string with a line that starts with a tab gets double quotes, because
/// go-yaml rejects a tab where a block scalar has its indentation. All other
/// strings get quotes. `yaml-edit` picks double quotes or a block scalar
/// where single quotes cannot hold the text, and single quotes otherwise.
fn string_value(text: &str, context: Context) -> yaml_edit::ScalarValue {
    if plain::can_be_plain(text, context) {
        return yaml_edit::ScalarValue::plain(text);
    }
    if text.contains('\n') && text.split('\n').any(|line| line.starts_with('\t')) {
        return yaml_edit::ScalarValue::double_quoted(text);
    }
    let chosen = yaml_edit::ScalarValue::string(text);
    if chosen.style() == yaml_edit::ScalarStyle::Plain {
        yaml_edit::ScalarValue::single_quoted(text)
    } else {
        chosen
    }
}

/// Read the value of `scalar` with the YAML 1.2 core schema rules.
fn scalar_value(scalar: &yaml_edit::Scalar) -> Option<Scalar> {
    if scalar.is_quoted() || scalar.is_block() {
        return Some(Scalar::String(scalar.as_string()));
    }
    if scalar.is_null() {
        return None;
    }
    if let Some(flag) = scalar.as_bool() {
        return Some(Scalar::Bool(flag));
    }
    if let Some(number) = scalar.as_i64() {
        return Some(Scalar::Integer(number));
    }
    Some(Scalar::String(scalar.as_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const REFERENCE: &str = include_str!("../../tests/fixtures/yaml/reference.yaml");
    const QUOTED_KEYS: &str = include_str!("../../tests/fixtures/yaml/quoted-keys.yaml");
    const ANCHORS: &str = include_str!("../../tests/fixtures/yaml/anchors.yaml");
    const UNKNOWN_FIELDS: &str = include_str!("../../tests/fixtures/yaml/unknown-fields.yaml");
    const BLOCK_SCALARS: &str = include_str!("../../tests/fixtures/yaml/block-scalars.yaml");
    const NO_KIND: &str = include_str!("../../tests/fixtures/yaml/no-kind.yaml");

    const FIXTURES: [(&str, &str); 12] = [
        ("reference", REFERENCE),
        (
            "certificates",
            include_str!("../../tests/fixtures/yaml/certificates.yaml"),
        ),
        (
            "extensions",
            include_str!("../../tests/fixtures/yaml/extensions.yaml"),
        ),
        (
            "comments",
            include_str!("../../tests/fixtures/yaml/comments.yaml"),
        ),
        ("unknown-fields", UNKNOWN_FIELDS),
        ("no-kind", NO_KIND),
        ("anchors", ANCHORS),
        ("flow", include_str!("../../tests/fixtures/yaml/flow.yaml")),
        ("block-scalars", BLOCK_SCALARS),
        ("quoted-keys", QUOTED_KEYS),
        (
            "key-order",
            include_str!("../../tests/fixtures/yaml/key-order.yaml"),
        ),
        (
            "document-start",
            include_str!("../../tests/fixtures/yaml/document-start.yaml"),
        ),
    ];

    const MARKER: &str = "MARKER7Q2X";

    fn parse(text: &str) -> YamlDocument {
        YamlDocument::parse(text).expect("fixture parses")
    }

    fn string(text: &str) -> Scalar {
        Scalar::String(text.to_owned())
    }

    fn reference_cluster(index: usize) -> YamlPath {
        YamlPath::root().key("clusters").index(index).key("cluster")
    }

    /// Return the 1-based numbers and texts of lines that differ.
    /// Both texts must have the same number of lines.
    fn changed_lines<'a>(before: &'a str, after: &'a str) -> Vec<(usize, &'a str, &'a str)> {
        assert_eq!(
            before.lines().count(),
            after.lines().count(),
            "line count changed:\n{after}"
        );
        before
            .lines()
            .zip(after.lines())
            .enumerate()
            .filter(|(_, (old, new))| old != new)
            .map(|(index, (old, new))| (index + 1, old, new))
            .collect()
    }

    /// Return `before` with the 1-based line `number` removed.
    fn without_line(before: &str, number: usize) -> String {
        before
            .split_inclusive('\n')
            .enumerate()
            .filter(|(index, _)| index + 1 != number)
            .map(|(_, line)| line)
            .collect()
    }

    // Parse and render.

    #[test]
    fn every_fixture_renders_unchanged() {
        for (name, text) in FIXTURES {
            let document = YamlDocument::parse(text)
                .unwrap_or_else(|error| panic!("fixture {name} does not parse: {error}"));
            assert_eq!(document.render(), text, "fixture {name}");
        }
    }

    #[test]
    fn crlf_line_ends_render_unchanged() {
        for (name, text) in FIXTURES {
            let crlf = text.replace('\n', "\r\n");
            let document = YamlDocument::parse(&crlf)
                .unwrap_or_else(|error| panic!("fixture {name} with CRLF does not parse: {error}"));
            assert_eq!(document.render(), crlf, "fixture {name} with CRLF");
        }
    }

    #[test]
    fn added_lines_keep_crlf_line_ends() {
        let crlf = REFERENCE.replace('\n', "\r\n");
        let mut document = parse(&crlf);
        document
            .set_scalar(
                &reference_cluster(0).key("proxy-url"),
                string("http://proxy.example.invalid:3128"),
            )
            .unwrap();
        let contexts = YamlPath::root().key("contexts");
        let item = contexts.clone().index(3);
        document.push_mapping(&contexts).unwrap();
        document
            .set_scalar(&item.clone().key("name"), string("prod-bob"))
            .unwrap();
        document
            .insert_mapping(&item.clone().key("context"))
            .unwrap();
        document
            .set_scalar(&item.key("context").key("cluster"), string("prod"))
            .unwrap();

        let after = document.render();
        let mut expected = REFERENCE.replace(
            "      certificate-authority-data: RklDVElPTkFMLUNBLURBVEE=\n",
            "      certificate-authority-data: RklDVElPTkFMLUNBLURBVEE=\n      proxy-url: http://proxy.example.invalid:3128\n",
        );
        expected.push_str("  - name: prod-bob\n    context:\n      cluster: prod\n");
        assert_eq!(after, expected.replace('\n', "\r\n"));
    }

    #[test]
    fn empty_input_parses_and_renders_empty() {
        let document = parse("");
        assert_eq!(document.render(), "");
        assert_eq!(document.scalar(&YamlPath::root()), None);
    }

    #[test]
    fn blank_input_renders_unchanged() {
        assert_eq!(parse("\n  \n").render(), "\n  \n");
    }

    #[test]
    fn two_documents_are_rejected() {
        assert_eq!(
            YamlDocument::parse("a: 1\n---\nb: 2\n").unwrap_err(),
            YamlError::MultipleDocuments
        );
        assert_eq!(
            YamlDocument::parse("---\na: 1\n...\n---\nb: 2\n").unwrap_err(),
            YamlError::MultipleDocuments
        );
    }

    #[test]
    fn unterminated_quote_on_line_four_reports_line_four() {
        let text = "apiVersion: v1\nusers:\n  - name: alice\n    token: \"open-quote\n";
        assert_eq!(
            YamlDocument::parse(text).unwrap_err(),
            YamlError::Syntax {
                line: 4,
                column: 12,
                problem: SyntaxProblem::UnterminatedString,
            }
        );
    }

    #[test]
    fn column_counts_characters_not_bytes() {
        // "größe: " is 7 characters and 9 bytes.
        let text = "name: x\ngröße: \"open\n";
        assert_eq!(
            YamlDocument::parse(text).unwrap_err(),
            YamlError::Syntax {
                line: 2,
                column: 8,
                problem: SyntaxProblem::UnterminatedString,
            }
        );
    }

    #[test]
    fn syntax_error_message_has_position_and_fixed_text() {
        let error = YamlDocument::parse("a: [1, 2\n").unwrap_err();
        assert_eq!(
            error.to_string(),
            "line 2, column 1: flow sequence has no closing ']'"
        );
    }

    // Diagnostics hold no document text.

    #[test]
    fn syntax_errors_never_quote_the_document() {
        let deep = format!("{MARKER}: {}{}\n", "[".repeat(300), "]".repeat(300));
        let cases = [
            (
                format!("token: \"{MARKER}\n"),
                SyntaxProblem::UnterminatedString,
            ),
            (
                format!("token: '{MARKER}\n"),
                SyntaxProblem::UnterminatedString,
            ),
            (
                format!("args: [{MARKER}, b\n"),
                SyntaxProblem::UnclosedFlowSequence,
            ),
            (
                format!("user: {{token: {MARKER}\n"),
                SyntaxProblem::UnclosedFlowMapping,
            ),
            (
                format!("args: [a, }}{MARKER}]\n"),
                SyntaxProblem::UnexpectedToken,
            ),
            (
                format!("a: 1\n{MARKER}\n"),
                SyntaxProblem::ContentAfterDocument,
            ),
            (
                format!("a: 1\n... {MARKER}\n"),
                SyntaxProblem::ContentAfterDocumentEnd,
            ),
            (deep, SyntaxProblem::NestedTooDeeply),
        ];
        for (text, expected) in cases {
            let error = YamlDocument::parse(&text).unwrap_err();
            let YamlError::Syntax { problem, .. } = error else {
                panic!("expected a syntax error, got {error:?}");
            };
            assert_eq!(problem, expected);
            let shown = format!("{error} {error:?}");
            assert!(!shown.contains(MARKER), "error quotes the input: {shown}");
        }
    }

    #[test]
    fn debug_of_document_shows_only_the_length() {
        let text = format!("token: fictional-{MARKER}\n");
        let output = format!("{:?}", parse(&text));
        assert!(!output.contains(MARKER), "{output}");
        assert_eq!(output, format!("YamlDocument {{ len: {} }}", text.len()));
    }

    // Scalar reads.

    #[test]
    fn reads_existing_and_missing_scalars() {
        let document = parse(REFERENCE);
        assert_eq!(
            document.scalar(&YamlPath::root().key("current-context")),
            Some(string("dev-alice"))
        );
        assert_eq!(document.scalar(&YamlPath::root().key("no-such-key")), None);
    }

    #[test]
    fn reads_through_sequence_index() {
        let path = YamlPath::root()
            .key("users")
            .index(1)
            .key("user")
            .key("exec")
            .key("apiVersion");
        assert_eq!(
            parse(REFERENCE).scalar(&path),
            Some(string("client.authentication.k8s.io/v1"))
        );
    }

    #[test]
    fn reads_keys_with_dots_colons_and_spaces() {
        let document = parse(QUOTED_KEYS);
        let aliases = YamlPath::root().key("x-cluster-aliases");
        assert_eq!(
            document.scalar(&aliases.clone().key("arn:aws:eks:example")),
            Some(string("prod"))
        );
        assert_eq!(
            document.scalar(&aliases.clone().key("plain.key.with.dots")),
            Some(string("staging"))
        );
        assert_eq!(
            document.scalar(&aliases.key("key with spaces")),
            Some(string("qa"))
        );
        assert_eq!(
            document.scalar(&YamlPath::root().key("apiVersion")),
            Some(string("v1"))
        );
    }

    #[test]
    fn reads_quoted_and_block_scalars_as_strings() {
        let document = parse(QUOTED_KEYS);
        let user = YamlPath::root().key("users").index(0).key("user");
        assert_eq!(
            document.scalar(&user.clone().key("token")),
            Some(string("fictional-token-with-'quotes'"))
        );
        assert_eq!(
            document.scalar(&user.key("username")),
            Some(string("line\twith\ttabs"))
        );
        assert_eq!(
            document.scalar(&YamlPath::root().key("current-context")),
            Some(string(""))
        );

        let script = YamlPath::root()
            .key("users")
            .index(0)
            .key("user")
            .key("exec")
            .key("args")
            .index(1);
        assert_eq!(
            parse(BLOCK_SCALARS).scalar(&script),
            Some(string(
                "echo \"fictional script line one\"\necho \"fictional script line two\"\n"
            ))
        );
    }

    #[test]
    fn reads_booleans_and_integers_with_their_type() {
        let document = parse(REFERENCE);
        let exec = YamlPath::root()
            .key("users")
            .index(1)
            .key("user")
            .key("exec");
        assert_eq!(
            document.scalar(&exec.key("provideClusterInfo")),
            Some(Scalar::Bool(true))
        );
        let flag = YamlPath::root()
            .key("contexts")
            .index(0)
            .key("context")
            .key("x-context-flag");
        assert_eq!(
            parse(UNKNOWN_FIELDS).scalar(&flag),
            Some(Scalar::Integer(1))
        );
    }

    #[test]
    fn null_mapping_and_alias_give_no_scalar() {
        let document = parse("a:\nb: ~\nc: {d: 1}\n");
        assert_eq!(document.scalar(&YamlPath::root().key("a")), None);
        assert_eq!(document.scalar(&YamlPath::root().key("b")), None);
        assert_eq!(document.scalar(&YamlPath::root().key("c")), None);

        let anchors = parse(ANCHORS);
        let copy = YamlPath::root().key("clusters").index(1).key("cluster");
        assert_eq!(anchors.scalar(&copy), None);
        assert_eq!(anchors.scalar(&copy.key("server")), None);
    }

    // Scalar edits.

    #[test]
    fn set_server_changes_only_its_line_and_keeps_the_comment() {
        let mut document = parse(REFERENCE);
        document
            .set_scalar(
                &reference_cluster(0).key("server"),
                string("https://new.example.invalid:6443"),
            )
            .unwrap();
        let after = document.render();
        assert_eq!(
            changed_lines(REFERENCE, &after),
            [(
                10,
                "      server: https://dev.example.invalid:6443 # API server",
                "      server: https://new.example.invalid:6443 # API server"
            )]
        );
    }

    #[test]
    fn set_missing_key_adds_one_entry() {
        let mut document = parse(REFERENCE);
        document
            .set_scalar(
                &reference_cluster(0).key("proxy-url"),
                string("http://proxy.example.invalid:3128"),
            )
            .unwrap();
        let after = document.render();
        let added = "      proxy-url: http://proxy.example.invalid:3128\n";
        assert_eq!(without_line(&after, 12), REFERENCE);
        assert_eq!(after.split_inclusive('\n').nth(11), Some(added));
    }

    #[test]
    fn strings_that_look_like_other_types_read_back_as_strings() {
        let path = YamlPath::root().key("current-context");
        for text in [
            "123",
            "true",
            "null",
            "a: b # c",
            "",
            "~",
            "1.5",
            "0x1F",
            "-1",
            "False",
            "*alias",
            "&anchor",
            "!tag",
            "- item",
            "[a]",
            "{a: 1}",
            "'single'",
            "\"double\"",
            " padded ",
            "@at",
            "`tick",
            "%percent",
            "#hash",
            "key:",
            "größe 日本",
            "x #y",
            "x: y",
            "trailing ",
            "\tleading tab",
            "? x",
            ": x",
            "|x",
            ">x",
            "]x",
            "}x",
            ",x",
            "---",
            "...",
            "'x",
            "\"x",
            "it's",
        ] {
            let mut document = parse(REFERENCE);
            document.set_scalar(&path, string(text)).unwrap();
            let reparsed = parse(&document.render());
            assert_eq!(
                reparsed.scalar(&path),
                Some(string(text)),
                "value {text:?} gives:\n{}",
                document.render()
            );
        }
    }

    #[test]
    fn strings_that_yaml_1_1_or_1_2_reads_as_other_types_get_quotes() {
        let namespace = YamlPath::root()
            .key("contexts")
            .index(0)
            .key("context")
            .key("namespace");
        for text in plain::NON_STRING_SAMPLES {
            let mut document = parse(REFERENCE);
            document.set_scalar(&namespace, string(text)).unwrap();
            let after = document.render();
            assert_eq!(
                after.lines().nth(37),
                Some(format!("      namespace: '{text}'").as_str()),
                "value {text:?}"
            );
            assert_eq!(
                parse(&after).scalar(&namespace),
                Some(string(text)),
                "value {text:?}"
            );
        }
    }

    #[test]
    fn ordinary_strings_stay_plain_in_block_context() {
        let namespace = YamlPath::root()
            .key("contexts")
            .index(0)
            .key("context")
            .key("namespace");
        for text in [
            "prod-eu-1",
            "client.authentication.k8s.io/v1beta1",
            "https://api.example.invalid:6443/path?x=1",
            "arn:aws:eks:eu-west-1:123456789012:cluster/demo",
            "/home/u/.kube/ca.crt",
        ] {
            let mut document = parse(REFERENCE);
            document.set_scalar(&namespace, string(text)).unwrap();
            assert_eq!(
                document.render().lines().nth(37),
                Some(format!("      namespace: {text}").as_str())
            );
        }
    }

    #[test]
    fn strings_with_question_mark_or_colon_get_quotes_in_flow_context() {
        let user = YamlPath::root()
            .key("contexts")
            .index(0)
            .key("context")
            .key("user");
        let url = "https://oidc.example.invalid/auth?client=kube";
        let mut document = parse(ANCHORS);
        document.set_scalar(&user, string(url)).unwrap();
        let after = document.render();
        assert_eq!(
            after.lines().nth(22),
            Some(format!("    context: {{cluster: prod, user: '{url}'}}").as_str())
        );
        assert_eq!(parse(&after).scalar(&user), Some(string(url)));

        let mut document = parse("args: [x, y]\n");
        let item = YamlPath::root().key("args").index(1);
        document.set_scalar(&item, string("a?b")).unwrap();
        assert_eq!(document.render(), "args: [x, 'a?b']\n");
        document.set_scalar(&item, string("a:b")).unwrap();
        assert_eq!(document.render(), "args: [x, 'a:b']\n");
        document.set_scalar(&item, string("prod-eu-1")).unwrap();
        assert_eq!(document.render(), "args: [x, prod-eu-1]\n");
    }

    #[test]
    fn multi_line_strings_with_a_tab_led_line_get_double_quotes() {
        let cases = [
            (
                "\tset -e\n\techo fictional",
                "\"\\tset -e\\n\\techo fictional\"",
            ),
            ("\n\tx", "\"\\n\\tx\""),
            ("first\n\tsecond", "\"first\\n\\tsecond\""),
        ];
        let positions = [
            ("k: x\n", YamlPath::root().key("k"), "k: "),
            ("k:\n- x\n", YamlPath::root().key("k").index(0), "k:\n- "),
        ];
        for (text, quoted) in cases {
            for (base, path, prefix) in &positions {
                let mut document = parse(base);
                document.set_scalar(path, string(text)).unwrap();
                let after = document.render();
                assert_eq!(after, format!("{prefix}{quoted}\n"), "value {text:?}");
                assert_eq!(parse(&after).scalar(path), Some(string(text)));
            }
        }
    }

    #[test]
    fn multi_line_strings_without_a_tab_led_line_keep_the_literal_block() {
        let mut document = parse("k: x\n");
        let path = YamlPath::root().key("k");
        document
            .set_scalar(&path, string("set -e\n  echo fictional"))
            .unwrap();
        let after = document.render();
        assert_eq!(after, "k: |-\n  set -e\n    echo fictional\n");
        assert_eq!(
            parse(&after).scalar(&path),
            Some(string("set -e\n  echo fictional"))
        );
    }

    #[test]
    fn boolean_and_integer_read_back_with_their_type() {
        let mut document = parse(REFERENCE);
        let insecure = reference_cluster(0).key("insecure-skip-tls-verify");
        let retries = reference_cluster(0).key("x-retries");
        document.set_scalar(&insecure, Scalar::Bool(true)).unwrap();
        document.set_scalar(&retries, Scalar::Integer(3)).unwrap();
        let reparsed = parse(&document.render());
        assert_eq!(reparsed.scalar(&insecure), Some(Scalar::Bool(true)));
        assert_eq!(reparsed.scalar(&retries), Some(Scalar::Integer(3)));
    }

    #[test]
    fn set_sequence_item_changes_only_its_line() {
        let mut document = parse(REFERENCE);
        let secret = YamlPath::root()
            .key("users")
            .index(1)
            .key("user")
            .key("exec")
            .key("args")
            .index(1);
        document
            .set_scalar(&secret, string("other-fictional-secret"))
            .unwrap();
        assert_eq!(
            changed_lines(REFERENCE, &document.render()),
            [(
                27,
                "          - fictional-client-secret",
                "          - other-fictional-secret"
            )]
        );
    }

    #[test]
    fn set_in_flow_mapping_keeps_flow_style() {
        let mut document = parse(ANCHORS);
        let user = YamlPath::root()
            .key("contexts")
            .index(0)
            .key("context")
            .key("user");
        document.set_scalar(&user, string("bob")).unwrap();
        assert_eq!(
            changed_lines(ANCHORS, &document.render()),
            [(
                23,
                "    context: {cluster: prod, user: alice}",
                "    context: {cluster: prod, user: bob}"
            )]
        );
    }

    #[test]
    fn set_replaces_a_null_value() {
        let mut document = parse("a:\nb: 1\n");
        document
            .set_scalar(&YamlPath::root().key("a"), string("x"))
            .unwrap();
        assert_eq!(document.render(), "a: x\nb: 1\n");
    }

    // Remove and append.

    #[test]
    fn remove_key_removes_only_its_line() {
        let mut document = parse(REFERENCE);
        document
            .remove(&YamlPath::root().key("current-context"))
            .unwrap();
        assert_eq!(document.render(), without_line(REFERENCE, 5));
    }

    #[test]
    fn remove_first_cluster_removes_its_lines() {
        let mut document = parse(REFERENCE);
        document
            .remove(&YamlPath::root().key("clusters").index(0))
            .unwrap();
        let after = document.render();
        let mut expected = REFERENCE.to_owned();
        for line in [11, 10, 9, 8] {
            expected = without_line(&expected, line);
        }
        assert_eq!(after, expected);
        let reparsed = parse(&after);
        assert_eq!(
            reparsed.scalar(&YamlPath::root().key("clusters").index(0).key("name")),
            Some(string("prod"))
        );
        assert_eq!(
            reparsed.scalar(&YamlPath::root().key("clusters").index(1)),
            None
        );
    }

    #[test]
    fn new_context_is_appended_last_and_earlier_lines_stay() {
        let mut document = parse(REFERENCE);
        let contexts = YamlPath::root().key("contexts");
        let item = contexts.clone().index(3);
        document.push_mapping(&contexts).unwrap();
        document
            .set_scalar(&item.clone().key("name"), string("prod-bob"))
            .unwrap();
        document
            .insert_mapping(&item.clone().key("context"))
            .unwrap();
        document
            .set_scalar(&item.clone().key("context").key("cluster"), string("prod"))
            .unwrap();
        let after = document.render();
        assert_eq!(
            after,
            format!("{REFERENCE}  - name: prod-bob\n    context:\n      cluster: prod\n")
        );
        let reparsed = parse(&after);
        assert_eq!(
            reparsed.scalar(&item.key("context").key("cluster")),
            Some(string("prod"))
        );
    }

    #[test]
    fn new_mapping_renders_as_empty_flow_mapping_until_filled() {
        let mut document = parse("contexts:\n  - name: a\nother: 1\n");
        document
            .push_mapping(&YamlPath::root().key("contexts"))
            .unwrap();
        assert_eq!(
            document.render(),
            "contexts:\n  - name: a\n  - {}\nother: 1\n"
        );
    }

    #[test]
    fn empty_flow_mapping_in_block_parent_becomes_block() {
        let mut document = parse(REFERENCE);
        let colors = YamlPath::root().key("preferences").key("colors");
        document.set_scalar(&colors, Scalar::Bool(true)).unwrap();
        assert_eq!(
            document.render(),
            REFERENCE.replace("preferences: {}\n", "preferences:\n  colors: true\n")
        );
    }

    #[test]
    fn empty_flow_sequence_in_block_parent_becomes_block() {
        let mut document = parse("kind: Config\ncontexts: [] # none yet\nusers: []\n");
        let contexts = YamlPath::root().key("contexts");
        document.push_mapping(&contexts).unwrap();
        document
            .set_scalar(&contexts.index(0).key("name"), string("dev"))
            .unwrap();
        assert_eq!(
            document.render(),
            "kind: Config\ncontexts: # none yet\n  - name: dev\nusers: []\n"
        );
    }

    #[test]
    fn empty_flow_mapping_in_flow_parent_stays_flow() {
        let mut document = parse("a: {b: {}}\n");
        document
            .set_scalar(&YamlPath::root().key("a").key("b").key("c"), string("d"))
            .unwrap();
        assert_eq!(document.render(), "a: {b: {c: d}}\n");
    }

    #[test]
    fn insert_sequence_adds_an_empty_flow_sequence_at_the_end() {
        let mut document = parse("a: 1\n");
        document
            .insert_sequence(&YamlPath::root().key("users"))
            .unwrap();
        assert_eq!(document.render(), "a: 1\nusers: []\n");
    }

    #[test]
    fn insert_sequence_replaces_null_in_place_and_keeps_the_comment() {
        let text = "users: null\ncontexts: ~ # none\nkind: Config\n";
        let mut document = parse(text);
        document
            .insert_sequence(&YamlPath::root().key("contexts"))
            .unwrap();
        assert_eq!(
            document.render(),
            "users: null\ncontexts: [] # none\nkind: Config\n"
        );
    }

    #[test]
    fn insert_mapping_replaces_an_empty_value_in_place() {
        let mut document = parse("a:\nb: 1\n");
        document.insert_mapping(&YamlPath::root().key("a")).unwrap();
        assert_eq!(document.render(), "a: {}\nb: 1\n");
    }

    #[test]
    fn null_list_gets_its_first_entry_as_a_block_item() {
        let mut document = parse("users: null\nkind: Config\n");
        let users = YamlPath::root().key("users");
        document.insert_sequence(&users).unwrap();
        document.push_mapping(&users).unwrap();
        document
            .set_scalar(&users.index(0).key("name"), string("u"))
            .unwrap();
        assert_eq!(document.render(), "users:\n  - name: u\nkind: Config\n");
    }

    #[test]
    fn insert_over_a_value_other_than_null_fails_and_changes_nothing() {
        for text in [
            "users: [a]\n",
            "users: 'null'\n",
            "users: x\n",
            "users: {}\n",
        ] {
            let mut document = parse(text);
            let users = YamlPath::root().key("users");
            assert_eq!(
                document.insert_sequence(&users),
                Err(YamlEditError::KeyExists { depth: 1 }),
                "{text:?}"
            );
            assert_eq!(
                document.insert_mapping(&users),
                Err(YamlEditError::KeyExists { depth: 1 }),
                "{text:?}"
            );
            assert_eq!(document.render(), text);
        }
        let mut document = parse(REFERENCE);
        assert_eq!(
            document.insert_mapping(&reference_cluster(0)),
            Err(YamlEditError::KeyExists { depth: 3 })
        );
        assert_eq!(document.render(), REFERENCE);
    }

    #[test]
    fn push_copy_appends_the_item_text_with_its_comments() {
        let item = "- name: dev # main\n  cluster:\n    # the API\n    server: https://a.example.invalid\n";
        let text = format!("clusters:\n{item}other: 1\n");
        let mut document = parse(&text);
        document
            .push_copy(&YamlPath::root().key("clusters").index(0))
            .unwrap();
        assert_eq!(
            document.render(),
            format!("clusters:\n{item}{item}other: 1\n")
        );
    }

    #[test]
    fn push_copy_takes_the_indentation_of_the_sequence() {
        let mut document =
            parse("clusters:\n  - name: dev\n    cluster: {server: x}\n  - name: b\n");
        document
            .push_copy(&YamlPath::root().key("clusters").index(0))
            .unwrap();
        assert_eq!(
            document.render(),
            "clusters:\n  - name: dev\n    cluster: {server: x}\n  - name: b\n  - name: dev\n    cluster: {server: x}\n"
        );
    }

    #[test]
    fn push_copy_of_an_item_with_an_anchor_fails_and_changes_nothing() {
        let text = "clusters:\n- name: dev\n  cluster: &base\n    server: x\n";
        let mut document = parse(text);
        assert_eq!(
            document.push_copy(&YamlPath::root().key("clusters").index(0)),
            Err(YamlEditError::HasAnchor { depth: 2 })
        );
        assert_eq!(document.render(), text);
    }

    #[test]
    fn push_copy_of_a_missing_item_or_a_key_fails() {
        let text = "clusters:\n- name: dev\n";
        let mut document = parse(text);
        assert_eq!(
            document.push_copy(&YamlPath::root().key("clusters").index(1)),
            Err(YamlEditError::NotFound { depth: 2 })
        );
        assert_eq!(
            document.push_copy(&YamlPath::root().key("clusters")),
            Err(YamlEditError::WrongKind {
                depth: 0,
                expected: NodeKind::Mapping
            })
        );
        assert_eq!(document.render(), text);
    }

    #[test]
    fn insert_scalar_puts_the_item_at_its_index_with_quotes_where_needed() {
        let text = "args:\n- a # first\n- b\nx: 1\n";
        let args = YamlPath::root().key("args");
        for (index, value, expected) in [
            (0, "--new", "args:\n- '--new'\n- a # first\n- b\nx: 1\n"),
            (1, "yes", "args:\n- a # first\n- 'yes'\n- b\nx: 1\n"),
            (2, "c", "args:\n- a # first\n- b\n- c\nx: 1\n"),
        ] {
            let mut document = parse(text);
            document
                .insert_scalar(&args.clone().index(index), string(value))
                .unwrap();
            assert_eq!(document.render(), expected, "{index}");
        }
    }

    #[test]
    fn insert_scalar_into_flow_and_empty_sequences() {
        let mut document = parse("args: [a, b]\nx: 1\n");
        document
            .insert_scalar(&YamlPath::root().key("args").index(1), string("a:b"))
            .unwrap();
        assert_eq!(document.render(), "args: [a, 'a:b', b]\nx: 1\n");

        let mut document = parse("args: []\nx: 1\n");
        document
            .insert_scalar(&YamlPath::root().key("args").index(0), string("a"))
            .unwrap();
        assert_eq!(document.render(), "args:\n  - a\nx: 1\n");
    }

    #[test]
    fn insert_mapping_item_puts_an_empty_mapping_at_its_index() {
        let mut document = parse("env:\n- name: A\n  value: x\nx: 1\n");
        document
            .insert_mapping_item(&YamlPath::root().key("env").index(0))
            .unwrap();
        assert_eq!(
            document.render(),
            "env:\n- {}\n- name: A\n  value: x\nx: 1\n"
        );
    }

    #[test]
    fn insert_past_the_end_or_by_key_fails_and_changes_nothing() {
        let text = "args:\n- a\n";
        let mut document = parse(text);
        let args = YamlPath::root().key("args");
        assert_eq!(
            document.insert_scalar(&args.clone().index(2), string("b")),
            Err(YamlEditError::NotFound { depth: 2 })
        );
        assert_eq!(
            document.insert_mapping_item(&args.clone().key("k")),
            Err(YamlEditError::WrongKind {
                depth: 1,
                expected: NodeKind::Sequence
            })
        );
        assert_eq!(document.render(), text);
    }

    #[test]
    fn move_item_moves_the_entry_text_with_its_inline_comment() {
        let text = "args:\n  - a\n  - b # second\n  # above c\n  - c\nx: 1\n";
        let args = YamlPath::root().key("args");
        for (from, to, expected) in [
            (
                1,
                0,
                "args:\n  - b # second\n  - a\n  # above c\n  - c\nx: 1\n",
            ),
            (
                0,
                2,
                "args:\n  - b # second\n  - c\n  # above c\n  - a\nx: 1\n",
            ),
            (
                2,
                1,
                "args:\n  - a\n  - c\n  # above c\n  - b # second\nx: 1\n",
            ),
            (1, 1, text),
        ] {
            let mut document = parse(text);
            document.move_item(&args.clone().index(from), to).unwrap();
            assert_eq!(document.render(), expected, "{from} to {to}");
        }
    }

    #[test]
    fn move_item_moves_mapping_items_and_keeps_line_breaks() {
        let mut document = parse("env:\n- name: A # a\n  value: x\n- name: B\n  value: y");
        document
            .move_item(&YamlPath::root().key("env").index(1), 0)
            .unwrap();
        assert_eq!(
            document.render(),
            "env:\n- name: B\n  value: y\n- name: A # a\n  value: x"
        );

        let mut document = parse("args:\r\n- a\r\n- b\r\n");
        document
            .move_item(&YamlPath::root().key("args").index(1), 0)
            .unwrap();
        assert_eq!(document.render(), "args:\r\n- b\r\n- a\r\n");
    }

    #[test]
    fn move_item_in_a_flow_sequence() {
        let mut document = parse("args: [a, b, c]\n");
        document
            .move_item(&YamlPath::root().key("args").index(2), 0)
            .unwrap();
        assert_eq!(document.render(), "args: [c, a, b]\n");
    }

    #[test]
    fn move_item_out_of_range_or_with_an_anchor_fails_and_changes_nothing() {
        let text = "args:\n- &a x\n- b\nother: *a\n";
        let mut document = parse(text);
        let args = YamlPath::root().key("args");
        assert_eq!(
            document.move_item(&args.clone().index(1), 2),
            Err(YamlEditError::NotFound { depth: 2 })
        );
        assert_eq!(
            document.move_item(&args.clone().index(5), 0),
            Err(YamlEditError::NotFound { depth: 2 })
        );
        assert_eq!(
            document.move_item(&args.clone().index(0), 1),
            Err(YamlEditError::HasAnchor { depth: 2 })
        );
        assert_eq!(document.render(), text);
    }

    #[test]
    fn fill_empty_root_writes_a_block_mapping_and_keeps_comments() {
        let entries = [
            ("apiVersion", RootValue::Text("v1")),
            ("kind", RootValue::Text("Config")),
        ];
        let mapping = "apiVersion: v1\nkind: Config";
        for (text, expected) in [
            ("", format!("{mapping}\n")),
            ("# only\n", format!("# only\n{mapping}\n")),
            ("# only", format!("# only\n{mapping}\n")),
            ("---\n", format!("---\n{mapping}\n")),
            ("--- # c\n", format!("--- # c\n{mapping}\n")),
            ("# a\n---\n# b\n", format!("# a\n---\n# b\n{mapping}\n")),
            ("null\n", format!("{mapping}\n")),
            ("~", format!("{mapping}\n")),
            ("--- null\n", format!("---\n{mapping}\n")),
        ] {
            let mut document = parse(text);
            assert_eq!(document.fill_empty_root(&entries), Ok(true), "{text:?}");
            assert_eq!(document.render(), expected, "{text:?}");
        }
    }

    #[test]
    fn fill_empty_root_quotes_values_that_look_like_other_types() {
        let mut document = parse("");
        document
            .fill_empty_root(&[
                ("a", RootValue::Text("yes")),
                ("b", RootValue::Text("it's")),
            ])
            .unwrap();
        assert_eq!(document.render(), "a: 'yes'\nb: 'it''s'\n");
    }

    #[test]
    fn fill_empty_root_with_an_empty_mapping_gives_a_block_mapping_after_edits() {
        let general = YamlPath::root().key("general");
        for (text, kept) in [
            ("", ""),
            ("# settings\n", "# settings\n"),
            ("# settings", "# settings\n"),
            ("---\n", "---\n"),
            ("null\n", ""),
        ] {
            let mut document = parse(text);
            assert_eq!(
                document.fill_empty_root(&[("general", RootValue::EmptyMapping)]),
                Ok(true),
                "{text:?}"
            );
            assert_eq!(document.render(), format!("{kept}general: {{}}\n"));
            document
                .set_scalar(
                    &general.clone().key("language"),
                    Scalar::String("en".to_owned()),
                )
                .unwrap();
            document
                .insert_mapping(&YamlPath::root().key("files"))
                .unwrap();
            document
                .set_scalar(
                    &YamlPath::root().key("files").key("max_depth"),
                    Scalar::Integer(2),
                )
                .unwrap();
            assert_eq!(
                document.render(),
                format!("{kept}general:\n  language: en\nfiles:\n  max_depth: 2\n"),
                "{text:?}"
            );
            assert_eq!(document.node_kind(&general), Some(NodeKind::Mapping));
        }
    }

    #[test]
    fn fill_empty_root_puts_the_mapping_before_a_document_end_marker() {
        for (text, before, after) in [
            ("---\n...\n", "---\n", "...\n"),
            ("--- # settings\n...\n", "--- # settings\n", "...\n"),
            (
                "# a\n---\n... # end\n# b\n",
                "# a\n---\n",
                "... # end\n# b\n",
            ),
            ("...\n", "", "...\n"),
        ] {
            let mut document = parse(text);
            document
                .fill_empty_root(&[("general", RootValue::EmptyMapping)])
                .unwrap();
            document
                .set_scalar(
                    &YamlPath::root().key("general").key("language"),
                    string("en"),
                )
                .unwrap();
            assert_eq!(
                document.render(),
                format!("{before}general:\n  language: en\n{after}"),
                "{text:?}"
            );
        }
    }

    #[test]
    fn alias_tag_and_anchor_checks_name_the_node_at_the_path() {
        let document = parse(
            "g:\n  a: &m x\n  b: *m\n  c: !!str y\n  d: z\n  l:\n  - p\n  - &n q\n  n:\n    deep: &k v\n",
        );
        let g = YamlPath::root().key("g");
        assert!(document.has_anchor(&g.clone().key("a")));
        assert!(!document.is_alias_or_tagged(&g.clone().key("a")));
        assert!(document.is_alias_or_tagged(&g.clone().key("b")));
        assert!(!document.has_anchor(&g.clone().key("b")));
        assert!(document.is_alias_or_tagged(&g.clone().key("c")));
        assert!(!document.has_anchor(&g.clone().key("d")));
        assert!(!document.is_alias_or_tagged(&g.clone().key("d")));
        assert!(document.has_anchor(&g.clone().key("l")));
        assert!(!document.has_anchor(&g.clone().key("l").index(0)));
        assert!(document.has_anchor(&g.clone().key("l").index(1)));
        assert!(document.has_anchor(&g.clone().key("n")));
        assert!(document.has_anchor(&g));
        assert!(!document.has_anchor(&YamlPath::root()));
        assert!(!document.has_anchor(&g.clone().key("missing")));
        assert!(!document.is_alias_or_tagged(&g.clone().key("missing")));
    }

    #[test]
    fn referenced_anchor_counts_only_an_anchor_on_the_node_itself() {
        let document = parse(
            "files: &f\n  max_depth: 2\n  ignore: &i [a]\ntui:\n  scan: *f\nother: &o {a: 1}\nlist:\n- &e x\n- *e\n",
        );
        assert!(document.has_referenced_anchor(&YamlPath::root().key("files")));
        assert!(!document.has_referenced_anchor(&YamlPath::root().key("tui")));
        assert!(
            !document.has_referenced_anchor(&YamlPath::root().key("files").key("ignore")),
            "the anchor has no alias"
        );
        assert!(!document.has_referenced_anchor(&YamlPath::root().key("other")));
        assert!(document.has_referenced_anchor(&YamlPath::root().key("list").index(0)));
        assert!(!document.has_referenced_anchor(&YamlPath::root().key("list")));
        assert!(!document.has_referenced_anchor(&YamlPath::root()));
        assert!(!document.has_referenced_anchor(&YamlPath::root().key("missing")));
    }

    #[test]
    fn replace_with_null_keeps_the_key_position_and_its_comment() {
        for (text, path, expected) in [
            (
                "a: 1\nfiles:\n  max_depth: !!int 3 # keep me\n  read_only: true\n",
                YamlPath::root().key("files").key("max_depth"),
                "a: 1\nfiles:\n  max_depth: null # keep me\n  read_only: true\n",
            ),
            (
                "b: &b en\ngeneral:\n  language: *b # keep me\n  other: 1\n",
                YamlPath::root().key("general").key("language"),
                "b: &b en\ngeneral:\n  language: null # keep me\n  other: 1\n",
            ),
            (
                "b: &b en\ngeneral: {language: *b, other: 1} # keep me\n",
                YamlPath::root().key("general").key("language"),
                "b: &b en\ngeneral: {language: null, other: 1} # keep me\n",
            ),
            (
                "l:\n- !!str a\n- b\n",
                YamlPath::root().key("l").index(0),
                "l:\n- null\n- b\n",
            ),
        ] {
            let mut document = parse(text);
            assert_eq!(document.replace_with_null(&path), Ok(true), "{text:?}");
            assert_eq!(document.render(), expected);
        }
    }

    #[test]
    fn replace_with_null_removes_a_tagged_block_collection_and_keeps_the_next_keys() {
        for (text, path, expected) in [
            (
                "files:\n  ignore: !!seq\n    - a\n  my_note: keep # n\ntui: 1\n",
                YamlPath::root().key("files").key("ignore"),
                "files:\n  ignore: null\n  my_note: keep # n\ntui: 1\n",
            ),
            (
                "files:\n  ignore: !!seq\n    - a\n    - b # last\n  max_depth: 2 # m\n",
                YamlPath::root().key("files").key("ignore"),
                "files:\n  ignore: null # last\n  max_depth: 2 # m\n",
            ),
            (
                "general:\n  language: !!map\n    x: 1\n  other: 2\n",
                YamlPath::root().key("general").key("language"),
                "general:\n  language: null\n  other: 2\n",
            ),
            (
                "l:\n- !!map\n  x: 1\n- b\n",
                YamlPath::root().key("l").index(0),
                "l:\n- null\n- b\n",
            ),
        ] {
            let mut document = parse(text);
            assert_eq!(document.replace_with_null(&path), Ok(true), "{text:?}");
            assert_eq!(document.render(), expected, "{text:?}");
            assert!(crate::model::untyped::read_value(&document.render()).is_ok());
        }
    }

    #[test]
    fn replacement_that_swallows_the_next_entry_is_refused() {
        let text = "files:\n  ignore: !!seq\n    - a\n  my_note: keep # n\ntui: 1\n";
        let mut document = parse(text);
        let path = YamlPath::root().key("files").key("ignore");
        // The syntax range of the block list ends after the indent of the
        // next entry, so `null` would join the next line.
        let node = child_node(&document.parsed.tree(), &path).unwrap();
        let range = yaml_edit::AsYaml::as_node(&node).unwrap().text_range();

        let result =
            document.replace_range_with_null(&path, (range.start().into(), range.end().into()));

        assert_eq!(result, Err(YamlEditError::InvalidResult));
        assert_eq!(document.render(), text);
    }

    #[test]
    fn replace_with_null_leaves_other_nodes_and_refuses_missing_ones() {
        let text = "a: 1\nb: {c: 2}\n";
        let mut document = parse(text);
        assert_eq!(
            document.replace_with_null(&YamlPath::root().key("a")),
            Ok(false)
        );
        assert_eq!(
            document.replace_with_null(&YamlPath::root().key("b")),
            Ok(false)
        );
        assert_eq!(
            document.replace_with_null(&YamlPath::root().key("x")),
            Err(YamlEditError::NotFound { depth: 1 })
        );
        assert_eq!(
            document.replace_with_null(&YamlPath::root()),
            Err(YamlEditError::EmptyPath)
        );
        assert_eq!(document.render(), text);
    }

    #[test]
    fn fill_empty_root_mixes_text_and_empty_mapping_entries() {
        let mut document = parse("");
        document
            .fill_empty_root(&[("a", RootValue::Text("no")), ("b", RootValue::EmptyMapping)])
            .unwrap();
        assert_eq!(document.render(), "a: 'no'\nb: {}\n");
    }

    #[test]
    fn fill_empty_root_keeps_a_mapping_and_refuses_other_roots() {
        let mut document = parse("kind: Config\n");
        assert_eq!(
            document.fill_empty_root(&[("a", RootValue::Text("b"))]),
            Ok(false)
        );
        assert_eq!(document.render(), "kind: Config\n");
        for text in ["- a\n", "text\n", "'null'\n"] {
            let mut document = parse(text);
            assert_eq!(
                document.fill_empty_root(&[("a", RootValue::Text("b"))]),
                Err(YamlEditError::WrongKind {
                    depth: 0,
                    expected: NodeKind::Mapping
                }),
                "{text:?}"
            );
            assert_eq!(document.render(), text);
        }
    }

    #[test]
    fn batch_applies_every_edit_or_none() {
        let text = "a: 1 # one\nb: 2\nlist:\n- x\n";
        let mut document = parse(text);
        document
            .batch(|batch| {
                batch.set_scalar(&YamlPath::root().key("a"), string("first"))?;
                batch.set_scalar(&YamlPath::root().key("list").index(0), string("yes"))
            })
            .unwrap();
        assert_eq!(document.render(), "a: first # one\nb: 2\nlist:\n- 'yes'\n");

        let mut document = parse(text);
        let result = document.batch(|batch| {
            batch.set_scalar(&YamlPath::root().key("a"), string("first"))?;
            batch.set_scalar(&YamlPath::root().key("list").index(5), string("y"))
        });
        assert_eq!(result, Err(YamlEditError::NotFound { depth: 2 }));
        assert_eq!(document.render(), text);
    }

    // Failed edits change nothing.

    #[test]
    fn remove_index_past_the_end_fails_and_changes_nothing() {
        let mut document = parse(REFERENCE);
        assert_eq!(
            document.remove(&YamlPath::root().key("clusters").index(5)),
            Err(YamlEditError::NotFound { depth: 2 })
        );
        assert_eq!(document.render(), REFERENCE);
    }

    #[test]
    fn set_key_on_sequence_fails_and_changes_nothing() {
        let mut document = parse(REFERENCE);
        assert_eq!(
            document.set_scalar(&YamlPath::root().key("clusters").key("name"), string("x")),
            Err(YamlEditError::WrongKind {
                depth: 1,
                expected: NodeKind::Mapping
            })
        );
        assert_eq!(document.render(), REFERENCE);
    }

    #[test]
    fn set_under_missing_parent_fails_and_changes_nothing() {
        let mut document = parse(REFERENCE);
        let path = reference_cluster(0).key("no-such-parent").key("child");
        assert_eq!(
            document.set_scalar(&path, string("x")),
            Err(YamlEditError::NotFound { depth: 4 })
        );
        assert_eq!(document.render(), REFERENCE);
    }

    #[test]
    fn set_scalar_over_mapping_fails_and_changes_nothing() {
        let mut document = parse(REFERENCE);
        assert_eq!(
            document.set_scalar(&reference_cluster(0), string("x")),
            Err(YamlEditError::WrongKind {
                depth: 3,
                expected: NodeKind::Scalar
            })
        );
        assert_eq!(document.render(), REFERENCE);
    }

    #[test]
    fn set_scalar_over_sequence_item_mapping_fails_and_changes_nothing() {
        let mut document = parse(REFERENCE);
        let path = YamlPath::root().key("clusters").index(0);
        assert_eq!(
            document.set_scalar(&path, string("x")),
            Err(YamlEditError::WrongKind {
                depth: 2,
                expected: NodeKind::Scalar
            })
        );
        assert_eq!(document.render(), REFERENCE);
    }

    #[test]
    fn set_index_past_the_end_fails_and_changes_nothing() {
        let mut document = parse(REFERENCE);
        let path = YamlPath::root().key("clusters").index(2);
        assert_eq!(
            document.set_scalar(&path, string("x")),
            Err(YamlEditError::NotFound { depth: 2 })
        );
        assert_eq!(document.render(), REFERENCE);
    }

    #[test]
    fn remove_missing_key_fails_and_changes_nothing() {
        let mut document = parse(REFERENCE);
        assert_eq!(
            document.remove(&YamlPath::root().key("no-such-key")),
            Err(YamlEditError::NotFound { depth: 1 })
        );
        assert_eq!(document.render(), REFERENCE);
    }

    #[test]
    fn push_mapping_on_mapping_fails_and_changes_nothing() {
        let mut document = parse(REFERENCE);
        assert_eq!(
            document.push_mapping(&YamlPath::root().key("preferences")),
            Err(YamlEditError::WrongKind {
                depth: 1,
                expected: NodeKind::Sequence
            })
        );
        assert_eq!(document.render(), REFERENCE);
    }

    #[test]
    fn edit_with_empty_path_fails() {
        let mut document = parse(REFERENCE);
        assert_eq!(
            document.set_scalar(&YamlPath::root(), string("x")),
            Err(YamlEditError::EmptyPath)
        );
        assert_eq!(
            document.remove(&YamlPath::root()),
            Err(YamlEditError::EmptyPath)
        );
        assert_eq!(
            document.insert_mapping(&YamlPath::root()),
            Err(YamlEditError::EmptyPath)
        );
        assert_eq!(document.render(), REFERENCE);
    }

    #[test]
    fn edit_of_empty_document_fails_at_the_root() {
        let mut document = parse("");
        assert_eq!(
            document.set_scalar(&YamlPath::root().key("kind"), string("Config")),
            Err(YamlEditError::NotFound { depth: 0 })
        );
        assert_eq!(document.render(), "");
    }

    #[test]
    fn path_through_alias_fails_and_changes_nothing() {
        let mut document = parse(ANCHORS);
        let path = YamlPath::root()
            .key("clusters")
            .index(1)
            .key("cluster")
            .key("server");
        assert_eq!(
            document.set_scalar(&path, string("https://x.example.invalid")),
            Err(YamlEditError::WrongKind {
                depth: 3,
                expected: NodeKind::Mapping
            })
        );
        assert_eq!(document.render(), ANCHORS);
    }

    #[test]
    fn node_kind_names_mapping_sequence_and_scalar() {
        let document = parse(NO_KIND);
        let clusters = YamlPath::root().key("clusters");
        assert_eq!(
            document.node_kind(&YamlPath::root()),
            Some(NodeKind::Mapping)
        );
        assert_eq!(document.node_kind(&clusters), Some(NodeKind::Sequence));
        assert_eq!(
            document.node_kind(&clusters.clone().index(0)),
            Some(NodeKind::Mapping)
        );
        assert_eq!(
            document.node_kind(&clusters.index(0).key("name")),
            Some(NodeKind::Scalar)
        );
    }

    #[test]
    fn node_kind_of_null_value_is_scalar() {
        let document = parse("name:\nother: ~\n");
        assert_eq!(
            document.node_kind(&YamlPath::root().key("name")),
            Some(NodeKind::Scalar)
        );
        assert_eq!(
            document.node_kind(&YamlPath::root().key("other")),
            Some(NodeKind::Scalar)
        );
    }

    #[test]
    fn node_kind_is_none_for_missing_node_and_empty_document() {
        let document = parse(NO_KIND);
        assert_eq!(document.node_kind(&YamlPath::root().key("missing")), None);
        assert_eq!(
            document.node_kind(&YamlPath::root().key("clusters").index(5)),
            None
        );
        assert_eq!(parse("").node_kind(&YamlPath::root()), None);
        assert_eq!(
            parse("# only a comment\n").node_kind(&YamlPath::root()),
            None
        );
    }

    #[test]
    fn node_kind_does_not_go_through_alias() {
        let document = parse(ANCHORS);
        let aliased = YamlPath::root().key("clusters").index(1).key("cluster");
        assert_eq!(document.node_kind(&aliased), None);
    }

    #[test]
    fn child_count_counts_entries_and_items() {
        let document = parse(NO_KIND);
        assert_eq!(document.child_count(&YamlPath::root()), Some(4));
        assert_eq!(
            document.child_count(&YamlPath::root().key("clusters")),
            Some(1)
        );
        assert_eq!(parse("{}\n").child_count(&YamlPath::root()), Some(0));
        assert_eq!(
            parse("a: []\n").child_count(&YamlPath::root().key("a")),
            Some(0)
        );
    }

    #[test]
    fn child_count_is_none_for_scalar_and_missing_node() {
        let document = parse(NO_KIND);
        assert_eq!(
            document.child_count(&YamlPath::root().key("current-context")),
            None
        );
        assert_eq!(document.child_count(&YamlPath::root().key("missing")), None);
        assert_eq!(parse("").child_count(&YamlPath::root()), None);
    }

    #[test]
    fn keys_lists_mapping_keys_in_file_order() {
        let document = parse("b: 1\n\"a.b\": 2\n'c': {x: 1}\n<<: {y: 2}\n");
        assert_eq!(
            document.keys(&YamlPath::root()),
            Some(vec![
                "b".to_owned(),
                "a.b".to_owned(),
                "c".to_owned(),
                "<<".to_owned()
            ])
        );
        assert_eq!(
            document.keys(&YamlPath::root().key("c")),
            Some(vec!["x".to_owned()])
        );
        assert_eq!(parse("{}\n").keys(&YamlPath::root()), Some(Vec::new()));
    }

    #[test]
    fn keys_is_none_for_other_nodes() {
        let document = parse(ANCHORS);
        assert_eq!(document.keys(&YamlPath::root().key("clusters")), None);
        assert_eq!(document.keys(&YamlPath::root().key("kind")), None);
        assert_eq!(document.keys(&YamlPath::root().key("missing")), None);
        let aliased = YamlPath::root().key("clusters").index(1).key("cluster");
        assert_eq!(document.keys(&aliased), None);
        assert_eq!(parse("").keys(&YamlPath::root()), None);
    }

    /// Return the text of `text` after one `replace_with_scalar` of the
    /// string `value` at `path`.
    fn replaced(text: &str, path: &YamlPath, value: &str) -> Result<String, YamlEditError> {
        let mut document = parse(text);
        document
            .batch(|batch| batch.replace_with_scalar(path, Scalar::String(value.to_owned())))?;
        Ok(document.render())
    }

    #[test]
    fn replace_with_scalar_puts_a_scalar_in_place_of_any_node() {
        let text = "a: 1\nb:\n  c: d\n  e: f\nx: 2\n";
        let path = YamlPath::root().key("b");
        assert_eq!(
            replaced(text, &path, "new").unwrap(),
            "a: 1\nb: new\nx: 2\n"
        );
        let text = "a: 1\nb: [c, d] # note\nx: 2\n";
        assert_eq!(
            replaced(text, &path, "new").unwrap(),
            "a: 1\nb: new # note\nx: 2\n"
        );
        let text = "a: &s text\nb: *s\nx: 2\n";
        assert_eq!(
            replaced(text, &path, "new").unwrap(),
            "a: &s text\nb: new\nx: 2\n"
        );
        let text = "a: {b: {c: d}, x: 2}\n";
        let path = YamlPath::root().key("a").key("b");
        assert_eq!(replaced(text, &path, "new").unwrap(), "a: {b: new, x: 2}\n");
    }

    #[test]
    fn replace_with_scalar_replaces_a_scalar_and_keeps_its_anchor() {
        let text = "a: &s text\nb: *s\n";
        let path = YamlPath::root().key("a");
        assert_eq!(replaced(text, &path, "new").unwrap(), "a: &s new\nb: *s\n");
    }

    #[test]
    fn replace_with_scalar_adds_no_key() {
        let path = YamlPath::root().key("missing");
        assert_eq!(
            replaced("a: 1\n", &path, "x"),
            Err(YamlEditError::NotFound { depth: 1 })
        );
        // A key that is not a string cannot be addressed by a path.
        let path = YamlPath::root().key("1");
        assert_eq!(
            replaced("1: secret\n", &path, "x"),
            Err(YamlEditError::NotFound { depth: 1 })
        );
    }

    /// Return the text of `text` after one batch `set_scalar` of the string
    /// `value` at `path`.
    fn batch_set(text: &str, path: &YamlPath, value: &str) -> Result<String, YamlEditError> {
        let mut document = parse(text);
        document.batch(|batch| batch.set_scalar(path, Scalar::String(value.to_owned())))?;
        Ok(document.render())
    }

    #[test]
    fn batch_set_scalar_refuses_a_collection_and_adds_a_missing_key() {
        let text = "a: {b: c}\n";
        assert_eq!(
            batch_set(text, &YamlPath::root().key("a"), "new"),
            Err(YamlEditError::WrongKind {
                depth: 1,
                expected: NodeKind::Scalar
            })
        );
        assert_eq!(
            batch_set(text, &YamlPath::root().key("x"), "new").unwrap(),
            "a: {b: c}\nx: new\n"
        );
    }

    #[test]
    fn sequence_items_follow_the_rule_of_each_edit() {
        let text = "a:\n- one\n- {b: c}\n";
        let item = YamlPath::root().key("a").index(1);
        assert_eq!(
            batch_set(text, &item, "new"),
            Err(YamlEditError::WrongKind {
                depth: 2,
                expected: NodeKind::Scalar
            })
        );
        assert_eq!(
            batch_set(text, &YamlPath::root().key("a").index(0), "new").unwrap(),
            "a:\n- new\n- {b: c}\n"
        );
        assert_eq!(replaced(text, &item, "new").unwrap(), "a:\n- one\n- new\n");
        let missing = YamlPath::root().key("a").index(2);
        assert_eq!(
            replaced(text, &missing, "new"),
            Err(YamlEditError::NotFound { depth: 2 })
        );
        assert_eq!(
            batch_set(text, &missing, "new"),
            Err(YamlEditError::NotFound { depth: 2 })
        );
    }
}
