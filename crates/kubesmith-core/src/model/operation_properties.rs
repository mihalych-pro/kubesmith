//! Property tests: random operations on generated kubeconfigs keep unknown
//! keys, comments and untouched lines, a refused operation changes nothing,
//! and undo and redo give back each text byte for byte.

use proptest::prelude::*;

use super::{
    EntryKind, EntryRef, ExtensionOwner, History, ItemValue, Kubeconfig, ListRef, Operation,
    RootField, Secret,
};
use crate::yaml::{Scalar, YamlPath};

const KINDS: [EntryKind; 3] = [EntryKind::Cluster, EntryKind::User, EntryKind::Context];

/// A generated entry.
#[derive(Debug, Clone)]
struct GeneratedEntry {
    name: String,
    unknown_keys: usize,
    with_comments: bool,
    /// Number of `args` items of a user, each with a comment.
    args: usize,
    /// Number of `env` items of a user, each with an unknown key.
    env: usize,
    /// Number of `as-groups` items of a user.
    groups: usize,
}

/// A generated kubeconfig.
#[derive(Debug, Clone)]
struct Generated {
    clusters: Vec<GeneratedEntry>,
    users: Vec<GeneratedEntry>,
    contexts: Vec<(GeneratedEntry, usize, usize)>,
    root_unknown_keys: usize,
    root_extensions: usize,
    with_preferences: bool,
    current_context: Option<usize>,
}

/// The markers of one entry: unknown keys and comments of its object, of
/// its `env` items and of its `args` items.
#[derive(Debug, Clone, Default)]
struct EntryMarkers {
    own: Vec<String>,
    env: Vec<Vec<String>>,
    args: Vec<Option<String>>,
}

/// Every marker of the text, by the container that holds it.
#[derive(Debug, Clone)]
struct Markers {
    entries: [Vec<EntryMarkers>; 3],
    root: Vec<String>,
    root_extensions: Vec<Vec<String>>,
}

impl Markers {
    /// Return every marker once per container that holds it.
    fn all(&self) -> Vec<&String> {
        let mut all: Vec<&String> = self.root.iter().collect();
        all.extend(self.root_extensions.iter().flatten());
        for entry in self.entries.iter().flatten() {
            all.extend(&entry.own);
            all.extend(entry.env.iter().flatten());
            all.extend(entry.args.iter().flatten());
        }
        all
    }
}

/// Writes markers: `keep-kNNN` for the value of an unknown key and
/// `note-nNNN` for a comment.
#[derive(Default)]
struct MarkerWriter {
    counter: usize,
}

impl MarkerWriter {
    fn next(&mut self, prefix: char) -> String {
        self.counter += 1;
        format!("{prefix}{:03}", self.counter)
    }

    /// Write `count` unknown keys at `indent`; return their markers.
    fn unknown(
        &mut self,
        count: usize,
        indent: &str,
        comments: bool,
        out: &mut String,
    ) -> Vec<String> {
        let mut markers = Vec::new();
        for _ in 0..count {
            let marker = self.next('k');
            out.push_str(&format!("{indent}x-{marker}: keep-{marker}"));
            if comments {
                let note = self.next('n');
                out.push_str(&format!(" # note-{note}"));
                markers.push(format!("note-{note}"));
            }
            out.push('\n');
            markers.push(format!("keep-{marker}"));
        }
        markers
    }
}

impl Generated {
    fn emit(&self) -> (String, Markers) {
        let mut writer = MarkerWriter::default();
        let mut text = String::from("apiVersion: v1\nkind: Config\n");
        if self.with_preferences {
            text.push_str("preferences:\n  colors: true\n");
        }
        let root = writer.unknown(self.root_unknown_keys, "", true, &mut text);
        let mut entries: [Vec<EntryMarkers>; 3] = [Vec::new(), Vec::new(), Vec::new()];

        text.push_str(if self.clusters.is_empty() {
            "clusters: []\n"
        } else {
            "clusters:\n"
        });
        for entry in &self.clusters {
            text.push_str(&format!("- name: {}\n  cluster:\n", entry.name));
            text.push_str(&format!(
                "    server: https://{}.example.invalid\n",
                entry.name
            ));
            let own = writer.unknown(entry.unknown_keys, "    ", entry.with_comments, &mut text);
            entries[0].push(EntryMarkers {
                own,
                ..EntryMarkers::default()
            });
        }
        text.push_str(if self.users.is_empty() {
            "users: []\n"
        } else {
            "users:\n"
        });
        for entry in &self.users {
            text.push_str(&format!("- name: {}\n  user:\n", entry.name));
            text.push_str(&format!("    token: token-{}\n", entry.name));
            let own = writer.unknown(entry.unknown_keys, "    ", entry.with_comments, &mut text);
            if entry.groups > 0 {
                text.push_str("    as-groups:\n");
                for group in 0..entry.groups {
                    text.push_str(&format!("    - group-{group}\n"));
                }
            }
            let mut markers = EntryMarkers {
                own,
                ..EntryMarkers::default()
            };
            if entry.args > 0 || entry.env > 0 {
                text.push_str("    exec:\n      command: fictional-login\n");
            }
            if entry.args > 0 {
                text.push_str("      args:\n");
                for arg in 0..entry.args {
                    let note = writer.next('n');
                    text.push_str(&format!("      - arg-{arg} # note-{note}\n"));
                    markers.args.push(Some(format!("note-{note}")));
                }
            }
            if entry.env > 0 {
                text.push_str("      env:\n");
                for variable in 0..entry.env {
                    text.push_str(&format!(
                        "      - name: E{variable}\n        value: v{variable}\n"
                    ));
                    markers
                        .env
                        .push(writer.unknown(1, "        ", false, &mut text));
                }
            }
            entries[1].push(markers);
        }
        text.push_str(if self.contexts.is_empty() {
            "contexts: []\n"
        } else {
            "contexts:\n"
        });
        for (entry, cluster, user) in &self.contexts {
            text.push_str(&format!("- name: {}\n  context:\n", entry.name));
            text.push_str(&format!(
                "    cluster: {}\n",
                reference(&self.clusters, *cluster)
            ));
            text.push_str(&format!("    user: {}\n", reference(&self.users, *user)));
            let own = writer.unknown(entry.unknown_keys, "    ", entry.with_comments, &mut text);
            entries[2].push(EntryMarkers {
                own,
                ..EntryMarkers::default()
            });
        }
        if let Some(index) = self.current_context {
            let name = self
                .contexts
                .get(index)
                .map_or("missing", |(entry, _, _)| entry.name.as_str());
            text.push_str(&format!("current-context: {name}\n"));
        }
        let mut root_extensions = Vec::new();
        if self.root_extensions > 0 {
            text.push_str("extensions:\n");
            for extension in 0..self.root_extensions {
                text.push_str(&format!(
                    "- name: ext-{extension}\n  extension: {{n: {extension}}}\n"
                ));
                root_extensions.push(writer.unknown(1, "  ", false, &mut text));
            }
        }
        let markers = Markers {
            entries,
            root,
            root_extensions,
        };
        (text, markers)
    }
}

/// Return the name of the entry at `index`, or a name that no entry has.
fn reference(entries: &[GeneratedEntry], index: usize) -> &str {
    entries
        .get(index)
        .map_or("missing", |entry| entry.name.as_str())
}

fn entry(prefix: &'static str) -> impl Strategy<Value = GeneratedEntry> {
    (
        0..3_usize,
        0..3_usize,
        any::<bool>(),
        0..3_usize,
        0..3_usize,
        0..3_usize,
    )
        .prop_map(
            move |(name, unknown_keys, with_comments, args, env, groups)| GeneratedEntry {
                name: format!("{prefix}{name}"),
                unknown_keys,
                with_comments,
                args,
                env,
                groups,
            },
        )
}

fn generated() -> impl Strategy<Value = Generated> {
    (
        prop::collection::vec(entry("c"), 0..4),
        prop::collection::vec(entry("u"), 1..4),
        prop::collection::vec((entry("x"), 0..5_usize, 0..5_usize), 0..4),
        0..3_usize,
        0..3_usize,
        any::<bool>(),
        prop::option::of(0..4_usize),
    )
        .prop_map(
            |(
                clusters,
                users,
                contexts,
                root_unknown_keys,
                root_extensions,
                with_preferences,
                current_context,
            )| {
                Generated {
                    clusters,
                    users,
                    contexts,
                    root_unknown_keys,
                    root_extensions,
                    with_preferences,
                    current_context,
                }
            },
        )
}

fn kind() -> impl Strategy<Value = EntryKind> {
    prop::sample::select(KINDS.to_vec())
}

fn entry_ref() -> impl Strategy<Value = EntryRef> {
    (kind(), 0..5_usize).prop_map(|(kind, index)| EntryRef { kind, index })
}

fn name() -> impl Strategy<Value = String> {
    prop::sample::select(vec!["c0", "c1", "u0", "x0", "x1", "new-a", "new-b", ""])
        .prop_map(str::to_owned)
}

fn field() -> impl Strategy<Value = YamlPath> {
    prop::sample::select(vec![
        "server",
        "proxy-url",
        "insecure-skip-tls-verify",
        "token",
        "exec.command",
        "namespace",
        "cluster",
        "user",
    ])
    .prop_map(|path| path.split('.').fold(YamlPath::root(), YamlPath::key))
}

fn value() -> impl Strategy<Value = Scalar> {
    prop_oneof![
        prop::sample::select(vec![
            "c1",
            "u0",
            "yes",
            "0755",
            "https://n.example.invalid",
            "a b",
            "v1"
        ])
        .prop_map(|text| Scalar::String(text.to_owned())),
        any::<bool>().prop_map(Scalar::Bool),
    ]
}

fn root_field() -> impl Strategy<Value = RootField> {
    prop::sample::select(vec![
        RootField::Kind,
        RootField::ApiVersion,
        RootField::PreferencesColors,
        RootField::Extensions,
        RootField::PreferencesExtensions,
    ])
}

fn list() -> impl Strategy<Value = ListRef> {
    prop_oneof![
        (0..3_usize).prop_map(|user| ListRef::ExecArgs { user }),
        (0..3_usize).prop_map(|user| ListRef::ImpersonateGroups { user }),
        (0..3_usize, prop::sample::select(vec!["scopes", "teams"])).prop_map(|(user, key)| {
            ListRef::ImpersonateUserExtra {
                user,
                key: key.to_owned(),
            }
        }),
        (0..3_usize).prop_map(|user| ListRef::ExecEnv { user }),
        Just(ListRef::Extensions(ExtensionOwner::Root)),
        Just(ListRef::Extensions(ExtensionOwner::Preferences)),
        entry_ref().prop_map(|entry| ListRef::Extensions(ExtensionOwner::Entry(entry))),
    ]
}

fn string_item() -> impl Strategy<Value = ItemValue> {
    prop::sample::select(vec!["--flag", "yes", "0755", "plain", "a: b"])
        .prop_map(|text| ItemValue::String(text.to_owned()))
}

fn env_item() -> impl Strategy<Value = ItemValue> {
    (
        prop::sample::select(vec!["E0", "E9", ""]),
        prop::sample::select(vec!["v", "true", "secret-1"]),
    )
        .prop_map(|(name, value)| ItemValue::EnvVar {
            name: name.to_owned(),
            value: Secret::new(value),
        })
}

fn extension_item() -> impl Strategy<Value = ItemValue> {
    prop::sample::select(vec!["ext-0", "ext-9", "ext-8", ""]).prop_map(|name| {
        ItemValue::Extension {
            name: name.to_owned(),
        }
    })
}

/// Return an item for `list`: mostly of the kind of the list, sometimes of
/// another kind.
fn item_value(list: &ListRef) -> BoxedStrategy<ItemValue> {
    let fitting = match list {
        ListRef::ExecEnv { .. } => env_item().boxed(),
        ListRef::Extensions(_) => extension_item().boxed(),
        _ => string_item().boxed(),
    };
    prop_oneof![
        8 => fitting,
        1 => string_item(),
        1 => env_item(),
        1 => extension_item(),
    ]
    .boxed()
}

/// Return a list with a position and an item for it.
fn list_item() -> impl Strategy<Value = (ListRef, usize, ItemValue)> {
    list().prop_flat_map(|list| {
        let value = item_value(&list);
        (Just(list), 0..4_usize, value)
    })
}

fn operation() -> impl Strategy<Value = Operation> {
    prop_oneof![
        1 => (entry_ref(), field(), value()).prop_map(|(entry, field, value)| Operation::SetField {
            entry,
            field,
            value
        }),
        1 => (entry_ref(), field()).prop_map(|(entry, field)| Operation::RemoveField { entry, field }),
        1 => (kind(), name()).prop_map(|(kind, name)| Operation::AddEntry { kind, name }),
        1 => (entry_ref(), name()).prop_map(|(entry, name)| Operation::DuplicateEntry { entry, name }),
        1 => (entry_ref(), any::<bool>())
            .prop_map(|(entry, confirmed)| Operation::RemoveEntry { entry, confirmed }),
        1 => (entry_ref(), name()).prop_map(|(entry, to)| Operation::RenameEntry { entry, to }),
        1 => prop::option::of(0..5_usize).prop_map(|context| Operation::SetCurrentContext { context }),
        1 => (root_field(), value()).prop_map(|(field, value)| Operation::SetRootField { field, value }),
        1 => root_field().prop_map(|field| Operation::RemoveRootField { field }),
        2 => list_item().prop_map(|(list, index, value)| Operation::InsertItem {
            list,
            index,
            value
        }),
        2 => (list(), 0..3_usize).prop_map(|(list, index)| Operation::RemoveItem { list, index }),
        2 => (list(), 0..3_usize, 0..3_usize).prop_map(|(list, from, to)| Operation::MoveItem {
            list,
            from,
            to
        }),
        2 => list_item().prop_map(|(list, index, value)| Operation::SetItem {
            list,
            index,
            value
        }),
    ]
}

fn kind_position(kind: EntryKind) -> usize {
    match kind {
        EntryKind::Cluster => 0,
        EntryKind::User => 1,
        EntryKind::Context => 2,
    }
}

/// Return the line numbers of the item at `index` of the root list `key`,
/// or an empty range.
fn item_range(lines: &[&str], key: &str, index: usize) -> std::ops::Range<usize> {
    let header = format!("{key}:");
    let Some(start) = lines.iter().position(|line| line.starts_with(&header)) else {
        return 0..0;
    };
    let mut items: Vec<std::ops::Range<usize>> = Vec::new();
    let mut dash_indent = None;
    for (number, line) in lines.iter().enumerate().skip(start + 1) {
        let indent = line.len() - line.trim_start().len();
        if indent == 0 && !line.starts_with("- ") {
            break;
        }
        let starts_item =
            line.trim_start().starts_with("- ") && *dash_indent.get_or_insert(indent) == indent;
        if starts_item {
            items.push(number..number + 1);
        } else if let Some(item) = items.last_mut() {
            item.end = number + 1;
        }
    }
    items.into_iter().nth(index).unwrap_or(0..0)
}

/// Return the lines of `text` without the lines of the item `entry`.
fn without_item(text: &str, entry: EntryRef) -> Vec<&str> {
    let key = match entry.kind {
        EntryKind::Cluster => "clusters",
        EntryKind::User => "users",
        EntryKind::Context => "contexts",
    };
    let mut lines: Vec<&str> = text.lines().collect();
    let range = item_range(&lines, key, entry.index);
    lines.drain(range);
    lines
}

/// Return the lines of `text` without the root key `key` and its block.
fn without_root_key<'a>(text: &'a str, key: &str) -> Vec<&'a str> {
    let header = format!("{key}:");
    let mut inside = false;
    text.lines()
        .filter(|line| {
            if line.starts_with(&header) {
                inside = true;
                return false;
            }
            if inside && (line.starts_with(' ') || line.starts_with("- ")) {
                return false;
            }
            inside = false;
            true
        })
        .collect()
}

/// Return the lines that an operation may change: the lines of the text
/// without the block of the entry or root key that the operation edits.
fn untouched<'a>(text: &'a str, operation: &Operation) -> Option<Vec<&'a str>> {
    let user = |index: usize| EntryRef {
        kind: EntryKind::User,
        index,
    };
    match operation {
        Operation::SetField { entry, .. } | Operation::RemoveField { entry, .. } => {
            Some(without_item(text, *entry))
        }
        Operation::SetRootField { field, .. } | Operation::RemoveRootField { field } => {
            Some(match field {
                RootField::Kind => without_root_key(text, "kind"),
                RootField::ApiVersion => without_root_key(text, "apiVersion"),
                RootField::Extensions => without_root_key(text, "extensions"),
                RootField::PreferencesColors | RootField::PreferencesExtensions => {
                    without_root_key(text, "preferences")
                }
            })
        }
        Operation::InsertItem { list, .. }
        | Operation::RemoveItem { list, .. }
        | Operation::MoveItem { list, .. }
        | Operation::SetItem { list, .. } => Some(match list {
            ListRef::ExecArgs { user: index }
            | ListRef::ImpersonateGroups { user: index }
            | ListRef::ImpersonateUserExtra { user: index, .. }
            | ListRef::ExecEnv { user: index } => without_item(text, user(*index)),
            ListRef::Extensions(ExtensionOwner::Root) => without_root_key(text, "extensions"),
            ListRef::Extensions(ExtensionOwner::Preferences) => {
                without_root_key(text, "preferences")
            }
            ListRef::Extensions(ExtensionOwner::Entry(entry)) => without_item(text, *entry),
        }),
        Operation::SetCurrentContext { .. } => Some(without_root_key(text, "current-context")),
        _ => None,
    }
}

/// Move the item at `from` of `items` to `to`.
fn move_in<T>(items: &mut Vec<T>, from: usize, to: usize) {
    let item = items.remove(from);
    items.insert(to, item);
}

/// Update the markers after the successful `operation`.
fn track(markers: &mut Markers, operation: &Operation) {
    match operation {
        Operation::AddEntry { kind, .. } => {
            markers.entries[kind_position(*kind)].push(EntryMarkers::default())
        }
        Operation::DuplicateEntry { entry, .. } => {
            let list = &mut markers.entries[kind_position(entry.kind)];
            let copy = list[entry.index].clone();
            list.push(copy);
        }
        Operation::RemoveEntry { entry, .. } => {
            markers.entries[kind_position(entry.kind)].remove(entry.index);
        }
        Operation::RemoveRootField {
            field: RootField::Extensions,
        } => markers.root_extensions.clear(),
        Operation::InsertItem { list, index, .. } => match list {
            ListRef::ExecArgs { user } => markers.entries[1][*user].args.insert(*index, None),
            ListRef::ExecEnv { user } => markers.entries[1][*user].env.insert(*index, Vec::new()),
            ListRef::Extensions(ExtensionOwner::Root) => {
                markers.root_extensions.insert(*index, Vec::new())
            }
            _ => {}
        },
        Operation::RemoveItem { list, index } => match list {
            ListRef::ExecArgs { user } => {
                markers.entries[1][*user].args.remove(*index);
            }
            ListRef::ExecEnv { user } => {
                markers.entries[1][*user].env.remove(*index);
            }
            ListRef::Extensions(ExtensionOwner::Root) => {
                markers.root_extensions.remove(*index);
            }
            _ => {}
        },
        Operation::MoveItem { list, from, to } => match list {
            ListRef::ExecArgs { user } => move_in(&mut markers.entries[1][*user].args, *from, *to),
            ListRef::ExecEnv { user } => move_in(&mut markers.entries[1][*user].env, *from, *to),
            ListRef::Extensions(ExtensionOwner::Root) => {
                move_in(&mut markers.root_extensions, *from, *to)
            }
            _ => {}
        },
        _ => {}
    }
}

/// Check every marker against the text and the extras of `model`.
fn check_markers(model: &Kubeconfig, markers: &Markers) -> Result<(), TestCaseError> {
    let text = model.document().render();
    let all = markers.all();
    for marker in &all {
        let expected = all.iter().filter(|other| other == &marker).count();
        let found = text.matches(marker.as_str()).count();
        prop_assert_eq!(found, expected, "{}\n{}", marker, text);
    }
    let unknown_keys = all
        .iter()
        .filter(|marker| marker.starts_with("keep-"))
        .count();
    prop_assert_eq!(model.extras().len(), unknown_keys, "{}", text);
    Ok(())
}

/// The number of cases when `PROPTEST_CASES` does not set one.
const DEFAULT_CASES: u32 = 128;

/// Return the configuration of the property test: the number of cases of
/// `cases_variable`, the value of `PROPTEST_CASES`, or [`DEFAULT_CASES`].
fn property_config(cases_variable: Option<&str>) -> ProptestConfig {
    let cases = cases_variable
        .and_then(|value| value.parse().ok())
        .unwrap_or(DEFAULT_CASES);
    ProptestConfig::with_cases(cases)
}

proptest! {
    #![proptest_config(property_config(std::env::var("PROPTEST_CASES").ok().as_deref()))]

    #[test]
    fn operations_keep_unknown_keys_and_undo_and_redo_restore_every_text(
        generated in generated(),
        operations in prop::collection::vec(operation(), 1..10),
    ) {
        let (text, mut markers) = generated.emit();
        let model = Kubeconfig::parse(&text).expect("generated text parses");
        prop_assert_eq!(model.problems(), []);
        check_markers(&model, &markers)?;
        let mut history = History::new(model, 100);
        let mut texts = vec![text.clone()];

        for operation in &operations {
            let before = history.model().document().render();
            if history.apply(operation).is_err() {
                // A refused operation changes nothing.
                prop_assert_eq!(history.model().document().render(), before.as_str());
                continue;
            }
            let after = history.model().document().render();
            if let Some(expected) = untouched(&before, operation) {
                prop_assert_eq!(expected, untouched(&after, operation).unwrap_or_default());
            }
            if let Operation::RenameEntry { .. } = operation {
                // Only lines change, none are added or removed.
                prop_assert_eq!(before.lines().count(), after.lines().count());
            }
            track(&mut markers, operation);
            check_markers(history.model(), &markers)?;
            if after != before {
                texts.push(after);
            }
        }

        prop_assert_eq!(history.is_changed(), history.model().document().render() != text);
        for expected in texts.iter().rev().skip(1) {
            prop_assert!(history.undo().expect("undo reads"));
            prop_assert_eq!(&history.model().document().render(), expected);
        }
        prop_assert!(!history.undo().expect("undo reads"));
        prop_assert!(!history.is_changed());
        for expected in texts.iter().skip(1) {
            prop_assert!(history.redo().expect("redo reads"));
            prop_assert_eq!(&history.model().document().render(), expected);
        }
        prop_assert!(!history.redo().expect("redo reads"));
    }
}
