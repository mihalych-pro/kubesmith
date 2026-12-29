//! Edit operations of the kubeconfig model.
//!
//! An operation is a list of edits of the lossless document. The edits
//! apply to a copy of the document. The copy replaces the document only
//! when every edit succeeds, the new text passes the strict read, and
//! kubectl reads the new values. Otherwise the model stays unchanged.
//!
//! Entries are addressed by kind and position, because a file can hold two
//! entries with the same name.

use std::fmt;

use super::list_operations::{ItemValue, ListRef, RootField};
use super::types::{Config, Value};
use super::{Expected, Kubeconfig};
use crate::yaml::{
    PathSegment, RootValue, Scalar, YamlDocument, YamlEditError, YamlError, YamlPath,
};

/// The kind of a named entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    /// An item of `clusters`.
    Cluster,
    /// An item of `users`.
    User,
    /// An item of `contexts`.
    Context,
}

impl EntryKind {
    /// Return the key of the list of this kind at the root.
    fn list_key(self) -> &'static str {
        match self {
            Self::Cluster => "clusters",
            Self::User => "users",
            Self::Context => "contexts",
        }
    }

    /// Return the key of the object inside an item of this kind.
    fn object_key(self) -> &'static str {
        match self {
            Self::Cluster => "cluster",
            Self::User => "user",
            Self::Context => "context",
        }
    }
}

/// The position of an entry in its list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EntryRef {
    /// The kind of the entry.
    pub kind: EntryKind,
    /// The position in the list, starting at 0.
    pub index: usize,
}

impl EntryRef {
    /// Return the path of the item.
    pub(super) fn path(self) -> YamlPath {
        YamlPath::root().key(self.kind.list_key()).index(self.index)
    }

    /// Return the path of the `name` of the item.
    fn name_path(self) -> YamlPath {
        self.path().key("name")
    }

    /// Return the path of the object of the item, for example `cluster`.
    fn object_path(self) -> YamlPath {
        self.path().key(self.kind.object_key())
    }
}

/// A map inside a user where key edits preserve values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UserMap {
    ProviderConfig,
    ImpersonateExtra,
}

impl UserMap {
    fn path(self, user: usize) -> YamlPath {
        let entry = EntryRef {
            kind: EntryKind::User,
            index: user,
        }
        .object_path();
        match self {
            Self::ProviderConfig => entry.key("auth-provider").key("config"),
            Self::ImpersonateExtra => entry.key("as-user-extra"),
        }
    }
}

/// An edit of a kubeconfig.
///
/// `Debug` shows no string value, because [`Scalar`] hides it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Operation {
    /// Set a scalar field of the object of an entry. `field` is relative to
    /// the object, for example `server` of a cluster or `exec.command` of a
    /// user. Missing parent mappings are added.
    SetField {
        /// The entry.
        entry: EntryRef,
        /// The path of the field inside the object of the entry.
        field: YamlPath,
        /// The new value.
        value: Scalar,
    },
    /// Remove a field of the object of an entry.
    RemoveField {
        /// The entry.
        entry: EntryRef,
        /// The path of the field inside the object of the entry.
        field: YamlPath,
    },
    /// Append a new entry with a name and an empty object.
    AddEntry {
        /// The kind of the new entry.
        kind: EntryKind,
        /// The name of the new entry.
        name: String,
    },
    /// Append a copy of an entry with a new name.
    DuplicateEntry {
        /// The entry to copy.
        entry: EntryRef,
        /// The name of the copy.
        name: String,
    },
    /// Remove an entry. A removal that leaves references without a target
    /// needs `confirmed`.
    RemoveEntry {
        /// The entry.
        entry: EntryRef,
        /// True when the caller accepts dangling references.
        confirmed: bool,
    },
    /// Rename an entry and every reference to it.
    RenameEntry {
        /// The entry.
        entry: EntryRef,
        /// The new name.
        to: String,
    },
    /// Set `current-context` to the name of a context, or remove it.
    SetCurrentContext {
        /// The position of the context, or `None` to remove the field.
        context: Option<usize>,
    },
    /// Set a scalar root field. Missing `preferences` is added.
    SetRootField {
        /// The field.
        field: RootField,
        /// The new value.
        value: Scalar,
    },
    /// Remove a root field.
    RemoveRootField {
        /// The field.
        field: RootField,
    },
    /// Insert an item at `index` of a list. The index equal to the length
    /// appends the item. A missing or null list is added.
    InsertItem {
        /// The list.
        list: ListRef,
        /// The position of the new item.
        index: usize,
        /// The new item.
        value: ItemValue,
    },
    /// Remove the item at `index` of a list.
    RemoveItem {
        /// The list.
        list: ListRef,
        /// The position of the item.
        index: usize,
    },
    /// Move the item at `from` of a list to the position `to`.
    MoveItem {
        /// The list.
        list: ListRef,
        /// The position of the item.
        from: usize,
        /// The position of the item after the move.
        to: usize,
    },
    /// Rename an existing key in a known user map.
    RenameUserKey {
        user: usize,
        map: UserMap,
        from: String,
        to: String,
    },
    /// Set the item at `index` of a list.
    SetItem {
        /// The list.
        list: ListRef,
        /// The position of the item.
        index: usize,
        /// The new value of the item.
        value: ItemValue,
    },
}

/// The reason why the model refuses an operation. The model is then unchanged.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// No entry exists at this position.
    MissingEntry(EntryRef),
    /// The new name is empty.
    EmptyName,
    /// Another entry of the same kind has the new name.
    NameInUse {
        /// The entry that has the name.
        other: EntryRef,
    },
    /// The entry has no name, so no reference can point to it.
    Unnamed(EntryRef),
    /// The removal leaves these references without a target. Repeat the
    /// operation with `confirmed` to remove the entry anyway.
    DanglingReferences(Vec<YamlPath>),
    /// The list has no item at this position.
    MissingItem {
        /// The position.
        index: usize,
    },
    /// Another item of the `extensions` list has the name. kubectl refuses a
    /// file with two extensions of one name.
    ItemNameInUse {
        /// The position of the item that has the name.
        index: usize,
    },
    /// kubectl does not load a file with this value of the field.
    NotAllowed {
        /// The values that kubectl loads.
        allowed: &'static [&'static str],
    },
    /// The field path is empty or does not start with a key.
    InvalidField,
    /// The field is not a field of the schema. The model does not add a key
    /// that kubectl ignores.
    UnknownField,
    /// The value does not have the type that the field needs.
    WrongType {
        /// The kind of value that the field needs.
        expected: Expected,
    },
    /// kubectl would not read the change, for example because a later merge
    /// key sets the field again.
    NoEffect,
    /// The lossless document refused an edit.
    Edit(YamlEditError),
    /// The changed text does not pass the strict read.
    Invalid(YamlError),
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingEntry(entry) => {
                write!(
                    f,
                    "no {} entry at position {}",
                    entry.kind.object_key(),
                    entry.index
                )
            }
            Self::EmptyName => f.write_str("the name is empty"),
            Self::NameInUse { other } => write!(
                f,
                "the {} entry at position {} has the name already",
                other.kind.object_key(),
                other.index
            ),
            Self::Unnamed(entry) => write!(
                f,
                "the {} entry at position {} has no name",
                entry.kind.object_key(),
                entry.index
            ),
            Self::DanglingReferences(references) => write!(
                f,
                "the removal leaves {} references without a target",
                references.len()
            ),
            Self::InvalidField => {
                f.write_str("the field path is empty or does not start with a key")
            }
            Self::UnknownField => f.write_str("the field is not a field of the schema"),
            Self::WrongType { expected } => {
                write!(f, "the field needs a value of the type {expected:?}")
            }
            Self::NoEffect => f.write_str("kubectl would not read the change"),
            Self::Edit(error) => write!(f, "the document refused the edit: {error}"),
            Self::Invalid(error) => write!(f, "the changed text is not valid: {error}"),
            Self::MissingItem { index } => write!(f, "the list has no item at position {index}"),
            Self::NotAllowed { allowed } => {
                write!(f, "the value is not allowed; allowed values: {allowed:?}")
            }
            Self::ItemNameInUse { index } => {
                write!(f, "the item at position {index} has the name already")
            }
        }
    }
}

impl std::error::Error for Refusal {}

impl From<YamlEditError> for Refusal {
    fn from(error: YamlEditError) -> Self {
        Self::Edit(error)
    }
}

/// A value that kubectl must read at a path after the operation. `None`
/// means that the field is absent or null.
pub(super) type Expectation = (YamlPath, Option<Value>);

impl Kubeconfig {
    /// Apply `operation`. An operation that changes no text succeeds and
    /// changes nothing.
    ///
    /// # Errors
    ///
    /// Returns a [`Refusal`] when the operation targets a missing entry,
    /// breaks a rule of names or references, or gives a document that is
    /// not valid or that kubectl reads differently. The model is then
    /// unchanged.
    pub fn apply(&mut self, operation: &Operation) -> Result<(), Refusal> {
        self.apply_and_render(operation).map(|_| ())
    }

    /// Apply `operation` and return the committed text. This avoids rendering
    /// the same document again when the caller records the change.
    pub(super) fn apply_and_render(&mut self, operation: &Operation) -> Result<String, Refusal> {
        let mut document = self.document.clone();
        let expectations = self.edit(&mut document, operation)?;
        let known_fields_only = matches!(
            operation,
            Operation::SetField { .. }
                | Operation::SetRootField { .. }
                | Operation::InsertItem { .. }
                | Operation::SetItem { .. }
        );
        self.commit(document, &expectations, known_fields_only)
    }

    /// Replace the document with the edited `document` when its text passes
    /// the strict read and kubectl reads each of `expectations`. With
    /// `known_fields_only`, a key that the schema does not know must not be
    /// new. A document with the same text changes nothing.
    pub(super) fn commit(
        &mut self,
        document: YamlDocument,
        expectations: &[Expectation],
        known_fields_only: bool,
    ) -> Result<String, Refusal> {
        let rendered = document.render();
        if rendered == self.document.render() {
            return Ok(rendered);
        }
        let (next, value) = Self::read(document, &rendered).map_err(Refusal::Invalid)?;
        if known_fields_only && next.extras.iter().any(|extra| !self.extras.contains(extra)) {
            return Err(Refusal::UnknownField);
        }
        for (path, expected) in expectations {
            if let Some(problem) = next.problems.iter().find(|problem| problem.path == *path) {
                return Err(Refusal::WrongType {
                    expected: problem.expected,
                });
            }
            let found = value_at(&value, path).filter(|found| **found != Value::Null);
            if found != expected.as_ref() {
                return Err(Refusal::NoEffect);
            }
        }
        *self = next;
        Ok(rendered)
    }

    /// Return the paths of the references that the removal of `entry`
    /// leaves without a target. A reference keeps a target when another
    /// entry of the same kind has the same name.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::MissingEntry`] when no entry exists at the position.
    pub fn dangling_references(&self, entry: EntryRef) -> Result<Vec<YamlPath>, Refusal> {
        let names = entry_names(&self.view, entry.kind);
        let name = names.get(entry.index).ok_or(Refusal::MissingEntry(entry))?;
        match name {
            Some(name) if is_unique(&names, name) => {
                Ok(references_to(&self.view, entry.kind, name))
            }
            _ => Ok(Vec::new()),
        }
    }

    /// Apply the edits of `operation` to `document` and return what kubectl
    /// must read afterwards.
    fn edit(
        &self,
        document: &mut YamlDocument,
        operation: &Operation,
    ) -> Result<Vec<Expectation>, Refusal> {
        match operation {
            Operation::SetField {
                entry,
                field,
                value,
            } => {
                self.check_entry(*entry)?;
                let path = field_path(*entry, field)?;
                add_parents(document, entry.object_path(), field)?;
                document.set_scalar(&path, value.clone())?;
                Ok(vec![(path, Some(scalar_value(value)))])
            }
            Operation::RemoveField { entry, field } => {
                self.check_entry(*entry)?;
                let path = field_path(*entry, field)?;
                document.remove(&path)?;
                // After the removal of a list item the next item takes its
                // position, so only a removed key must be absent.
                match path.segments().last() {
                    Some(PathSegment::Index(_)) => Ok(Vec::new()),
                    _ => Ok(vec![(path, None)]),
                }
            }
            Operation::AddEntry { kind, name } => {
                let entry = self.check_new_name(*kind, name, None)?;
                fill_root(document)?;
                let list = YamlPath::root().key(kind.list_key());
                if !has_list(&self.view, *kind) {
                    document.insert_sequence(&list)?;
                }
                document.push_mapping(&list)?;
                document.set_scalar(&entry.name_path(), Scalar::String(name.clone()))?;
                document.insert_mapping(&entry.object_path())?;
                Ok(vec![(entry.name_path(), Some(Value::String(name.clone())))])
            }
            Operation::DuplicateEntry { entry, name } => {
                self.check_entry(*entry)?;
                let copy = self.check_new_name(entry.kind, name, None)?;
                document.push_copy(&entry.path())?;
                document.set_scalar(&copy.name_path(), Scalar::String(name.clone()))?;
                Ok(vec![(copy.name_path(), Some(Value::String(name.clone())))])
            }
            Operation::RemoveEntry { entry, confirmed } => {
                let references = self.dangling_references(*entry)?;
                if !references.is_empty() && !confirmed {
                    return Err(Refusal::DanglingReferences(references));
                }
                document.remove(&entry.path())?;
                Ok(Vec::new())
            }
            Operation::RenameEntry { entry, to } => self.rename(document, *entry, to),
            Operation::SetCurrentContext { context } => {
                let path = YamlPath::root().key("current-context");
                let Some(index) = context else {
                    if self.view.current_context.is_some() {
                        document.remove(&path)?;
                    }
                    return Ok(vec![(path, None)]);
                };
                let entry = EntryRef {
                    kind: EntryKind::Context,
                    index: *index,
                };
                let name = self.name_of(entry)?.ok_or(Refusal::Unnamed(entry))?;
                document.set_scalar(&path, Scalar::String(name.clone()))?;
                Ok(vec![(path, Some(Value::String(name)))])
            }
            Operation::SetRootField { field, value } => {
                self.set_root_field(document, *field, value)
            }
            Operation::RemoveRootField { field } => self.remove_root_field(document, *field),
            Operation::InsertItem { list, index, value } => {
                self.insert_item(document, list, *index, value)
            }
            Operation::RemoveItem { list, index } => self.remove_item(document, list, *index),
            Operation::MoveItem { list, from, to } => self.move_item(document, list, *from, *to),
            Operation::SetItem { list, index, value } => {
                self.set_item(document, list, *index, value)
            }
            Operation::RenameUserKey {
                user,
                map,
                from,
                to,
            } => {
                self.check_entry(EntryRef {
                    kind: EntryKind::User,
                    index: *user,
                })?;
                let parent = map.path(*user);
                let old = parent.clone().key(from);
                let new = parent.clone().key(to);
                // The expected value comes from the same strict read as commit.
                let value =
                    super::untyped::read_value(&document.render()).map_err(Refusal::Invalid)?;
                let existing = value_at(&value, &old)
                    .filter(|value| **value != Value::Null)
                    .cloned();
                document.rename_key(&parent, from, to)?;
                Ok(vec![(old, None), (new, existing)])
            }
        }
    }

    /// Rename `entry` to `to`. The references to the old name change too,
    /// unless another entry keeps the old name.
    fn rename(
        &self,
        document: &mut YamlDocument,
        entry: EntryRef,
        to: &str,
    ) -> Result<Vec<Expectation>, Refusal> {
        let old = self.name_of(entry)?;
        if old.as_deref() == Some(to) {
            return Ok(Vec::new());
        }
        self.check_new_name(entry.kind, to, Some(entry.index))?;
        let mut paths = vec![entry.name_path()];
        if let Some(old) = old.filter(|old| !old.is_empty()) {
            let names = entry_names(&self.view, entry.kind);
            if is_unique(&names, &old) {
                paths.extend(references_to(&self.view, entry.kind, &old));
            }
        }
        // One batch parses the text once, also for many references.
        document.batch(|batch| {
            paths
                .iter()
                .try_for_each(|path| batch.set_scalar(path, Scalar::String(to.to_owned())))
        })?;
        Ok(paths
            .into_iter()
            .map(|path| (path, Some(Value::String(to.to_owned()))))
            .collect())
    }

    /// Return an error when no entry exists at `entry`.
    fn check_entry(&self, entry: EntryRef) -> Result<(), Refusal> {
        self.name_of(entry).map(|_| ())
    }

    /// Return the name of `entry`, or `None` when the entry has no name.
    fn name_of(&self, entry: EntryRef) -> Result<Option<String>, Refusal> {
        entry_names(&self.view, entry.kind)
            .get(entry.index)
            .cloned()
            .ok_or(Refusal::MissingEntry(entry))
    }

    /// Check that `name` can be the name of an entry of `kind`. The entry at
    /// `keep` is the entry that gets the name, so its own name does not
    /// count. Return the position of a new entry at the end of the list.
    fn check_new_name(
        &self,
        kind: EntryKind,
        name: &str,
        keep: Option<usize>,
    ) -> Result<EntryRef, Refusal> {
        if name.is_empty() {
            return Err(Refusal::EmptyName);
        }
        let names = entry_names(&self.view, kind);
        let other = names
            .iter()
            .enumerate()
            .find(|(index, other)| Some(*index) != keep && other.as_deref() == Some(name));
        if let Some((index, _)) = other {
            return Err(Refusal::NameInUse {
                other: EntryRef { kind, index },
            });
        }
        Ok(EntryRef {
            kind,
            index: names.len(),
        })
    }
}

/// Return the path of `field` in the object of `entry`.
fn field_path(entry: EntryRef, field: &YamlPath) -> Result<YamlPath, Refusal> {
    let Some(PathSegment::Key(_)) = field.segments().first() else {
        return Err(Refusal::InvalidField);
    };
    Ok(field
        .segments()
        .iter()
        .fold(entry.object_path(), |path, segment| match segment {
            PathSegment::Key(key) => path.key(key.as_str()),
            PathSegment::Index(index) => path.index(*index),
        }))
}

/// Add the mappings that hold `field` in the object at `object`, when they
/// are missing or null. A sequence item must exist already.
fn add_parents(
    document: &mut YamlDocument,
    object: YamlPath,
    field: &YamlPath,
) -> Result<(), Refusal> {
    let mut path = object;
    let parents = field
        .segments()
        .split_last()
        .map_or(&[][..], |(_, parents)| parents);
    ensure_mapping(document, &path)?;
    for (index, segment) in parents.iter().enumerate() {
        path = match segment {
            PathSegment::Key(key) => {
                let next = path.key(key.as_str());
                if !matches!(field.segments().get(index + 1), Some(PathSegment::Index(_))) {
                    ensure_mapping(document, &next)?;
                }
                next
            }
            PathSegment::Index(index) => path.index(*index),
        };
    }
    Ok(())
}

/// Make an empty or null root a mapping with `apiVersion` and `kind`, as
/// kubectl writes a new file. A mapping root stays as it is.
pub(super) fn fill_root(document: &mut YamlDocument) -> Result<(), Refusal> {
    document
        .fill_empty_root(&[
            ("apiVersion", RootValue::Text("v1")),
            ("kind", RootValue::Text("Config")),
        ])
        .map(|_| ())
        .map_err(Refusal::Edit)
}

/// Add an empty mapping at `path` when the key is missing or null. A key
/// with another value stays as it is.
pub(super) fn ensure_mapping(document: &mut YamlDocument, path: &YamlPath) -> Result<(), Refusal> {
    match document.insert_mapping(path) {
        Ok(()) | Err(YamlEditError::KeyExists { .. }) => Ok(()),
        Err(error) => Err(Refusal::Edit(error)),
    }
}

/// Return the value that kubectl reads for `scalar`.
pub(super) fn scalar_value(scalar: &Scalar) -> Value {
    match scalar {
        Scalar::String(text) => Value::String(text.clone()),
        Scalar::Bool(flag) => Value::Bool(*flag),
        Scalar::Integer(number) => Value::Number(number.to_string()),
    }
}

/// Return the value at `path` in `value`, or `None` when the path leads nowhere.
fn value_at<'a>(value: &'a Value, path: &YamlPath) -> Option<&'a Value> {
    path.segments()
        .iter()
        .try_fold(value, |node, segment| match (node, segment) {
            (Value::Mapping(entries), PathSegment::Key(key)) => entries
                .iter()
                .find(|(name, _)| name == key)
                .map(|(_, value)| value),
            (Value::Sequence(items), PathSegment::Index(index)) => items.get(*index),
            _ => None,
        })
}

/// Return the names of the entries of `kind`, by position.
fn entry_names(view: &Config, kind: EntryKind) -> Vec<Option<String>> {
    match kind {
        EntryKind::Cluster => view
            .clusters
            .iter()
            .flatten()
            .map(|entry| entry.name.clone())
            .collect(),
        EntryKind::User => view
            .users
            .iter()
            .flatten()
            .map(|entry| entry.name.clone())
            .collect(),
        EntryKind::Context => view
            .contexts
            .iter()
            .flatten()
            .map(|entry| entry.name.clone())
            .collect(),
    }
}

/// Return true when the view has a list of `kind`, also an empty one.
fn has_list(view: &Config, kind: EntryKind) -> bool {
    match kind {
        EntryKind::Cluster => view.clusters.is_some(),
        EntryKind::User => view.users.is_some(),
        EntryKind::Context => view.contexts.is_some(),
    }
}

/// Return true when exactly one of `names` is `name`.
fn is_unique(names: &[Option<String>], name: &str) -> bool {
    names
        .iter()
        .filter(|other| other.as_deref() == Some(name))
        .count()
        == 1
}

/// Return the paths of the fields that refer to the entry of `kind` with
/// the name `name`: `contexts[].context.cluster` for a cluster,
/// `contexts[].context.user` for a user and `current-context` for a context.
fn references_to(view: &Config, kind: EntryKind, name: &str) -> Vec<YamlPath> {
    if kind == EntryKind::Context {
        return if view.current_context.as_deref() == Some(name) {
            vec![YamlPath::root().key("current-context")]
        } else {
            Vec::new()
        };
    }
    let field = if kind == EntryKind::Cluster {
        "cluster"
    } else {
        "user"
    };
    view.contexts
        .iter()
        .flatten()
        .enumerate()
        .filter_map(|(index, named)| {
            let context = named.context.as_ref()?;
            let target = if kind == EntryKind::Cluster {
                &context.cluster
            } else {
                &context.user
            };
            (target.as_deref() == Some(name)).then(|| {
                EntryRef {
                    kind: EntryKind::Context,
                    index,
                }
                .object_path()
                .key(field)
            })
        })
        .collect()
}
