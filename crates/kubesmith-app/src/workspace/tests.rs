use super::*;
use document::Content;
use kubesmith_core::cli::{CliPath, CliPaths, CommonArgs};
use kubesmith_core::model::{EntryKind, EntryRef, Operation};
use kubesmith_core::settings::{self, Key, Overrides, Platform, SearchEnv};
use std::fs;

pub(super) const CONFIG: &str = "apiVersion: v1\nkind: Config\nusers: [{name: reader, user: {}}]\n";
pub(super) const KEY_DATA: &str = "LS0tLS1CRUdJTiBQUklWQVRFIEtFWS0tLS0tCk1JR0hBZ0VBTUJNR0J5cUdTTTQ5QWdFR0NDcUdTTTQ5QXdFSEJHMHdhd0lCQVFRZ0Fxb28yL0hqZ3pLQi9YQkUKakwwRlU1WGt1eXU0cVlFZXNaWFl4NkRabUZPaFJBTkNBQVJYUzZ6REFyY2xQdG8ybXJBR2xldnRRQk5uOHFOQwpqVmFESnZZdE5KNExZQ0xVQ0VHeWJhRVo0R2RlWGhwTTVEc2lGNW1JWGsvdnRZTW8rMTVnRm9iNgotLS0tLUVORCBQUklWQVRFIEtFWS0tLS0tCg==";
pub(super) const NOW: UnixTime = UnixTime(1_796_900_000);

pub(super) struct Folder(PathBuf);
impl Folder {
    pub(super) fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "kubesmith-workspace-{}-{stamp}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    pub(super) fn path(&self, relative: &str) -> PathBuf {
        self.0.join(relative)
    }
    pub(super) fn write(&self, relative: &str, text: impl AsRef<[u8]>) -> PathBuf {
        let path = self.path(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }
    pub(super) fn env(&self) -> SearchEnv {
        SearchEnv {
            home: Some(self.path("home")),
            executable: Some(self.path("bin/kubesmith")),
            xdg_config_dirs: Some(self.path("xdg").into_os_string()),
            system_folder: Some(self.path("etc")),
            ..SearchEnv::new(Platform::Unix)
        }
    }
    pub(super) fn inputs(&self) -> LocalInputs {
        LocalInputs {
            home: Some(self.path("home")),
            ..LocalInputs::default()
        }
    }
    fn workspace(&self) -> Workspace {
        Workspace::from_local(PreparedLocal::load(&self.env(), self.inputs()).unwrap(), 10).unwrap()
    }
}
impl Drop for Folder {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn find_source(workspace: &Workspace, path: &Path) -> SourceId {
    workspace
        .sources()
        .find(|source| source.observation.path == path)
        .unwrap()
        .id
}
fn history(workspace: &Workspace, id: DocumentId) -> &kubesmith_core::model::History {
    match &workspace.document(id).unwrap().content {
        Content::Parsed { history, .. } => history,
        _ => panic!("expected a parsed document"),
    }
}
fn edit_imported_name(workspace: &mut Workspace, id: DocumentId, name: &str) {
    let document = workspace
        .documents
        .iter_mut()
        .find(|document| document.id == id)
        .unwrap();
    let Content::Parsed { history, .. } = &mut document.content else {
        panic!("expected history");
    };
    history
        .apply_group(&[Operation::RenameEntry {
            entry: EntryRef {
                kind: EntryKind::User,
                index: 0,
            },
            to: name.to_owned(),
        }])
        .unwrap();
    document.advance_revision().unwrap();
}

#[test]
fn shared_local_preparation_adds_every_group_and_preserves_group_order() {
    let folder = Folder::new();
    let home = folder.write("home/.kube/config", CONFIG);
    let home_other = folder.write("home/.kube/other", CONFIG);
    let settings_file = folder.write("selected/settings-file", CONFIG);
    let settings_folder_file = folder.write("selected/settings-folder/config", CONFIG);
    let env_b = folder.write("selected/env-b", CONFIG);
    let env_a = folder.write("selected/env-a", CONFIG);
    let cli = folder.write("selected/cli", CONFIG);
    let positional = folder.write("selected/positional", CONFIG);
    let cli_folder_file = folder.write("selected/cli-folder/config", CONFIG);
    let cli_backup = folder.write("selected/cli-folder/config.saved", CONFIG);
    let deep = folder.write("selected/cli-folder/team/prod/config", CONFIG);
    let positional_folder_file = folder.write("selected/positional-folder/config", CONFIG);
    folder.write("selected/settings-folder/notes.old", CONFIG);
    folder.write("selected/cli-folder/notes.skip", CONFIG);
    folder.write("selected/cli-folder/team/prod/deeper/config", CONFIG);
    let settings_text = format!(
        "[sources]\nfiles = [{:?}, {:?}]\nfolders = [{:?}]\n[files]\nmax_depth = 2\nignore = [\"*.old\"]\nbackup_patterns = [\"*.saved\"]\nbackup_before_first_write = false\n",
        home.to_str().unwrap(),
        settings_file.to_str().unwrap(),
        folder.path("selected/settings-folder").to_str().unwrap()
    );
    let config = folder.write("settings.toml", settings_text);
    let args = CommonArgs {
        paths: CliPaths(vec![
            CliPath::Positional(positional.clone()),
            CliPath::File(cli.clone()),
            CliPath::Positional(folder.path("selected/positional-folder")),
            CliPath::Folder(folder.path("selected/cli-folder")),
            CliPath::File(env_b.clone()),
        ]),
        config: Some(config),
        max_depth: Some(3),
        read_only: true,
        ignore: vec!["*.skip".to_owned()],
        ..CommonArgs::default()
    };
    let inputs = LocalInputs {
        args,
        home: Some(folder.path("home")),
        kubeconfig_env: Some(
            std::env::join_paths([&env_b, Path::new(""), &env_a, &env_b]).unwrap(),
        ),
    };
    let desktop = PreparedLocal::load(&folder.env(), inputs.clone()).unwrap();
    let loaded = settings::load(&folder.env(), inputs.args.overrides().unwrap()).unwrap();
    let terminal = PreparedLocal::from_loaded(loaded, inputs);
    assert_eq!(desktop.scan_options().max_depth, 3);
    assert!(desktop.settings().flag(Key::ReadOnly).value);
    assert!(!desktop.settings().flag(Key::BackupBeforeFirstWrite).value);
    let desktop = Workspace::load_local(desktop, 10, NOW).unwrap();
    let mut terminal = Workspace::from_local(terminal, 10).unwrap();
    let expected = vec![
        home,
        home_other,
        settings_file,
        settings_folder_file,
        env_b,
        env_a,
        positional,
        cli,
        positional_folder_file,
        cli_folder_file,
        cli_backup.clone(),
        deep,
    ];
    assert_eq!(
        desktop
            .sources()
            .map(|source| source.observation.path.clone())
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(
        desktop
            .sources()
            .map(|source| source.observation.clone())
            .collect::<Vec<_>>(),
        terminal
            .sources()
            .map(|source| source.observation.clone())
            .collect::<Vec<_>>()
    );
    assert!(
        desktop
            .sources()
            .all(|source| source.load == LoadState::Loaded)
    );
    assert_eq!(
        desktop
            .sources()
            .filter(|source| source.observation.is_backup)
            .map(|source| &source.observation.path)
            .collect::<Vec<_>>(),
        [&cli_backup],
    );
    assert!(terminal.documents().is_empty());
    terminal.load_all(NOW).unwrap();
    assert_eq!(desktop.documents.len(), expected.len());
    assert_eq!(terminal.documents.len(), expected.len());
    assert_eq!(
        desktop.startup_state(),
        StartupState::AwaitingReconciliation
    );
    assert!(
        desktop
            .documents()
            .iter()
            .all(|document| document.external_state() == ExternalState::Unverified)
    );
    assert_ne!(desktop.id(), terminal.id());
}

#[test]
fn empty_environment_lists_keep_other_sources_and_use_the_supplied_home() {
    let folder = Folder::new();
    let home = folder.write("supplied-home/.kube/config", CONFIG);
    folder.write("home/.kube/config", CONFIG);
    let selected = folder.write("home/selected/config", CONFIG);
    let cli = folder.write("cli/config", CONFIG);
    let config = folder.write(
        "settings.toml",
        "[sources]\nfiles = [\"~/selected/config\"]\n",
    );
    let separators = std::env::join_paths(["", "", ""]).unwrap();
    let mut inputs = LocalInputs {
        args: CommonArgs {
            config: Some(config),
            paths: CliPaths(vec![CliPath::File(cli.clone())]),
            ..CommonArgs::default()
        },
        home: Some(folder.path("supplied-home")),
        kubeconfig_env: None,
    };

    for value in [None, Some(Default::default()), Some(separators)] {
        inputs.kubeconfig_env = value;
        let prepared = PreparedLocal::load(&folder.env(), inputs.clone()).unwrap();
        let sources = discovery::discover_groups(prepared.source_groups(), prepared.scan_options());
        assert_eq!(
            sources
                .into_iter()
                .map(|source| source.path)
                .collect::<Vec<_>>(),
            [home.clone(), selected.clone(), cli.clone()],
        );
    }

    inputs.home = None;
    let prepared = PreparedLocal::load(&folder.env(), inputs).unwrap();
    let sources = discovery::discover_groups(prepared.source_groups(), prepared.scan_options());
    assert_eq!(
        sources
            .into_iter()
            .map(|source| source.path)
            .collect::<Vec<_>>(),
        [selected, cli],
    );
}

#[test]
fn canonical_parent_aliases_keep_first_source_metadata() {
    let folder = Folder::new();
    let home = folder.write("home/.kube/config", CONFIG);
    let settings_text = format!(
        "[sources]\nfiles = [{:?}]\n",
        folder.path("home/.kube/./config").to_str().unwrap()
    );
    let config = folder.write("settings.toml", settings_text);
    let inputs = LocalInputs {
        args: CommonArgs {
            config: Some(config),
            paths: CliPaths(vec![CliPath::File(home.clone())]),
            ..CommonArgs::default()
        },
        home: Some(folder.path("home")),
        kubeconfig_env: Some(home.clone().into_os_string()),
    };
    let mut workspace =
        Workspace::from_local(PreparedLocal::load(&folder.env(), inputs).unwrap(), 10).unwrap();
    assert_eq!(workspace.sources().count(), 1);
    let source = workspace.sources().next().unwrap();
    assert_eq!(source.observation.origin, discovery::Origin::DefaultFile);
    assert_eq!(source.observation.path, home);
    let source_id = source.id;
    workspace.load_all(NOW).unwrap();
    assert_eq!(workspace.documents.len(), 1);
    let document = workspace.source(source_id).unwrap().document_id().unwrap();
    workspace.rediscover().unwrap();
    assert_eq!(
        workspace.source(source_id).unwrap().document_id(),
        Some(document)
    );
}

#[test]
fn startup_has_pending_then_loaded_valid_backup_empty_and_invalid_documents() {
    let folder = Folder::new();
    let valid = folder.write("home/.kube/config", CONFIG);
    let backup = folder.write(
        "home/.kube/config.bak-20261210",
        "kind: Config\nclusters: [{name: broken, cluster: {}}]\n",
    );
    let empty = folder.write("home/.kube/empty", "# comment\n");
    let invalid = folder.write("home/.kube/invalid", "kind: Config\nusers: [\n");
    let strict = folder.write("home/.kube/strict", "kind: Config\nusers: []\nusers: []\n");
    let mut workspace = folder.workspace();
    assert_eq!(workspace.startup_state(), StartupState::Loading);
    assert!(workspace.documents().is_empty());
    assert!(
        workspace
            .sources()
            .all(|source| source.load == LoadState::Pending && source.document.is_none())
    );
    let valid_source = find_source(&workspace, &valid);
    assert_eq!(workspace.load_next(NOW).unwrap(), Some(valid_source));
    assert_eq!(
        workspace.source(valid_source).unwrap().load,
        LoadState::Loaded
    );
    assert!(workspace.source(valid_source).unwrap().document.is_some());
    assert_eq!(workspace.startup_state(), StartupState::Loading);
    workspace.load_all(NOW).unwrap();
    for path in [&valid, &backup, &empty, &invalid, &strict] {
        let source = workspace.source(find_source(&workspace, path)).unwrap();
        assert_eq!(source.load, LoadState::Loaded);
        assert!(source.document.is_some());
    }
    let backup_source = workspace.source(find_source(&workspace, &backup)).unwrap();
    assert!(backup_source.observation.is_backup);
    assert!(
        !workspace
            .document(backup_source.document.unwrap())
            .unwrap()
            .diagnostics()
            .unwrap()
            .is_empty()
    );
    let invalid_document = workspace
        .source(find_source(&workspace, &invalid))
        .unwrap()
        .document
        .unwrap();
    assert!(
        workspace
            .document(invalid_document)
            .unwrap()
            .syntax_error()
            .is_some()
    );
    let strict_source = workspace.source(find_source(&workspace, &strict)).unwrap();
    assert_eq!(strict_source.observation.class, Class::Kubeconfig);
    assert!(
        workspace
            .document(strict_source.document.unwrap())
            .unwrap()
            .syntax_error()
            .is_some()
    );
    assert_eq!(
        workspace.startup_state(),
        StartupState::AwaitingReconciliation
    );
}

#[test]
fn missing_unsupported_and_unreadable_sources_get_no_fabricated_document() {
    let folder = Folder::new();
    let missing = folder.path("missing");
    let directory = folder.path("directory");
    fs::create_dir(&directory).unwrap();
    let binary = folder.write("binary", b"kind: Config\n\0");
    let not_utf8 = folder.write("not-utf8", b"kind: Config\n\xff");
    let other = folder.write("other", "title: example\n");
    let large = folder.write("large", "x".repeat(101));
    let inputs = LocalInputs {
        args: CommonArgs {
            paths: CliPaths(vec![
                CliPath::File(missing.clone()),
                CliPath::File(directory.clone()),
                CliPath::File(binary.clone()),
                CliPath::File(not_utf8.clone()),
                CliPath::File(other.clone()),
                CliPath::File(large.clone()),
            ]),
            ..CommonArgs::default()
        },
        ..LocalInputs::default()
    };
    let mut prepared = PreparedLocal::load(&folder.env(), inputs).unwrap();
    prepared.options.size_limit = 100;
    let mut workspace = Workspace::from_local(prepared, 10).unwrap();
    workspace.load_all(NOW).unwrap();
    assert!(workspace.documents.is_empty());
    for path in [missing, directory, binary, not_utf8, other, large] {
        let source = workspace.source(find_source(&workspace, &path)).unwrap();
        assert!(matches!(source.load, LoadState::Unavailable(_)));
        assert!(source.document.is_none());
    }
}

#[test]
fn actual_load_outcome_is_separate_from_the_discovery_observation() {
    for (replacement, expected) in [
        (
            Some("title: other\n"),
            Class::NotKubeconfig(NotKubeconfigReason::NoKubeconfigKeys),
        ),
        (
            Some("kind: Config\n\0"),
            Class::NotKubeconfig(NotKubeconfigReason::Binary),
        ),
        (None, Class::Unreadable(ReadProblem::NotFound)),
    ] {
        let folder = Folder::new();
        let file = folder.write("home/.kube/config", CONFIG);
        let mut workspace = folder.workspace();
        let source = find_source(&workspace, &file);
        assert_eq!(
            workspace.source(source).unwrap().observation.class,
            Class::Kubeconfig
        );
        match replacement {
            Some(text) => fs::write(&file, text).unwrap(),
            None => fs::remove_file(&file).unwrap(),
        }
        workspace.load_all(NOW).unwrap();
        let source = workspace.source(source).unwrap();
        assert_eq!(source.observation.class, Class::Kubeconfig);
        assert_eq!(
            source.load,
            LoadState::Unavailable(UnavailableReason::Content(expected))
        );
        assert!(source.document.is_none());
        assert!(workspace.documents().is_empty());
    }
}

#[test]
fn a_missing_default_file_remains_visible_and_loading_never_claims_ready() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    assert_eq!(workspace.sources().count(), 1);
    assert_eq!(
        workspace.sources().next().unwrap().observation.origin,
        discovery::Origin::DefaultFile
    );
    assert_eq!(
        workspace.sources().next().unwrap().observation.class,
        Class::Unreadable(ReadProblem::NotFound)
    );
    workspace.load_all(NOW).unwrap();
    assert_eq!(
        workspace.startup_state(),
        StartupState::AwaitingReconciliation
    );
}

#[test]
fn browser_factory_ignores_populated_server_home_settings_and_sources() {
    let folder = Folder::new();
    let server = folder.write("server/config", CONFIG);
    folder.write("home/.kube/config", CONFIG);
    let config = folder.write(
        "settings.toml",
        format!(
            "[sources]\nfiles = [{:?}]\nfolders = [{:?}]\n",
            server.to_str().unwrap(),
            folder.path("server").to_str().unwrap()
        ),
    );
    let loaded = settings::load(&folder.env(), Overrides::default().with_config(config)).unwrap();
    let mut browser = Workspace::browser_empty(loaded, 10);
    assert_eq!(browser.mode(), WorkspaceMode::Browser);
    assert_eq!(browser.startup_state(), StartupState::BrowserEmpty);
    assert!(browser.sources().next().is_none());
    assert!(browser.documents().is_empty());
    assert!(browser.source_groups().is_empty());
    browser.load_all(NOW).unwrap();
    assert_eq!(
        browser.open_disk(&server, StorageChoice::Original, NOW),
        Err(WorkspaceError::LocalFilesUnavailable)
    );
    assert_eq!(
        browser.rediscover(),
        Err(WorkspaceError::LocalFilesUnavailable)
    );
    assert_eq!(
        browser.add_local_sources(vec![server], vec![], NOW),
        Err(WorkspaceError::LocalFilesUnavailable)
    );
    assert!(browser.sources().next().is_none());
    assert!(browser.documents().is_empty());
}

#[test]
fn already_loaded_settings_are_not_loaded_again() {
    let folder = Folder::new();
    let first = folder.write("first/config", CONFIG);
    let second = folder.write("second/config", CONFIG);
    let config = folder.write(
        "settings.toml",
        format!(
            "[sources]\nfiles = [{:?}]\n[files]\nread_only = false\n",
            first.to_str().unwrap()
        ),
    );
    let inputs = LocalInputs {
        args: CommonArgs {
            config: Some(config.clone()),
            ..CommonArgs::default()
        },
        ..LocalInputs::default()
    };
    let loaded = settings::load(&folder.env(), inputs.args.overrides().unwrap()).unwrap();
    fs::write(
        &config,
        format!(
            "[sources]\nfiles = [{:?}]\n[files]\nread_only = true\n",
            second.to_str().unwrap()
        ),
    )
    .unwrap();
    let prepared = PreparedLocal::from_loaded(loaded, inputs.clone());
    assert!(!prepared.settings().flag(Key::ReadOnly).value);
    let workspace = Workspace::from_local(prepared, 10).unwrap();
    assert_eq!(workspace.sources().next().unwrap().observation.path, first);
    let reread = PreparedLocal::load(&folder.env(), inputs).unwrap();
    assert!(reread.settings().flag(Key::ReadOnly).value);
    assert_eq!(
        Workspace::from_local(reread, 10)
            .unwrap()
            .sources()
            .next()
            .unwrap()
            .observation
            .path,
        second
    );
}

#[test]
fn equal_paste_names_keep_unique_ids_and_independent_histories() {
    let folder = Folder::new();
    let mut workspace = folder.workspace();
    let first = workspace
        .paste("same".to_owned(), CONFIG.to_owned(), NOW)
        .unwrap();
    let second = workspace
        .paste("same".to_owned(), CONFIG.to_owned(), NOW)
        .unwrap();
    assert_ne!(first, second);
    for id in [first, second] {
        let document = workspace.document(id).unwrap();
        assert_eq!(document.display_name(), "same");
        assert_eq!(document.origin(), &DocumentOrigin::Pasted);
        assert!(document.needs_destination());
        assert!(!document.is_dirty());
        assert_eq!(
            workspace.close(id, document.revision(), false),
            Err(WorkspaceError::DiscardRequired {
                revision: DocumentRevision(1)
            })
        );
    }
    let old = workspace.document(first).unwrap().revision();
    edit_imported_name(&mut workspace, first, "edited");
    let current = workspace.document(first).unwrap().revision();
    assert_eq!(
        workspace.close(first, old, true),
        Err(WorkspaceError::StaleRevision { current })
    );
    assert_eq!(
        history(&workspace, second)
            .model()
            .view()
            .users
            .as_ref()
            .unwrap()[0]
            .name
            .as_deref(),
        Some("reader")
    );
    assert!(workspace.document(first).unwrap().is_dirty());
    assert!(!workspace.document(second).unwrap().can_undo());
    workspace.close(first, current, true).unwrap();
    assert!(workspace.document(second).is_some());
    let third = workspace
        .paste("same".to_owned(), CONFIG.to_owned(), NOW)
        .unwrap();
    assert_ne!(third, first);
}

#[test]
fn disk_memory_new_and_detach_obey_storage_and_close_revisions() {
    let folder = Folder::new();
    let file = folder.write("config", CONFIG);
    let mut workspace = folder.workspace();
    let original = workspace
        .open_disk(&file, StorageChoice::Original, NOW)
        .unwrap();
    assert_eq!(
        workspace.document(original).unwrap().target(),
        Some(file.as_path())
    );
    assert!(
        workspace
            .document(original)
            .unwrap()
            .baseline_snapshot()
            .is_some()
    );
    let detached = workspace
        .open_disk(&file, StorageChoice::Memory, NOW)
        .unwrap();
    assert_ne!(original, detached);
    assert!(workspace.document(detached).unwrap().target().is_none());
    assert!(
        workspace
            .document(detached)
            .unwrap()
            .baseline_snapshot()
            .is_none()
    );
    assert!(matches!(
        workspace.document(detached).unwrap().origin(),
        DocumentOrigin::Disk { .. }
    ));
    let old = workspace.document(original).unwrap().revision();
    workspace.detach(original, old).unwrap();
    let revision = workspace.document(original).unwrap().revision();
    assert_ne!(old, revision);
    assert_eq!(
        workspace.close(original, old, true),
        Err(WorkspaceError::StaleRevision { current: revision })
    );
    assert!(matches!(
        workspace.close(original, revision, false),
        Err(WorkspaceError::DiscardRequired { .. })
    ));
    assert!(
        workspace
            .document(original)
            .unwrap()
            .baseline_snapshot()
            .is_none()
    );
    assert_eq!(fs::read_to_string(file).unwrap(), CONFIG);
    let new = workspace
        .new_document("new config".to_owned(), NOW)
        .unwrap();
    assert_eq!(
        workspace.document(new).unwrap().origin(),
        &DocumentOrigin::New
    );
    assert!(workspace.document(new).unwrap().needs_destination());
    assert!(workspace.document(new).unwrap().syntax_error().is_none());
    assert_eq!(
        workspace
            .document(new)
            .unwrap()
            .diagnostics()
            .unwrap()
            .iter()
            .map(|diagnostic| (diagnostic.code, diagnostic.severity))
            .collect::<Vec<_>>(),
        [(
            kubesmith_core::validation::Code::ConfigEmpty,
            kubesmith_core::validation::Severity::Info
        )]
    );
    assert!(matches!(
        workspace.close(new, workspace.document(new).unwrap().revision(), false),
        Err(WorkspaceError::DiscardRequired { .. })
    ));
}

#[test]
fn dirty_disk_close_requires_current_confirmation_and_does_not_reopen_on_refresh() {
    let folder = Folder::new();
    let file = folder.write("config", CONFIG);
    let mut workspace = folder.workspace();
    let id = workspace
        .open_disk(&file, StorageChoice::Original, NOW)
        .unwrap();
    let before = workspace.document(id).unwrap().revision();
    edit_imported_name(&mut workspace, id, "accepted-edit");
    let revision = workspace.document(id).unwrap().revision();
    assert_eq!(
        workspace.close(id, before, true),
        Err(WorkspaceError::StaleRevision { current: revision })
    );
    assert_eq!(
        workspace.close(id, revision, false),
        Err(WorkspaceError::DiscardRequired { revision })
    );
    workspace.close(id, revision, true).unwrap();
    workspace.rediscover().unwrap();
    workspace.load_all(NOW).unwrap();
    assert!(workspace.documents().is_empty());
    let reopened = workspace
        .open_disk(&file, StorageChoice::Original, NOW)
        .unwrap();
    assert_ne!(reopened, id);
    assert_eq!(
        history(&workspace, reopened)
            .model()
            .view()
            .users
            .as_ref()
            .unwrap()[0]
            .name
            .as_deref(),
        Some("reader")
    );
    assert_eq!(fs::read_to_string(file).unwrap(), CONFIG);
}

#[test]
fn disappearance_and_outside_edits_retain_source_links_and_loaded_history() {
    let folder = Folder::new();
    let file = folder.write("selected/config", CONFIG);
    let inputs = LocalInputs {
        args: CommonArgs {
            paths: CliPaths(vec![CliPath::Folder(folder.path("selected"))]),
            ..CommonArgs::default()
        },
        ..LocalInputs::default()
    };
    let mut workspace =
        Workspace::from_local(PreparedLocal::load(&folder.env(), inputs).unwrap(), 10).unwrap();
    workspace.load_all(NOW).unwrap();
    let source = find_source(&workspace, &file);
    let id = workspace.source(source).unwrap().document.unwrap();
    let revision = workspace.document(id).unwrap().revision();
    fs::write(&file, CONFIG.replace("reader", "outside")).unwrap();
    workspace.rediscover().unwrap();
    assert_eq!(workspace.source(source).unwrap().document, Some(id));
    assert_eq!(workspace.document(id).unwrap().revision(), revision);
    assert_eq!(
        history(&workspace, id)
            .model()
            .view()
            .users
            .as_ref()
            .unwrap()[0]
            .name
            .as_deref(),
        Some("reader")
    );
    fs::remove_file(&file).unwrap();
    workspace.rediscover().unwrap();
    assert!(workspace.sources().next().is_none());
    assert!(workspace.document(id).is_some());
    fs::write(&file, CONFIG.replace("reader", "reappeared")).unwrap();
    workspace.rediscover().unwrap();
    workspace.load_all(NOW).unwrap();
    assert_eq!(workspace.source(source).unwrap().document, Some(id));
    assert_eq!(
        history(&workspace, id)
            .model()
            .view()
            .users
            .as_ref()
            .unwrap()[0]
            .name
            .as_deref(),
        Some("reader")
    );
}

#[cfg(unix)]
#[test]
fn logical_symlink_sources_share_a_document_but_retarget_does_not_replace_it() {
    let folder = Folder::new();
    let actual = folder.write("targets/a", CONFIG);
    let next = folder.write("targets/b", CONFIG.replace("reader", "next"));
    let logical = folder.path("link");
    std::os::unix::fs::symlink(&actual, &logical).unwrap();
    let inputs = LocalInputs {
        args: CommonArgs {
            paths: CliPaths(vec![
                CliPath::File(logical.clone()),
                CliPath::File(actual.clone()),
            ]),
            ..CommonArgs::default()
        },
        ..LocalInputs::default()
    };
    let mut workspace =
        Workspace::from_local(PreparedLocal::load(&folder.env(), inputs).unwrap(), 10).unwrap();
    assert_eq!(workspace.sources().count(), 2);
    workspace.load_all(NOW).unwrap();
    assert_eq!(workspace.documents().len(), 1);
    let source = find_source(&workspace, &logical);
    let id = workspace.source(source).unwrap().document.unwrap();
    assert!(
        workspace
            .sources()
            .all(|source| source.document == Some(id))
    );
    fs::remove_file(&logical).unwrap();
    std::os::unix::fs::symlink(&next, &logical).unwrap();
    workspace.rediscover().unwrap();
    workspace.load_all(NOW).unwrap();
    assert_eq!(workspace.source(source).unwrap().document, Some(id));
    assert_eq!(workspace.documents().len(), 1);
    assert_eq!(
        workspace
            .document(id)
            .unwrap()
            .baseline_snapshot()
            .unwrap()
            .real_path(),
        fs::canonicalize(actual).unwrap()
    );
    assert_eq!(
        history(&workspace, id)
            .model()
            .view()
            .users
            .as_ref()
            .unwrap()[0]
            .name
            .as_deref(),
        Some("reader")
    );
}

#[test]
fn local_session_additions_are_eager_and_do_not_replace_startup_sources() {
    let folder = Folder::new();
    let home = folder.write("home/.kube/config", CONFIG);
    let new = folder.write("picker/config", CONFIG);
    let mut workspace = folder.workspace();
    workspace.load_all(NOW).unwrap();
    let original_source = find_source(&workspace, &home);
    let original_document = workspace.source(original_source).unwrap().document.unwrap();
    workspace
        .add_local_sources(vec![new.clone()], vec![], NOW)
        .unwrap();
    assert_eq!(workspace.sources().count(), 2);
    assert_eq!(workspace.documents().len(), 2);
    assert_eq!(
        workspace.source(original_source).unwrap().document,
        Some(original_document)
    );
    assert_eq!(
        workspace
            .source(find_source(&workspace, &new))
            .unwrap()
            .load,
        LoadState::Loaded
    );
}

#[test]
fn identities_reject_another_workspace_and_debug_contains_no_document_text() {
    let folder = Folder::new();
    let mut first = folder.workspace();
    let mut other = folder.workspace();
    let secret = format!(
        "{}future: fictional-extra-marker\n# fictional-comment-marker\n",
        CONFIG.replace("user: {}", "user: {token: fictional-marker}")
    );
    let id = first.paste("same".to_owned(), secret.clone(), NOW).unwrap();
    let invalid = first
        .paste(
            "invalid".to_owned(),
            "kind: Config\nusers: [\"fictional-broken-marker".to_owned(),
            NOW,
        )
        .unwrap();
    assert_eq!(
        other.close(id, DocumentRevision(1), true),
        Err(WorkspaceError::UnknownDocument)
    );
    let debug = format!(
        "{first:?} {:?} {:?} {:?}",
        first.document(id),
        first.document(invalid),
        first.settings()
    );
    assert!(!debug.contains("fictional-marker"));
    assert!(!debug.contains("fictional-broken-marker"));
    assert!(!debug.contains("fictional-extra-marker"));
    assert!(!debug.contains("fictional-comment-marker"));
    assert_eq!(
        other.open_source(
            first.sources().next().unwrap().id(),
            StorageChoice::Original,
            NOW
        ),
        Err(WorkspaceError::UnknownSource)
    );
    assert!(!debug.contains(&secret));
    assert_ne!(first.id().token(), other.id().token());
}

#[cfg(unix)]
#[test]
fn permission_denied_file_is_a_source_only_observation() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new();
    let file = folder.write("unreadable", CONFIG);
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::File::open(&file).is_ok() {
        fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
        return;
    }
    let inputs = LocalInputs {
        args: CommonArgs {
            paths: CliPaths(vec![CliPath::File(file.clone())]),
            ..CommonArgs::default()
        },
        ..LocalInputs::default()
    };
    let prepared = PreparedLocal::load(&folder.env(), inputs).unwrap();
    let mut workspace = Workspace::from_local(prepared, 10).unwrap();
    workspace.load_all(NOW).unwrap();
    let source = workspace.source(find_source(&workspace, &file)).unwrap();
    assert_eq!(
        source.observation.class,
        Class::Unreadable(ReadProblem::PermissionDenied)
    );
    assert_eq!(
        source.load,
        LoadState::Unavailable(UnavailableReason::Content(Class::Unreadable(
            ReadProblem::PermissionDenied
        )))
    );
    assert!(source.document.is_none());
    assert!(workspace.documents().is_empty());
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600)).unwrap();
}

#[test]
fn bounded_materialization_refuses_a_file_that_grew_after_discovery() {
    let folder = Folder::new();
    let file = folder.write("home/.kube/config", CONFIG);
    let mut prepared = PreparedLocal::load(&folder.env(), folder.inputs()).unwrap();
    prepared.options.size_limit = CONFIG.len() as u64 + 10;
    let mut workspace = Workspace::from_local(prepared, 10).unwrap();
    let source_id = find_source(&workspace, &file);
    assert_eq!(
        workspace.source(source_id).unwrap().load,
        LoadState::Pending
    );
    fs::write(&file, format!("{CONFIG}# {}\n", "x".repeat(200))).unwrap();
    workspace.load_all(NOW).unwrap();
    let source = workspace.source(source_id).unwrap();
    assert_eq!(source.observation.class, Class::Kubeconfig);
    assert_eq!(
        source.load,
        LoadState::Unavailable(UnavailableReason::Content(Class::TooLarge))
    );
    assert!(source.document.is_none());
    assert!(workspace.documents().is_empty());
}

mod projection;

mod editing;

mod persistence;

mod context_editor;
mod disclosure;
mod file_actions;
mod host_inputs;
mod read_commands;
mod settings_editor;
mod yaml_editor;
