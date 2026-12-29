//! The new text of a settings file after a draft, and the save.
//!
//! An edit changes only the value of a changed key. Comments, unknown keys
//! and all other lines stay as they are.

use std::collections::{BTreeMap, HashSet};
use std::fmt;
use std::io;
use std::path::{Path, PathBuf};

use toml_edit::{DocumentMut, Item, Table, TableLike};

use super::keys::{Key, Value};
use super::load::{Loaded, UserState};
use super::search::Format;
use super::tree::{Editable, Tree, parse, read_layer};
use crate::files::{self, LastKnown, WriteError, WriteMode};
use crate::yaml::{NodeKind, RootValue, Scalar, YamlDocument, YamlEditError, YamlPath};

/// A change of one key in a draft.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Entry {
    /// Write this value.
    Set(Value),
    /// Remove the key from the user file.
    Reset,
}

/// An error of a preview or a save.
#[derive(Debug)]
pub enum SaveError {
    /// The user file has a read or syntax problem. Reload it first.
    NotSaveable,
    /// No settings place is known: no home folder and no config folder.
    NoLocation,
    /// The section of a changed key holds a value that is not a table.
    SectionNotTable {
        /// The section, for example `general`.
        section: &'static str,
    },
    /// In a YAML file, the section of the key is an alias or a tagged node,
    /// the section defines an anchor that an alias uses, or the value of the
    /// key defines an anchor. An edit would change the value of an alias
    /// elsewhere. Edit this key in the file.
    YamlReference {
        /// The key.
        key: Key,
    },
    /// The edit of the document gave text that does not read back as the
    /// draft. The file is unchanged.
    InvalidResult,
    /// The folder of a new file cannot be created.
    CreateFolder {
        /// The folder.
        path: PathBuf,
        /// The IO error.
        source: io::Error,
    },
    /// The write failed. [`WriteError::Conflict`] means that the file changed
    /// on disk after the load.
    Write(WriteError),
}

impl SaveError {
    /// Return true when the file changed on disk after the load.
    pub fn is_conflict(&self) -> bool {
        matches!(self, Self::Write(WriteError::Conflict { .. }))
    }
}

impl fmt::Display for SaveError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotSaveable => formatter.write_str(
                "the settings file has a read or syntax problem, reload it before a save",
            ),
            Self::NoLocation => formatter.write_str("no settings location is known"),
            Self::SectionNotTable { section } => {
                write!(formatter, "settings section {section} is not a table")
            }
            Self::YamlReference { key } => write!(
                formatter,
                "settings key {key} or its section takes part in a YAML anchor, alias or tag, edit it in the file"
            ),
            Self::InvalidResult => {
                formatter.write_str("the edited settings text does not read back as the draft")
            }
            Self::CreateFolder { path, source } => write!(
                formatter,
                "cannot create settings folder {}: {source}",
                path.display()
            ),
            Self::Write(error) => error.fmt(formatter),
        }
    }
}

impl std::error::Error for SaveError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::CreateFolder { source, .. } => Some(source),
            Self::Write(error) => Some(error),
            _ => None,
        }
    }
}

impl From<YamlEditError> for SaveError {
    fn from(_: YamlEditError) -> Self {
        Self::InvalidResult
    }
}

/// Return the text of the user file after `entries`.
///
/// # Errors
///
/// Returns [`SaveError`] when the file cannot be saved or an edit fails.
pub(super) fn render(loaded: &Loaded, entries: &BTreeMap<Key, Entry>) -> Result<String, SaveError> {
    let target = loaded.save_target().ok_or(SaveError::NoLocation)?;
    if matches!(loaded.user_state, UserState::Broken) {
        return Err(SaveError::NotSaveable);
    }
    if entries.is_empty() {
        return Ok(loaded.user_text().unwrap_or_default().to_owned());
    }
    let editable = match &loaded.user_state {
        UserState::Read { editable, .. } => editable.as_ref().clone(),
        UserState::Missing | UserState::Broken => match target.format {
            Format::Toml => Editable::Toml(DocumentMut::new()),
            Format::Yaml => Editable::Yaml(empty_yaml()?),
        },
    };
    let loaded_text = loaded.user_text().unwrap_or_default();
    let layout = TextLayout::of(loaded_text);
    let text = match editable {
        Editable::Toml(document) => layout.apply(&render_toml(document, entries)?),
        Editable::Yaml(document) => {
            layout.apply_to_new_lines(loaded_text, &render_yaml(document, entries)?)
        }
    };
    check_result(target.format, loaded_text, &text, &target.path, entries)?;
    Ok(text)
}

/// The UTF-8 byte order mark at the start of a text. The TOML parser skips
/// it and the TOML printer does not write it.
const BYTE_ORDER_MARK: char = '\u{feff}';

/// The byte order mark and the line break of a loaded text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct TextLayout {
    /// The text starts with a byte order mark.
    byte_order_mark: bool,
    /// The first line break is `\r\n`.
    crlf: bool,
}

impl TextLayout {
    /// Return the layout of `text`. A text without a line break uses `\n`.
    fn of(text: &str) -> Self {
        let crlf = text
            .find('\n')
            .is_some_and(|position| text[..position].ends_with('\r'));
        Self {
            byte_order_mark: text.starts_with(BYTE_ORDER_MARK),
            crlf,
        }
    }

    /// Return the TOML `text` with this layout: the byte order mark when the
    /// loaded text had one, and every line break as the first line break of
    /// the loaded text. The TOML printer writes `\n` only, so a file with
    /// mixed line breaks gets the first one everywhere.
    fn apply(self, text: &str) -> String {
        let body = text.strip_prefix(BYTE_ORDER_MARK).unwrap_or(text);
        let line_break = if self.crlf { "\r\n" } else { "\n" };
        let mut result = String::with_capacity(body.len() + body.len() / 16 + 3);
        if self.byte_order_mark {
            result.push(BYTE_ORDER_MARK);
        }
        for piece in body.split_inclusive('\n') {
            match piece.strip_suffix('\n') {
                Some(line) => {
                    result.push_str(line.strip_suffix('\r').unwrap_or(line));
                    result.push_str(line_break);
                }
                None => result.push_str(piece),
            }
        }
        result
    }

    /// Return the YAML `text` with the line break of this layout on each new
    /// line. The YAML writer keeps the bytes of the lines that it does not
    /// change, with their byte order mark, and ends a new line with `\n`. A
    /// line that `loaded` holds with the same bytes stays as it is. Any
    /// other line that ends with `\n` gets `\r\n` when the first line break
    /// of the loaded text is `\r\n`.
    fn apply_to_new_lines(self, loaded: &str, text: &str) -> String {
        if !self.crlf {
            return text.to_owned();
        }
        let known: HashSet<&str> = loaded.split_inclusive('\n').collect();
        let mut result = String::with_capacity(text.len() + text.len() / 16);
        for piece in text.split_inclusive('\n') {
            match piece.strip_suffix('\n') {
                Some(line) if !line.ends_with('\r') && !known.contains(piece) => {
                    result.push_str(line);
                    result.push_str("\r\n");
                }
                _ => result.push_str(piece),
            }
        }
        result
    }
}

/// Write `text` to the save target of `loaded` with the conflict check and
/// return the load of the written text.
///
/// # Errors
///
/// Returns [`SaveError`] when the folder or the file cannot be written.
pub(super) fn save(loaded: &Loaded, text: String) -> Result<Loaded, SaveError> {
    let target = loaded.save_target().ok_or(SaveError::NoLocation)?;
    let last = loaded
        .last_known()
        .map(|(text, snapshot)| LastKnown { snapshot, text });
    if last.is_none()
        && let Some(folder) = target.path.parent()
    {
        create_folder(folder)?;
    }
    let snapshot = files::write(&target.path, &text, WriteMode::CheckConflict(last))
        .map_err(SaveError::Write)?;
    Ok(loaded.after_write(text, snapshot))
}

/// Create `folder` and its missing parents. A new folder gets mode `0700`
/// on Unix.
fn create_folder(folder: &Path) -> Result<(), SaveError> {
    if folder.as_os_str().is_empty() {
        return Ok(());
    }
    let mut builder = std::fs::DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder
        .create(folder)
        .map_err(|source| SaveError::CreateFolder {
            path: folder.to_path_buf(),
            source,
        })
}

/// Return an empty YAML document.
fn empty_yaml() -> Result<YamlDocument, SaveError> {
    YamlDocument::parse("").map_err(|_| SaveError::InvalidResult)
}

/// Check that `text` reads back with the values of `entries`.
fn check_result(
    format: Format,
    before: &str,
    text: &str,
    file: &Path,
    entries: &BTreeMap<Key, Entry>,
) -> Result<(), SaveError> {
    let (_, old_tree) = parse(format, before, file).map_err(|_| SaveError::InvalidResult)?;
    let (_, tree) = parse(format, text, file).map_err(|_| SaveError::InvalidResult)?;
    let mut problems = Vec::new();
    let layer = read_layer(&tree, file, &mut problems);
    let draft_matches = entries.iter().all(|(key, entry)| match entry {
        Entry::Set(value) => layer.values.get(key) == Some(value),
        Entry::Reset => !layer.has(*key),
    });
    let rest_matches = other_content(old_tree, entries) == other_content(tree, entries);
    if draft_matches && rest_matches {
        Ok(())
    } else {
        Err(SaveError::InvalidResult)
    }
}

/// Return the entries of the root of `tree` without the keys of `entries`.
/// A section of a draft key that is empty or null after that goes away too,
/// because a save can add, fill or empty it. All other sections, keys and
/// values stay, so a save that changes them gives another result.
fn other_content(tree: Tree, entries: &BTreeMap<Key, Entry>) -> Vec<(String, Tree)> {
    let Tree::Table(root) = tree else {
        return Vec::new();
    };
    let is_draft_section = |name: &str| entries.keys().any(|key| key.section() == name);
    root.into_iter()
        .filter_map(|(name, value)| {
            if !is_draft_section(&name) {
                return Some((name, value));
            }
            let rest = match value {
                Tree::Table(items) => items
                    .into_iter()
                    .filter(|(item, _)| {
                        !entries
                            .keys()
                            .any(|key| key.section() == name && key.name() == item)
                    })
                    .collect(),
                Tree::Null => Vec::new(),
                other => return Some((name, other)),
            };
            (!rest.is_empty()).then_some((name, Tree::Table(rest)))
        })
        .collect()
}

/// Apply `entries` to a TOML document and return its text.
fn render_toml(
    mut document: DocumentMut,
    entries: &BTreeMap<Key, Entry>,
) -> Result<String, SaveError> {
    for (key, entry) in entries {
        match entry {
            Entry::Set(value) => set_toml(&mut document, *key, toml_value(value))?,
            Entry::Reset => {
                if let Some(section) = toml_section(&mut document, key.section())? {
                    section.remove(key.name());
                }
            }
        }
    }
    Ok(document.to_string())
}

/// Set `key` of a TOML document to `value`. A missing section is added as a
/// standard table at the end.
fn set_toml(
    document: &mut DocumentMut,
    key: Key,
    mut value: toml_edit::Value,
) -> Result<(), SaveError> {
    if !document.as_table().contains_key(key.section()) {
        let mut table = Table::new();
        // The printer writes the trailing text of the document after all
        // tables. It holds the comments after the last key, or all comments
        // of a file without keys. These comments move above the new table,
        // so they stay below the section above or on top of the file.
        let trailing = document.trailing().as_str().unwrap_or_default().to_owned();
        if !trailing.is_empty() {
            table.decor_mut().set_prefix(trailing);
            document.set_trailing("");
        }
        document.insert(key.section(), Item::Table(table));
    }
    let section = toml_section(document, key.section())?.ok_or(SaveError::InvalidResult)?;
    match section.get_mut(key.name()) {
        Some(Item::Value(old)) => {
            // The new value keeps the spaces and the comment around the old one.
            *value.decor_mut() = old.decor().clone();
            *old = value;
        }
        Some(item) => *item = Item::Value(value),
        None => {
            section.insert(key.name(), Item::Value(value));
        }
    }
    Ok(())
}

/// Return the section `name` of a TOML document as a table, or `None` when
/// it is missing.
fn toml_section<'a>(
    document: &'a mut DocumentMut,
    name: &'static str,
) -> Result<Option<&'a mut dyn TableLike>, SaveError> {
    match document.get_mut(name) {
        None => Ok(None),
        Some(item) => item
            .as_table_like_mut()
            .map(Some)
            .ok_or(SaveError::SectionNotTable { section: name }),
    }
}

/// Return the TOML value of a settings value.
fn toml_value(value: &Value) -> toml_edit::Value {
    match value {
        Value::Language(language) => language.to_string().into(),
        Value::Theme(mode) => mode.word().into(),
        Value::Scheme(id) => id.as_str().into(),
        Value::SchemeSource(source) => source.word().into(),
        Value::ColorDepth(depth) => depth.word().into(),
        Value::Bool(flag) => (*flag).into(),
        Value::Count(count) => i64::try_from(*count).unwrap_or(i64::MAX).into(),
        Value::List(items) => toml_edit::Value::Array(items.iter().map(String::as_str).collect()),
        Value::Secret(secret) => secret.expose().into(),
    }
}

/// Apply `entries` to a YAML document and return its text.
fn render_yaml(
    mut document: YamlDocument,
    entries: &BTreeMap<Key, Entry>,
) -> Result<String, SaveError> {
    for (key, entry) in entries {
        let path = YamlPath::root().key(key.section()).key(key.name());
        match entry {
            Entry::Set(value) => set_yaml(&mut document, *key, &path, value)?,
            Entry::Reset => {
                check_yaml_references(&document, *key, &path)?;
                match document.remove(&path) {
                    Ok(()) | Err(YamlEditError::NotFound { .. }) => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }
    }
    Ok(document.render())
}

/// Set `key` at `path` of a YAML document to `value`.
fn set_yaml(
    document: &mut YamlDocument,
    key: Key,
    path: &YamlPath,
    value: &Value,
) -> Result<(), SaveError> {
    document.fill_empty_root(&[(key.section(), RootValue::EmptyMapping)])?;
    let section = YamlPath::root().key(key.section());
    check_yaml_references(document, key, path)?;
    // A null in the same place replaces an alias or a tagged value at the
    // key. The edit below then sets the new value there.
    document
        .replace_with_null(path)
        .or_else(|error| match error {
            YamlEditError::NotFound { .. } | YamlEditError::WrongKind { .. } => Ok(false),
            error => Err(error),
        })?;
    match document.node_kind(&section) {
        Some(NodeKind::Mapping) => {}
        None => document.insert_mapping(&section)?,
        Some(NodeKind::Scalar) if document.scalar(&section).is_none() => {
            document.insert_mapping(&section)?;
        }
        Some(_) => {
            return Err(SaveError::SectionNotTable {
                section: key.section(),
            });
        }
    }
    let scalar = match value {
        Value::List(items) => return set_yaml_list(document, path, items),
        Value::Language(language) => Scalar::String(language.to_string()),
        Value::Theme(mode) => Scalar::String(mode.word().to_owned()),
        Value::Scheme(id) => Scalar::String(id.clone()),
        Value::SchemeSource(source) => Scalar::String(source.word().to_owned()),
        Value::ColorDepth(depth) => Scalar::String(depth.word().to_owned()),
        Value::Bool(flag) => Scalar::Bool(*flag),
        Value::Count(count) => Scalar::Integer(i64::try_from(*count).unwrap_or(i64::MAX)),
        Value::Secret(secret) => Scalar::String(secret.expose().to_owned()),
    };
    if matches!(
        document.node_kind(path),
        Some(NodeKind::Mapping | NodeKind::Sequence)
    ) {
        document.remove(path)?;
    }
    document.set_scalar(path, scalar)?;
    Ok(())
}

/// Refuse an edit of `key` at `path` when its section is an alias or a
/// tagged node, when the section defines an anchor that an alias uses, or
/// when the value of the key defines an anchor. Such an edit would change
/// the value of an alias elsewhere or lose the section. The root is the
/// only other ancestor, and no alias in the document can refer to it.
fn check_yaml_references(
    document: &YamlDocument,
    key: Key,
    path: &YamlPath,
) -> Result<(), SaveError> {
    let section = YamlPath::root().key(key.section());
    if document.is_alias_or_tagged(&section)
        || document.has_referenced_anchor(&section)
        || document.has_anchor(path)
    {
        return Err(SaveError::YamlReference { key });
    }
    Ok(())
}

/// Replace the list at `path` with `items`. The items of an existing
/// sequence are replaced one by one, so the key line and its comment stay.
fn set_yaml_list(
    document: &mut YamlDocument,
    path: &YamlPath,
    items: &[String],
) -> Result<(), SaveError> {
    let scalar_items = |document: &YamlDocument| {
        let len = document.child_count(path).unwrap_or(0);
        (0..len)
            .all(|index| document.node_kind(&path.clone().index(index)) == Some(NodeKind::Scalar))
    };
    match document.node_kind(path) {
        Some(NodeKind::Sequence) if scalar_items(document) => {}
        Some(NodeKind::Scalar) if document.scalar(path).is_none() => {
            document.insert_sequence(path)?;
        }
        None => document.insert_sequence(path)?,
        Some(_) => {
            document.remove(path)?;
            document.insert_sequence(path)?;
        }
    }
    let old_len = document.child_count(path).unwrap_or(0);
    for (index, item) in items.iter().enumerate() {
        let item_path = path.clone().index(index);
        if index < old_len {
            document.set_scalar(&item_path, Scalar::String(item.clone()))?;
        } else {
            document.insert_scalar(&item_path, Scalar::String(item.clone()))?;
        }
    }
    for index in (items.len()..old_len).rev() {
        document.remove(&path.clone().index(index))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Return the entries of a draft from `pairs`.
    fn entries(pairs: &[(Key, Entry)]) -> BTreeMap<Key, Entry> {
        pairs.iter().cloned().collect()
    }

    #[test]
    fn check_result_refuses_text_that_does_not_read_back_as_the_draft() {
        let file = Path::new("/fictional/config.toml");
        let text = "[files]\nmax_depth = 2\n";
        let same = entries(&[(Key::MaxDepth, Entry::Set(Value::Count(2)))]);
        let other = entries(&[(Key::MaxDepth, Entry::Set(Value::Count(3)))]);
        let reset = entries(&[(Key::MaxDepth, Entry::Reset)]);
        let reset_absent = entries(&[(Key::ReadOnly, Entry::Reset)]);

        assert!(check_result(Format::Toml, text, text, file, &same).is_ok());
        assert!(check_result(Format::Toml, text, text, file, &reset_absent).is_ok());
        for wrong in [&other, &reset] {
            assert!(matches!(
                check_result(Format::Toml, text, text, file, wrong),
                Err(SaveError::InvalidResult)
            ));
        }
        assert!(matches!(
            check_result(Format::Yaml, "", "files: [", file, &same),
            Err(SaveError::InvalidResult)
        ));
        assert!(matches!(
            check_result(Format::Yaml, "", "files:\n  max_depth: '2'\n", file, &same),
            Err(SaveError::InvalidResult)
        ));
    }

    #[test]
    fn check_result_refuses_a_lost_or_changed_key_outside_the_draft() {
        let file = Path::new("/fictional/config.yaml");
        let before =
            "files:\n  ignore: [a]\n  my_note: keep\n  read_only: true\ntui: {mouse: true}\n";
        let draft = entries(&[(Key::Ignore, Entry::Set(Value::List(vec!["c".to_owned()])))]);
        let good =
            "files:\n  ignore: [c]\n  my_note: keep\n  read_only: true\ntui: {mouse: true}\n";
        assert!(check_result(Format::Yaml, before, good, file, &draft).is_ok());

        for wrong in [
            "files:\n  ignore: [c]\n  read_only: true\ntui: {mouse: true}\n",
            "files:\n  ignore: [c]\n  my_note: keep\ntui: {mouse: true}\n",
            "files:\n  ignore: [c]\n  my_note: keep\n  read_only: false\ntui: {mouse: true}\n",
            "files:\n  ignore: [c]\n  my_note: keep\n  read_only: true\n",
            "files:\n  ignore: [c]\n  my_note: keep\n  read_only: true\ntui: {mouse: true}\nnew: 1\n",
        ] {
            assert!(
                matches!(
                    check_result(Format::Yaml, before, wrong, file, &draft),
                    Err(SaveError::InvalidResult)
                ),
                "{wrong:?}"
            );
        }
    }

    #[test]
    fn check_result_accepts_sections_that_a_draft_adds_fills_or_empties() {
        let file = Path::new("/fictional/config.yaml");
        let mode = entries(&[(
            Key::ThemeMode,
            Entry::Set(Value::Theme(crate::settings::types::ThemeMode::Dark)),
        )]);
        let reset = entries(&[(Key::ThemeMode, Entry::Reset)]);
        for (before, after, draft) in [
            ("tui: 1\n", "tui: 1\nappearance:\n  mode: dark\n", &mode),
            ("appearance:\n", "appearance:\n  mode: dark\n", &mode),
            ("appearance:\n  mode: light\n", "appearance: {}\n", &reset),
            ("", "appearance:\n  mode: dark\n", &mode),
        ] {
            assert_eq!(
                other_content(parse(Format::Yaml, before, file).unwrap().1, draft),
                other_content(parse(Format::Yaml, after, file).unwrap().1, draft),
                "{before:?}"
            );
        }
        assert!(other_content(Tree::Null, &mode).is_empty());
    }

    #[test]
    fn text_layout_reads_the_byte_order_mark_and_the_first_line_break() {
        assert_eq!(
            TextLayout::of("\u{feff}a\r\nb\n"),
            TextLayout {
                byte_order_mark: true,
                crlf: true
            }
        );
        assert_eq!(
            TextLayout::of("a\nb\r\n"),
            TextLayout {
                byte_order_mark: false,
                crlf: false
            }
        );
        assert_eq!(
            TextLayout::of(""),
            TextLayout {
                byte_order_mark: false,
                crlf: false
            }
        );
    }

    #[test]
    fn text_layout_sets_every_line_break_and_one_byte_order_mark() {
        let crlf = TextLayout {
            byte_order_mark: true,
            crlf: true,
        };
        assert_eq!(crlf.apply("a\nb\r\nc"), "\u{feff}a\r\nb\r\nc");
        assert_eq!(crlf.apply("\u{feff}a\n"), "\u{feff}a\r\n");
        let lf = TextLayout {
            byte_order_mark: false,
            crlf: false,
        };
        assert_eq!(lf.apply("\u{feff}a\r\nb\n"), "a\nb\n");
        assert_eq!(lf.apply(""), "");
    }

    #[test]
    fn yaml_layout_changes_only_new_lines_of_a_crlf_file() {
        let crlf = TextLayout {
            byte_order_mark: false,
            crlf: true,
        };
        let loaded = "a\r\nb\nc\r\n";
        assert_eq!(
            crlf.apply_to_new_lines(loaded, "a\r\nb\nc\r\nnew\nlast"),
            "a\r\nb\nc\r\nnew\r\nlast"
        );
        let lf = TextLayout {
            byte_order_mark: false,
            crlf: false,
        };
        assert_eq!(
            lf.apply_to_new_lines("a\nb\r\n", "a\nb\r\nnew\n"),
            "a\nb\r\nnew\n"
        );
    }
}
