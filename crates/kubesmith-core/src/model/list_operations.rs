//! Operations on the root fields and on the items of lists inside entries.

use std::fmt;

use super::operations::{
    EntryKind, EntryRef, Expectation, Refusal, ensure_mapping, fill_root, scalar_value,
};
use super::types::{AuthInfo, ExecConfig, NamedExtension, Secret, Value};
use super::{Expected, Kubeconfig};
use crate::yaml::{Scalar, YamlDocument, YamlEditError, YamlPath};

/// A field at the root of a kubeconfig or in its `preferences`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RootField {
    /// `kind`.
    Kind,
    /// `apiVersion`.
    ApiVersion,
    /// `preferences.colors`.
    PreferencesColors,
    /// `extensions` at the root. Only its removal is a root field operation;
    /// its items change with the list operations.
    Extensions,
    /// `preferences.extensions`. Only its removal is a root field operation.
    PreferencesExtensions,
}

impl RootField {
    /// Return the values of the field that kubectl loads, or `None` when
    /// the field takes any value of its type. client-go reads a file as
    /// kind `Config` of version `v1`, and an empty value takes that default
    /// (`tools/clientcmd/loader.go`, `Load`).
    fn allowed_values(self) -> Option<&'static [&'static str]> {
        match self {
            Self::Kind => Some(&["Config", ""]),
            Self::ApiVersion => Some(&["v1", ""]),
            _ => None,
        }
    }

    /// Return the path of the field.
    fn path(self) -> YamlPath {
        let root = YamlPath::root();
        match self {
            Self::Kind => root.key("kind"),
            Self::ApiVersion => root.key("apiVersion"),
            Self::PreferencesColors => root.key("preferences").key("colors"),
            Self::Extensions => root.key("extensions"),
            Self::PreferencesExtensions => root.key("preferences").key("extensions"),
        }
    }
}

/// The owner of an `extensions` list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExtensionOwner {
    /// The root of the kubeconfig.
    Root,
    /// `preferences`.
    Preferences,
    /// The object of an entry, for example `cluster` of a cluster item.
    Entry(EntryRef),
}

/// A list whose items the list operations change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ListRef {
    /// `args` of `exec` of the user at this position. Items are strings.
    ExecArgs {
        /// The position of the user.
        user: usize,
    },
    /// `as-groups` of the user at this position. Items are strings.
    ImpersonateGroups {
        /// The position of the user.
        user: usize,
    },
    /// The list of one key of `as-user-extra` of a user. Items are strings.
    ImpersonateUserExtra {
        /// The position of the user.
        user: usize,
        /// The key in `as-user-extra`.
        key: String,
    },
    /// `env` of `exec` of the user at this position. Items are
    /// [`ItemValue::EnvVar`].
    ExecEnv {
        /// The position of the user.
        user: usize,
    },
    /// An `extensions` list. Items are [`ItemValue::Extension`].
    Extensions(ExtensionOwner),
}

/// The value of a list item.
#[derive(Clone, PartialEq, Eq)]
pub enum ItemValue {
    /// An item of a string list.
    String(String),
    /// An item of `exec.env`.
    EnvVar {
        /// `name`.
        name: String,
        /// `value`.
        value: Secret,
    },
    /// An item of an `extensions` list. The operations set its `name`; an
    /// existing `extension` value stays as it is.
    Extension {
        /// `name`.
        name: String,
    },
}

impl fmt::Debug for ItemValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::String(text) => write!(f, "String(<{} bytes>)", text.len()),
            Self::EnvVar { name, value } => f
                .debug_struct("EnvVar")
                .field("name", name)
                .field("value", value)
                .finish(),
            Self::Extension { name } => f.debug_struct("Extension").field("name", name).finish(),
        }
    }
}

/// The kind of item that a list holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ItemKind {
    String,
    EnvVar,
    Extension,
}

impl ListRef {
    /// Return the kind of item of this list.
    fn item_kind(&self) -> ItemKind {
        match self {
            Self::ExecArgs { .. }
            | Self::ImpersonateGroups { .. }
            | Self::ImpersonateUserExtra { .. } => ItemKind::String,
            Self::ExecEnv { .. } => ItemKind::EnvVar,
            Self::Extensions(_) => ItemKind::Extension,
        }
    }

    /// Return the path that must exist before the list is added, and the
    /// keys from that path to the list.
    fn base_and_keys(&self) -> (YamlPath, Vec<&str>) {
        let user = |index: usize| {
            EntryRef {
                kind: EntryKind::User,
                index,
            }
            .path()
        };
        match self {
            Self::ExecArgs { user: index } => (user(*index), vec!["user", "exec", "args"]),
            Self::ImpersonateGroups { user: index } => (user(*index), vec!["user", "as-groups"]),
            Self::ImpersonateUserExtra { user: index, key } => {
                (user(*index), vec!["user", "as-user-extra", key.as_str()])
            }
            Self::ExecEnv { user: index } => (user(*index), vec!["user", "exec", "env"]),
            Self::Extensions(ExtensionOwner::Root) => (YamlPath::root(), vec!["extensions"]),
            Self::Extensions(ExtensionOwner::Preferences) => {
                (YamlPath::root(), vec!["preferences", "extensions"])
            }
            Self::Extensions(ExtensionOwner::Entry(entry)) => (
                entry.path(),
                vec![entry_object_key(entry.kind), "extensions"],
            ),
        }
    }

    /// Return the path of the list.
    fn path(&self) -> YamlPath {
        let (base, keys) = self.base_and_keys();
        keys.into_iter().fold(base, YamlPath::key)
    }
}

/// Return the key of the object inside an item of `kind`.
fn entry_object_key(kind: EntryKind) -> &'static str {
    match kind {
        EntryKind::Cluster => "cluster",
        EntryKind::User => "user",
        EntryKind::Context => "context",
    }
}

impl Kubeconfig {
    /// Set the root field `field` to `value`.
    pub(super) fn set_root_field(
        &self,
        document: &mut YamlDocument,
        field: RootField,
        value: &Scalar,
    ) -> Result<Vec<Expectation>, Refusal> {
        if matches!(
            field,
            RootField::Extensions | RootField::PreferencesExtensions
        ) {
            return Err(Refusal::WrongType {
                expected: Expected::Sequence,
            });
        }
        fill_root(document)?;
        if let (Some(allowed), Scalar::String(text)) = (field.allowed_values(), value)
            && !allowed.contains(&text.as_str())
        {
            return Err(Refusal::NotAllowed { allowed });
        }
        if field == RootField::PreferencesColors {
            ensure_mapping(document, &YamlPath::root().key("preferences"))?;
        }
        let path = field.path();
        document.set_scalar(&path, value.clone())?;
        Ok(vec![(path, Some(scalar_value(value)))])
    }

    /// Remove the root field `field`.
    pub(super) fn remove_root_field(
        &self,
        document: &mut YamlDocument,
        field: RootField,
    ) -> Result<Vec<Expectation>, Refusal> {
        let path = field.path();
        document.remove(&path)?;
        Ok(vec![(path, None)])
    }

    /// Insert `value` at `index` of `list`. A missing or null list is added.
    pub(super) fn insert_item(
        &self,
        document: &mut YamlDocument,
        list: &ListRef,
        index: usize,
        value: &ItemValue,
    ) -> Result<Vec<Expectation>, Refusal> {
        let labels = self.item_labels(list)?;
        check_item(list, value, labels.as_deref(), None)?;
        let length = labels.as_ref().map_or(0, Vec::len);
        if index > length {
            return Err(Refusal::MissingItem { index });
        }
        match &labels {
            None => {
                if let ListRef::Extensions(ExtensionOwner::Root | ExtensionOwner::Preferences) =
                    list
                {
                    fill_root(document)?;
                }
                add_list(document, list)?;
            }
            // A null value of an `as-user-extra` key reads as an empty list.
            // It becomes a sequence here; an empty sequence stays as it is.
            Some(items) if items.is_empty() => match document.insert_sequence(&list.path()) {
                Ok(()) | Err(YamlEditError::KeyExists { .. }) => {}
                Err(error) => return Err(Refusal::Edit(error)),
            },
            Some(_) => {}
        }
        let path = list.path().index(index);
        match value {
            ItemValue::String(text) => {
                document.insert_scalar(&path, Scalar::String(text.clone()))?
            }
            ItemValue::EnvVar { .. } | ItemValue::Extension { .. } => {
                document.insert_mapping_item(&path)?;
            }
        }
        write_item_fields(document, &path, value)
    }

    /// Set the item at `index` of `list` to `value`.
    pub(super) fn set_item(
        &self,
        document: &mut YamlDocument,
        list: &ListRef,
        index: usize,
        value: &ItemValue,
    ) -> Result<Vec<Expectation>, Refusal> {
        let labels = self.existing_item(list, index)?;
        check_item(list, value, Some(&labels), Some(index))?;
        let path = list.path().index(index);
        if let ItemValue::String(text) = value {
            document.set_scalar(&path, Scalar::String(text.clone()))?;
        }
        write_item_fields(document, &path, value)
    }

    /// Remove the item at `index` of `list`.
    pub(super) fn remove_item(
        &self,
        document: &mut YamlDocument,
        list: &ListRef,
        index: usize,
    ) -> Result<Vec<Expectation>, Refusal> {
        self.existing_item(list, index)?;
        document.remove(&list.path().index(index))?;
        Ok(Vec::new())
    }

    /// Move the item at `from` of `list` to the position `to`.
    pub(super) fn move_item(
        &self,
        document: &mut YamlDocument,
        list: &ListRef,
        from: usize,
        to: usize,
    ) -> Result<Vec<Expectation>, Refusal> {
        self.existing_item(list, from)?;
        self.existing_item(list, to)?;
        document.move_item(&list.path().index(from), to)?;
        Ok(Vec::new())
    }

    /// Return the labels of the items of `list` when an item exists at
    /// `index`: the strings of a string list, the names of an item list.
    fn existing_item(&self, list: &ListRef, index: usize) -> Result<Vec<Option<String>>, Refusal> {
        self.item_labels(list)?
            .filter(|labels| index < labels.len())
            .ok_or(Refusal::MissingItem { index })
    }

    /// Return the labels of the items of `list` by position, or `None` when
    /// the list is missing or null.
    ///
    /// # Errors
    ///
    /// Returns [`Refusal::MissingEntry`] when the entry of the list is missing.
    fn item_labels(&self, list: &ListRef) -> Result<Option<Vec<Option<String>>>, Refusal> {
        let strings = |items: Option<&Vec<String>>| {
            items.map(|items| items.iter().cloned().map(Some).collect())
        };
        let extensions = |items: Option<&Vec<NamedExtension>>| {
            items.map(|items| items.iter().map(|item| item.name.clone()).collect())
        };
        Ok(match list {
            ListRef::ExecArgs { user } => {
                strings(exec(self.user(*user)?).and_then(|exec| exec.args.as_ref()))
            }
            ListRef::ImpersonateGroups { user } => strings(
                self.user(*user)?
                    .and_then(|user| user.impersonate_groups.as_ref()),
            ),
            ListRef::ImpersonateUserExtra { user, key } => strings(
                self.user(*user)?
                    .and_then(|user| user.impersonate_user_extra.as_ref())
                    .and_then(|extra| extra.iter().find(|(name, _)| name == key))
                    .map(|(_, items)| items),
            ),
            ListRef::ExecEnv { user } => exec(self.user(*user)?)
                .and_then(|exec| exec.env.as_ref())
                .map(|items| items.iter().map(|item| item.name.clone()).collect()),
            ListRef::Extensions(ExtensionOwner::Root) => extensions(self.view.extensions.as_ref()),
            ListRef::Extensions(ExtensionOwner::Preferences) => extensions(
                self.view
                    .preferences
                    .as_ref()
                    .and_then(|preferences| preferences.extensions.as_ref()),
            ),
            ListRef::Extensions(ExtensionOwner::Entry(entry)) => {
                extensions(self.entry_extensions(*entry)?)
            }
        })
    }

    /// Return the object of the user at `index`, or `None` when it has none.
    fn user(&self, index: usize) -> Result<Option<&AuthInfo>, Refusal> {
        let users = self.view.users.as_deref().unwrap_or_default();
        let named = users.get(index).ok_or(Refusal::MissingEntry(EntryRef {
            kind: EntryKind::User,
            index,
        }))?;
        Ok(named.user.as_ref())
    }

    /// Return the `extensions` of the object of `entry`.
    fn entry_extensions(&self, entry: EntryRef) -> Result<Option<&Vec<NamedExtension>>, Refusal> {
        let missing = Refusal::MissingEntry(entry);
        let view = &self.view;
        Ok(match entry.kind {
            EntryKind::Cluster => view
                .clusters
                .as_deref()
                .unwrap_or_default()
                .get(entry.index)
                .ok_or(missing)?
                .cluster
                .as_ref()
                .and_then(|cluster| cluster.extensions.as_ref()),
            EntryKind::User => self
                .user(entry.index)?
                .and_then(|user| user.extensions.as_ref()),
            EntryKind::Context => view
                .contexts
                .as_deref()
                .unwrap_or_default()
                .get(entry.index)
                .ok_or(missing)?
                .context
                .as_ref()
                .and_then(|context| context.extensions.as_ref()),
        })
    }
}

/// Return the `exec` of `user`, if any.
fn exec(user: Option<&AuthInfo>) -> Option<&ExecConfig> {
    user.and_then(|user| user.exec.as_ref())
}

/// Check that `value` fits `list`. `labels` are the labels of the items;
/// the item at `replaced` is the item that `value` replaces.
fn check_item(
    list: &ListRef,
    value: &ItemValue,
    labels: Option<&[Option<String>]>,
    replaced: Option<usize>,
) -> Result<(), Refusal> {
    let expected = match (list.item_kind(), value) {
        (ItemKind::String, ItemValue::String(_)) => return Ok(()),
        (ItemKind::EnvVar, ItemValue::EnvVar { name, .. }) => {
            return if name.is_empty() {
                Err(Refusal::EmptyName)
            } else {
                Ok(())
            };
        }
        (ItemKind::Extension, ItemValue::Extension { name }) => {
            if name.is_empty() {
                return Err(Refusal::EmptyName);
            }
            // kubectl refuses a file with two extensions of one name.
            let other = labels
                .unwrap_or_default()
                .iter()
                .enumerate()
                .find(|(index, label)| {
                    Some(*index) != replaced && label.as_deref() == Some(name.as_str())
                });
            return match other {
                Some((index, _)) => Err(Refusal::ItemNameInUse { index }),
                None => Ok(()),
            };
        }
        (ItemKind::String, _) => Expected::String,
        (ItemKind::EnvVar | ItemKind::Extension, _) => Expected::Mapping,
    };
    Err(Refusal::WrongType { expected })
}

/// Add the missing or null `list` and the mappings that hold it.
fn add_list(document: &mut YamlDocument, list: &ListRef) -> Result<(), Refusal> {
    let (mut path, keys) = list.base_and_keys();
    let Some((last, parents)) = keys.split_last() else {
        return Ok(());
    };
    for key in parents {
        path = path.key(*key);
        ensure_mapping(document, &path)?;
    }
    match document.insert_sequence(&path.key(*last)) {
        Ok(()) => Ok(()),
        Err(YamlEditError::KeyExists { .. }) => Err(Refusal::WrongType {
            expected: Expected::Sequence,
        }),
        Err(error) => Err(Refusal::Edit(error)),
    }
}

/// Write the fields of an item list value into the item at `path` and
/// return what kubectl must read afterwards.
fn write_item_fields(
    document: &mut YamlDocument,
    path: &YamlPath,
    value: &ItemValue,
) -> Result<Vec<Expectation>, Refusal> {
    let string = |text: &str| Some(Value::String(text.to_owned()));
    Ok(match value {
        ItemValue::String(text) => vec![(path.clone(), string(text))],
        ItemValue::EnvVar { name, value } => {
            let name_path = path.clone().key("name");
            let value_path = path.clone().key("value");
            document.set_scalar(&name_path, Scalar::String(name.clone()))?;
            document.set_scalar(&value_path, Scalar::String(value.expose().to_owned()))?;
            vec![
                (name_path, string(name)),
                (value_path, string(value.expose())),
            ]
        }
        ItemValue::Extension { name } => {
            let name_path = path.clone().key("name");
            document.set_scalar(&name_path, Scalar::String(name.clone()))?;
            vec![(name_path, string(name))]
        }
    })
}
