use super::*;
use crate::shell::ExitState;
use kubesmith_app::workspace::RowId;
use std::path::Path;

impl Harness {
    fn menu_item(&mut self, item: &str) {
        self.key(KeyCode::F(2));
        self.press(item);
    }
    fn press(&mut self, key: &str) {
        for _ in 0..50 {
            if self.screen.actions.prompt.as_ref().unwrap().focused() == key {
                self.draw();
                self.key(KeyCode::Enter);
                return;
            }
            self.key(KeyCode::Tab);
        }
        panic!("missing button {key}")
    }
    pub(super) fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            self.key(KeyCode::Char(c));
        }
    }
    pub(super) fn command(&mut self, c: char) -> Action {
        self.send(KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL))
    }
    pub(super) fn paste(&mut self, text: &str) {
        self.screen
            .handle(Event::Paste(text.into()), &mut self.shell);
    }
    fn submit_path(&mut self, path: &Path, owner: &WorkspaceOwner) {
        self.paste(path.to_str().unwrap());
        self.key(KeyCode::Enter);
        self.settle(owner);
    }
    fn preview(&mut self, path: &Path, owner: &WorkspaceOwner) {
        self.menu_item("file-action-open-file");
        self.submit_path(path, owner);
    }
}

#[test]
fn literal_path_help_caret_resize_mouse_and_cancel_restore_focus() {
    let owner = owner(loaded(None, vec![]));
    let mut v = Harness::live(&owner);
    v.key(KeyCode::Tab);
    v.menu_item("file-action-open-file");
    v.type_text(" q  ?.yaml");
    v.key(KeyCode::Left);
    v.key(KeyCode::F(1));
    assert!(v.draw().contains("Terminal help"));
    v.key(KeyCode::Esc);
    v.type_text("x");
    assert!(v.draw().contains(" q  ?.yamx▏l"));
    let old = v.hit(Target::Control(1));
    v.resize(62, 12);
    v.mouse(MouseEventKind::Down(MouseButton::Left), old);
    assert!(!v.screen.actions.busy());
    v.draw();
    let add = v.hit(Target::Control(2));
    v.mouse(MouseEventKind::Down(MouseButton::Left), add);
    v.type_text("second");
    assert!(v.draw().contains("second"));
    v.press("file-action-remove-path");
    assert!(!v.draw().contains("second"));
    v.key(KeyCode::Esc);
    assert!(v.screen.actions.prompt.is_none());
    assert_eq!(v.screen.focus, Focus::Tabs);
    assert!(!v.screen.actions.busy());
    owner.join().unwrap();
}

#[test]
fn the_33rd_path_reports_the_limit_and_keeps_all_32_entries() {
    let owner = owner(loaded(None, vec![]));
    let mut v = Harness::live(&owner);
    v.menu_item("file-action-open-file");
    let paths = (1..=32)
        .map(|i| format!("sample-{i:02}.yaml"))
        .collect::<Vec<_>>();
    for path in &paths {
        v.type_text(path);
        v.key(KeyCode::Tab);
        v.key(KeyCode::Tab);
        v.draw();
        v.key(KeyCode::Enter);
    }
    v.type_text("sample-33.yaml");
    v.paste("more.yaml");
    let prompt = v.screen.actions.prompt.as_ref().unwrap();
    assert!(prompt.fields.iter().map(|field| &field.value).eq(&paths));
    assert_eq!(prompt.focused(), "file-action-add-path");
    let text = v.draw();
    assert!(text.contains("Selection too large"));
    assert!(text.contains("Select at most 32 files totaling up to 32 MiB at a time."));
    assert!(!v.screen.actions.busy());

    v.key(KeyCode::BackTab);
    v.key(KeyCode::BackTab);
    v.draw();
    let add = v.hit(Target::Control(33));
    v.mouse(MouseEventKind::Down(MouseButton::Left), add);
    v.type_text("another.yaml");
    assert!(v.draw().contains("Selection too large"));
    v.press("file-action-remove-path");
    assert!(!v.draw().contains("Selection too large"));
    v.press("file-action-add-path");
    v.type_text("replacement.yaml");
    let prompt = v.screen.actions.prompt.as_ref().unwrap();
    assert_eq!(prompt.fields.len(), 32);
    assert_eq!(prompt.fields[31].value, "replacement.yaml");
    v.key(KeyCode::Esc);
    assert!(v.screen.actions.prompt.is_none());
    owner.join().unwrap();
}

#[test]
fn review_copy_collision_edit_and_batch_failures_select_the_first_success() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    let source = write(dir.path(), "source/source.yaml", ONE_USER);
    let collision = write(&home, ".kube/source.yaml", "kind: Config\n");
    let owner = owner(loaded(Some(home), vec![]));
    let mut v = Harness::live(&owner);
    v.preview(&source, &owner);
    assert!(v.draw().contains("Users: 1"));
    assert_eq!(
        v.screen.actions.prompt.as_ref().unwrap().focused(),
        "file-storage-original"
    );
    v.key(KeyCode::Esc);
    v.settle(&owner);
    assert_eq!(v.shell.snapshot().unwrap().projection.documents.len(), 1);
    v.menu_item("file-action-open-file");
    v.paste(source.to_str().unwrap());
    v.press("file-action-add-path");
    v.submit_path(&dir.path().join("missing"), &owner);
    assert!(v.draw().contains("Add files"));
    v.press("file-storage-copy");
    v.settle(&owner);
    let text = v.draw();
    assert!(text.contains("source (2).yaml"));
    assert!(text.contains("Name already taken"));
    v.key(KeyCode::Tab);
    v.command('u');
    v.type_text("edited.yaml");
    v.press("file-action-copy");
    v.settle(&owner);
    let output = collision.with_file_name("edited.yaml");
    assert!(!output.exists());
    assert!(v.draw().contains("edited.yaml"));
    v.press("file-action-copy");
    v.settle(&owner);
    let text = v.draw();
    assert!(text.contains("File results") && text.contains("missing"));
    assert_eq!(
        v.shell.selected_document().unwrap().target.as_ref(),
        Some(&output)
    );
    assert_eq!(fs::read_to_string(output).unwrap(), ONE_USER);
    assert_eq!(fs::read_to_string(collision).unwrap(), "kind: Config\n");
    assert_eq!(fs::read_to_string(source).unwrap(), ONE_USER);
    owner.join().unwrap();
}

#[test]
fn read_only_allows_memory_admission_but_no_disk_creation() {
    let dir = tempfile::tempdir().unwrap();
    let file = write(dir.path(), "input", ONE_USER);
    let args = CommonArgs {
        read_only: true,
        ..CommonArgs::default()
    };
    let host = HostInputs::new(
        args,
        SearchEnv {
            system_folder: None,
            ..SearchEnv::new(Platform::current())
        },
        None,
    )
    .load()
    .unwrap();
    let owner = owner(host);
    let mut v = Harness::live(&owner);
    v.preview(&file, &owner);
    assert!(!v.draw().contains("Save a copy to a folder"));
    v.press("file-storage-memory");
    v.settle(&owner);
    v.key(KeyCode::Esc);
    assert!(v.shell.selected_document().unwrap().target.is_none());
    v.command('s');
    assert!(v.draw().contains("Read-only mode"));
    v.key(KeyCode::Esc);
    v.menu_item("file-action-export");
    assert!(v.draw().contains("Read-only mode"));
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    owner.join().unwrap();
}

#[test]
fn clipboard_is_inert_outside_private_input_and_overflow_never_submits_a_prefix() {
    let owner = owner(loaded(None, vec![]));
    let mut v = Harness::live(&owner);
    let marker = "fictional-private-token";
    let yaml = format!(
        "kind: Config\nusers: [{{name: reader, user: {{token: {marker}}}}}]\n# \u{1b} q ?\n"
    );
    v.paste(&yaml);
    assert!(v.screen.actions.prompt.is_none());
    v.menu_item("file-action-paste-yaml");
    v.paste(&yaml);
    v.type_text("q?");
    v.key(KeyCode::Enter);
    let text = v.draw();
    assert!(!text.contains(marker) && !text.contains("reader"));
    assert!(text.contains("Input size in bytes"));
    assert!(!v.screen.actions.busy());
    v.paste(&"x".repeat(4097));
    assert!(!v.draw().contains(marker));
    v.command('d');
    assert!(!v.screen.actions.busy());
    v.key(KeyCode::Esc);
    v.menu_item("file-action-paste-yaml");
    assert!(v.draw().contains("Input size in bytes: 0"));
    v.paste(ONE_USER);
    v.command('d');
    v.settle(&owner);
    assert!(v.shell.selected_document().unwrap().needs_destination);
    assert!(v.command('c') == Action::Quit);
    v.screen.actions.quit(&mut v.shell);
    v.settle(&owner);
    assert!(v.draw().contains("Unsaved documents: 1"));
    v.key(KeyCode::Enter);
    v.settle(&owner);
    assert_eq!(v.shell.exit_state(), ExitState::Running);
    owner.join().unwrap();
}

#[test]
fn save_validation_export_and_external_replace_preserve_the_editor() {
    let dir = tempfile::tempdir().unwrap();
    let b = dir.path().join("B.yaml");
    let c = dir.path().join("C.yaml");
    let owner = owner(loaded(None, vec![]));
    let mut v = Harness::live(&owner);
    let marker = "fictional-secret";
    let yaml = format!(
        "kind: Config\ncurrent-context: dangling\nusers: [{{name: reader, user: {{token: {marker}}}}}]\n"
    );
    v.menu_item("file-action-paste-yaml");
    v.paste(&yaml);
    v.command('d');
    v.settle(&owner);
    v.command('s');
    v.submit_path(&b, &owner);
    assert!(v.draw().contains("validation errors"));
    assert!(!b.exists());
    v.press("file-action-continue");
    v.settle(&owner);
    assert_eq!(
        v.shell.selected_document().unwrap().target.as_ref(),
        Some(&b)
    );
    assert!(fs::read_to_string(&b).unwrap().contains(marker));
    v.menu_item("file-action-export");
    v.submit_path(&c, &owner);
    if !c.exists() {
        v.press("file-action-continue");
        v.settle(&owner);
    }
    let text = v.draw();
    assert!(text.contains("B.yaml") && text.contains("C.yaml"));
    assert!(!text.contains(marker));
    assert!(!fs::read_to_string(&c).unwrap().contains(marker));
    assert_eq!(
        v.shell.selected_document().unwrap().target.as_ref(),
        Some(&b)
    );
    v.key(KeyCode::Esc);
    fs::write(&b, ONE_USER).unwrap();
    v.command('s');
    v.settle(&owner);
    assert!(v.draw().contains("Different version"));
    v.key(KeyCode::Enter);
    v.settle(&owner);
    assert_eq!(fs::read_to_string(&b).unwrap(), ONE_USER);
    v.menu_item("file-action-compare");
    v.settle(&owner);
    v.press("file-action-replace");
    v.settle(&owner);
    v.press("file-action-continue");
    v.settle(&owner);
    assert!(fs::read_to_string(&b).unwrap().contains(marker));
    owner.join().unwrap();
}

#[test]
fn folder_reconciles_then_close_and_explicit_reopen_follow_the_source() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "input.yaml", ONE_USER);
    let owner = owner(loaded(None, vec![]));
    let mut v = Harness::live(&owner);
    v.menu_item("file-action-open-folder");
    v.submit_path(dir.path(), &owner);
    assert!(v.draw().contains("Folder added for this session"));
    assert_eq!(
        v.shell.selected_document().unwrap().target.as_ref(),
        Some(&path)
    );
    let old = v.shell.selected_row();
    v.menu_item("file-action-close");
    v.settle(&owner);
    v.key(KeyCode::Home);
    assert!(matches!(v.shell.selected_row(), Some(RowId::Source(_))));
    assert!(v.shell.snapshot().unwrap().projection.documents.is_empty());
    assert_eq!(fs::read_to_string(path).unwrap(), ONE_USER);
    v.menu_item("file-action-reopen");
    v.settle(&owner);
    v.press("file-storage-original");
    v.settle(&owner);
    assert!(v.shell.selected_document().is_some());
    assert_ne!(old, v.shell.selected_row());
    owner.join().unwrap();
}

#[test]
fn delayed_completion_respects_navigation_rejects_duplicate_and_failed_write_cancels_quit() {
    let dir = tempfile::tempdir().unwrap();
    let first = write(dir.path(), "first", ONE_USER);
    let second = write(dir.path(), "second", ONE_USER);
    let owner = owner(loaded(
        None,
        vec![CliPath::File(first), CliPath::File(second.clone())],
    ));
    let mut v = Harness::live(&owner);
    v.menu_item("file-action-new-kubeconfig");
    v.type_text("new");
    v.key(KeyCode::Enter);
    v.key(KeyCode::F(2));
    assert!(v.screen.actions.prompt.is_none());
    v.key(KeyCode::Down);
    v.settle(&owner);
    assert_eq!(
        v.shell.selected_document().unwrap().target.as_ref(),
        Some(&second)
    );
    assert_eq!(v.shell.snapshot().unwrap().projection.documents.len(), 3);
    v.menu_item("file-action-save-as");
    v.paste(dir.path().join("absent/target").to_str().unwrap());
    v.key(KeyCode::Enter);
    v.screen.actions.quit(&mut v.shell);
    v.settle(&owner);
    assert_eq!(v.shell.exit_state(), ExitState::Running);
    assert!(v.draw().contains("File action failed"));
    v.key(KeyCode::Esc);
    v.screen.actions.quit(&mut v.shell);
    v.settle(&owner);
    assert!(v.draw().contains("Unsaved documents: 1"));
    owner.join().unwrap();
}

fn edit_user(view: &Harness, owner: &WorkspaceOwner) {
    let doc = view.shell.selected_document().unwrap();
    owner
        .submit(OwnerRequest::Apply {
            id: doc.id,
            revision: doc.revision,
            operations: vec![Operation::RenameEntry {
                entry: EntryRef {
                    kind: EntryKind::User,
                    index: 0,
                },
                to: "edited".into(),
            }],
            now: clock(),
        })
        .unwrap()
        .recv_timeout(std::time::Duration::from_secs(5))
        .unwrap()
        .unwrap();
}

#[test]
fn late_revision_blocks_replacement_and_reload_and_close_require_fresh_discard() {
    let dir = tempfile::tempdir().unwrap();
    let file = write(dir.path(), "working.yaml", ONE_USER);
    let owner = owner(loaded(None, vec![CliPath::File(file.clone())]));
    let mut v = Harness::live(&owner);
    v.menu_item("file-action-compare");
    v.settle(&owner);
    edit_user(&v, &owner);
    v.press("file-action-replace");
    v.settle(&owner);
    assert!(v.draw().contains("File action failed"));
    assert!(v.shell.selected_document().unwrap().dirty);
    assert_eq!(fs::read_to_string(&file).unwrap(), ONE_USER);
    v.key(KeyCode::Esc);
    for command in ["file-action-close", "file-action-reload"] {
        v.menu_item(command);
        v.settle(&owner);
        assert!(v.draw().contains("Discard"));
        v.key(KeyCode::Enter);
        v.settle(&owner);
        assert!(v.shell.selected_document().unwrap().dirty);
    }
    v.menu_item("file-action-reload");
    v.settle(&owner);
    v.press("file-action-discard");
    v.settle(&owner);
    assert!(!v.shell.selected_document().unwrap().dirty);
    assert_eq!(fs::read_to_string(file).unwrap(), ONE_USER);
    owner.join().unwrap();
}

#[test]
fn exit_from_help_returns_to_the_private_field_after_cancel() {
    let owner = owner(loaded(None, vec![]));
    let mut v = Harness::live(&owner);
    v.menu_item("file-action-new-kubeconfig");
    v.type_text("new");
    v.key(KeyCode::Enter);
    v.settle(&owner);
    v.menu_item("file-action-paste-yaml");
    v.paste("private");
    v.key(KeyCode::F(1));
    assert!(v.draw().contains("Terminal help"));
    assert!(v.command('c') == Action::Quit);
    v.screen.actions.quit(&mut v.shell);
    v.settle(&owner);
    assert!(v.draw().contains("Quit without saving?"));
    v.key(KeyCode::F(1));
    assert!(v.draw().contains("Terminal help"));
    assert!(v.command('c') == Action::Redraw);
    assert!(v.draw().contains("Quit without saving?"));
    v.key(KeyCode::Esc);
    v.settle(&owner);
    let text = v.draw();
    assert!(text.contains("Input size in bytes: 7"));
    assert!(!text.contains("private▏"));
    v.key(KeyCode::Esc);
    assert!(v.screen.actions.prompt.is_none());
    owner.join().unwrap();
}

#[test]
fn replacement_publication_drops_the_old_prompt_and_selection() {
    let first = owner(loaded(None, vec![]));
    let mut v = Harness::live(&first);
    v.menu_item("file-action-new-kubeconfig");
    v.type_text("new");
    v.key(KeyCode::Enter);
    v.settle(&first);
    v.command('s');
    assert!(v.screen.actions.prompt.is_some());
    let other = owner(loaded(None, vec![]));
    let snapshot = wait_for(&other.cache(), |s| s.startup == StartupState::Ready);
    v.shell.accept_test_snapshot(snapshot);
    v.draw();
    assert!(v.screen.actions.prompt.is_none());
    assert!(v.shell.selected_row().is_none());
    first.join().unwrap();
    other.join().unwrap();
}
