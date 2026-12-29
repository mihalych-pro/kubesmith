//! Safe names from the typed view and its read report.

use super::{Config, Expected, TypeProblem, Value};
use crate::yaml::YamlPath;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NameState {
    Present,
    Missing,
    InvalidType,
    InvalidEntry,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameRow {
    pub index: usize,
    pub name: Option<String>,
    pub state: NameState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NamesUnavailable {
    NonMappingRoot,
    WrongCollectionType,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NameCollection {
    Available { rows: Vec<NameRow> },
    Unavailable { reason: NamesUnavailable },
}

impl NameCollection {
    pub fn count(&self) -> Option<usize> {
        match self {
            Self::Available { rows } => Some(rows.len()),
            Self::Unavailable { .. } => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CurrentContext {
    Unset,
    Set { name: String },
    Unavailable,
}

/// Literal names only. This contains no entity bodies or unknown fields.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NameSummary {
    pub clusters: NameCollection,
    pub users: NameCollection,
    pub contexts: NameCollection,
    pub current_context: CurrentContext,
}

impl NameSummary {
    pub(super) fn read(view: &Config, problems: &[TypeProblem], value: &Value) -> Self {
        let Value::Mapping(fields) = value else {
            let unavailable = NameCollection::Unavailable {
                reason: NamesUnavailable::NonMappingRoot,
            };
            return Self {
                clusters: unavailable.clone(),
                users: unavailable.clone(),
                contexts: unavailable,
                current_context: CurrentContext::Unavailable,
            };
        };
        let collection = |key: &str, names: Vec<Option<&str>>| {
            let path = YamlPath::root().key(key);
            if wrong(problems, &path, Expected::Sequence) {
                return NameCollection::Unavailable {
                    reason: NamesUnavailable::WrongCollectionType,
                };
            }
            // The expanded value also identifies null and aliased items.
            let items = fields.iter().find_map(|(name, value)| {
                if name == key
                    && let Value::Sequence(items) = value
                {
                    return Some(items.as_slice());
                }
                None
            });
            let rows = names
                .into_iter()
                .enumerate()
                .map(|(index, name)| {
                    let item_path = path.clone().index(index);
                    let state = if !items
                        .and_then(|items| items.get(index))
                        .is_some_and(|item| matches!(item, Value::Mapping(_)))
                    {
                        NameState::InvalidEntry
                    } else if wrong(problems, &item_path.key("name"), Expected::String) {
                        NameState::InvalidType
                    } else if name.is_some() {
                        NameState::Present
                    } else {
                        NameState::Missing
                    };
                    NameRow {
                        index,
                        name: name.map(str::to_owned),
                        state,
                    }
                })
                .collect();
            NameCollection::Available { rows }
        };
        let current_context = if wrong(
            problems,
            &YamlPath::root().key("current-context"),
            Expected::String,
        ) {
            CurrentContext::Unavailable
        } else {
            match view.current_context.as_deref() {
                Some(name) if !name.is_empty() => CurrentContext::Set {
                    name: name.to_owned(),
                },
                _ => CurrentContext::Unset,
            }
        };
        Self {
            clusters: collection(
                "clusters",
                view.clusters
                    .iter()
                    .flatten()
                    .map(|row| row.name.as_deref())
                    .collect(),
            ),
            users: collection(
                "users",
                view.users
                    .iter()
                    .flatten()
                    .map(|row| row.name.as_deref())
                    .collect(),
            ),
            contexts: collection(
                "contexts",
                view.contexts
                    .iter()
                    .flatten()
                    .map(|row| row.name.as_deref())
                    .collect(),
            ),
            current_context,
        }
    }
}

fn wrong(problems: &[TypeProblem], path: &YamlPath, expected: Expected) -> bool {
    problems
        .iter()
        .any(|problem| problem.path == *path && problem.expected == expected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{EntryKind, EntryRef, Kubeconfig, Operation};

    #[test]
    fn name_projection_preserves_positions_duplicates_and_all_name_states() {
        let model = Kubeconfig::parse("users:\n- name: duplicate\n- name: duplicate\n- 42\n- null\n- {}\n- name: null\n- name: 7\n- name: ''\n").unwrap();
        let NameCollection::Available { rows } = &model.names().users else {
            panic!("available users")
        };
        assert_eq!(
            rows.iter().map(|row| row.index).collect::<Vec<_>>(),
            (0..8).collect::<Vec<_>>()
        );
        assert_eq!(
            rows.iter().map(|row| row.state).collect::<Vec<_>>(),
            vec![
                NameState::Present,
                NameState::Present,
                NameState::InvalidEntry,
                NameState::InvalidEntry,
                NameState::Missing,
                NameState::Missing,
                NameState::InvalidType,
                NameState::Present
            ]
        );
        assert_eq!(rows[0].name, rows[1].name);
        assert_eq!(rows[7].name.as_deref(), Some(""));
        assert!(rows[2..7].iter().all(|row| row.name.is_none()));
    }

    #[test]
    fn name_projection_distinguishes_empty_wrong_type_and_nonmapping() {
        let model = Kubeconfig::parse(
            "clusters: null\nusers: false\ncontexts: [{name: c}]\ncurrent-context: dangling\n",
        )
        .unwrap();
        assert_eq!(model.names().clusters.count(), Some(0));
        assert_eq!(model.names().users.count(), None);
        assert_eq!(model.names().contexts.count(), Some(1));
        assert_eq!(
            model.names().current_context,
            CurrentContext::Set {
                name: "dangling".into()
            }
        );
        assert_eq!(
            Kubeconfig::parse("{}").unwrap().names().users.count(),
            Some(0)
        );
        for text in ["", "null", "[]", "42"] {
            let model = Kubeconfig::parse(text).unwrap();
            assert_eq!(
                model.names().users,
                NameCollection::Unavailable {
                    reason: NamesUnavailable::NonMappingRoot
                }
            );
            assert_eq!(model.names().current_context, CurrentContext::Unavailable);
        }
        for text in ["{}", "current-context: null", "current-context: ''"] {
            assert_eq!(
                Kubeconfig::parse(text).unwrap().names().current_context,
                CurrentContext::Unset
            );
        }
        assert_eq!(
            Kubeconfig::parse("current-context: 42")
                .unwrap()
                .names()
                .current_context,
            CurrentContext::Unavailable
        );
    }

    #[test]
    fn name_projection_handles_aliases_and_tracks_model_operations() {
        let mut model = Kubeconfig::parse(
            "users: [ &entry {name: literal}, *entry, &nothing null, *nothing ]\n",
        )
        .unwrap();
        let NameCollection::Available { rows } = &model.names().users else {
            panic!("available users")
        };
        assert_eq!(
            rows.iter().map(|row| row.state).collect::<Vec<_>>(),
            vec![
                NameState::Present,
                NameState::Present,
                NameState::InvalidEntry,
                NameState::InvalidEntry
            ]
        );
        assert_eq!(rows[1].name.as_deref(), Some("literal"));
        model = Kubeconfig::parse("users: [{name: old, user: {token: fictional}}]").unwrap();
        model
            .apply(&Operation::RenameEntry {
                entry: EntryRef {
                    kind: EntryKind::User,
                    index: 0,
                },
                to: "new".into(),
            })
            .unwrap();
        let NameCollection::Available { rows } = &model.names().users else {
            panic!("available users")
        };
        assert_eq!(rows[0].name.as_deref(), Some("new"));
        assert!(!format!("{:?}", model.names()).contains("fictional"));
    }
}
