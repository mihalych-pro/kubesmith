use super::*;
use cluster::{Control, Data, Field, Skip};
use std::time::{Duration, Instant};

const CONFIG: &str = "# fictional\napiVersion: v1\nkind: Config\nclusters:\n- name: lab\n  cluster:\n    server: https://lab.invalid\nusers: [{name: reader, user: {}}]\ncontexts:\n- name: one\n  context: {cluster: lab, user: reader}\n- name: two\n  context: {cluster: lab, user: reader}\n";
const CONFLICT: &str = "kind: Config\nclusters:\n- name: lab\n  cluster:\n    server: lab.invalid:443\n    insecure-skip-tls-verify: true\n    certificate-authority: not-read.pem\n";

impl Harness {
    pub(super) fn drain(&mut self, owner: &WorkspaceOwner) -> String {
        let start = Instant::now();
        while self.screen.editor.busy() {
            self.shell.poll(&owner.cache());
            self.screen.poll_editor(&mut self.shell, &owner.cache());
            assert!(start.elapsed() < Duration::from_secs(8));
            std::thread::sleep(Duration::from_millis(2));
        }
        self.draw()
    }
    fn details(&mut self, owner: &WorkspaceOwner) -> String {
        self.resize(208, 56);
        self.draw();
        self.key(KeyCode::Tab);
        self.key(KeyCode::Tab);
        self.key(KeyCode::Enter);
        self.drain(owner)
    }
    fn field(&self) -> Control {
        self.screen.editor.form.as_ref().unwrap().focus
    }
    pub(super) fn accept(&mut self) -> Action {
        assert!(self.screen.editor.modal.is_some());
        self.key(KeyCode::Right);
        self.key(KeyCode::Enter)
    }
    pub(super) fn click(&mut self, target: Target) {
        self.draw();
        self.mouse(MouseEventKind::Down(MouseButton::Left), self.hit(target));
    }
}

#[test]
fn keyboard_create_refusal_history_and_file_bytes() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "config.yaml", ONE_USER);
    let owner = owner(loaded(None, vec![CliPath::File(path.clone())]));
    let mut v = Harness::live(&owner);
    v.resize(65, 12);
    v.draw();
    v.key(KeyCode::F(3));
    v.type_text("q?");
    v.paste("\x1b[31mq\x03");
    v.key(KeyCode::F(1));
    assert!(v.draw().contains("Unique name"));
    v.key(KeyCode::Esc);
    assert!(v.draw().contains("q?▏"));
    v.key(KeyCode::Tab);
    v.paste("bad-url");
    v.key(KeyCode::F(4));
    let frame = v.drain(&owner);
    assert!(!frame.contains("bad-url"));
    assert_eq!(v.field(), Control::Field(Field::Server));
    assert!(v.screen.editor.form.as_ref().unwrap().error.is_some());
    assert!(!v.shell.selected_document().unwrap().dirty);
    v.command('u');
    v.paste("https://lab.invalid");
    for _ in 0..7 {
        v.key(KeyCode::Tab);
    }
    assert_eq!(v.field(), Control::Field(Field::DisableCompression));
    v.key(KeyCode::Char(' '));
    v.key(KeyCode::Tab);
    assert_eq!(v.field(), Control::Apply);
    v.key(KeyCode::Enter);
    v.drain(&owner);
    assert!(v.shell.selected_document().unwrap().dirty);
    assert_eq!(v.shell.selected_entry().unwrap().index, 0);
    v.key(KeyCode::F(5));
    v.drain(&owner);
    assert_eq!(
        v.shell.selected_document().unwrap().counts.clusters,
        Some(0)
    );
    assert!(!v.shell.selected_document().unwrap().dirty);
    v.key(KeyCode::F(6));
    assert!(v.drain(&owner).contains("q?"));
    assert_eq!(fs::read_to_string(path).unwrap(), ONE_USER);
    owner.join().unwrap();
}

#[test]
fn rename_two_references_and_switch_apply_save_undo_save() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "config.yaml", CONFIG);
    let owner = owner(loaded(None, vec![CliPath::File(path.clone())]));
    let mut v = Harness::live(&owner);
    let frame = v.details(&owner);
    assert!(frame.contains("one, two"));
    assert_eq!(
        v.hit(Target::Server(Control::Field(Field::Name))),
        Position::new(87, 6)
    );
    v.command('u');
    v.paste("renamed");
    v.click(Target::Server(Control::Field(Field::DisableCompression)));
    v.click(Target::Server(Control::Apply));
    let frame = v.drain(&owner);
    assert!(frame.contains("renamed") && frame.contains("one, two"));
    assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG);
    v.command('s');
    v.settle(&owner);
    assert!(
        v.screen.actions.prompt.is_none(),
        "{}",
        v.screen.actions.prompt.as_ref().unwrap().title
    );
    let saved = fs::read_to_string(&path).unwrap();
    assert_eq!(saved.matches("renamed").count(), 3);
    assert!(saved.contains("disable-compression: true"));
    v.key(KeyCode::F(5));
    v.drain(&owner);
    v.command('s');
    v.settle(&owner);
    assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG);
    owner.join().unwrap();
}

#[test]
fn both_tls_repairs_cancel_modal_default_and_one_undo() {
    for repair in [Control::Verify, Control::RemoveCa] {
        let dir = tempfile::tempdir().unwrap();
        let path = write(dir.path(), "config.yaml", CONFLICT);
        let owner = owner(loaded(None, vec![CliPath::File(path.clone())]));
        let mut v = Harness::live(&owner);
        let frame = v.details(&owner);
        assert!(frame.contains("CA conflicts") && frame.contains("not-read.pem"));
        v.click(Target::Server(repair));
        assert!(v.draw().contains("Review changes"));
        v.key(KeyCode::Enter);
        assert!(v.draw().contains("CA conflicts"));
        v.click(Target::Server(repair));
        v.accept();
        v.key(KeyCode::F(4));
        assert!(v.drain(&owner).contains("Review changes"));
        v.key(KeyCode::Esc);
        assert!(!v.shell.selected_document().unwrap().dirty);
        v.key(KeyCode::F(4));
        v.drain(&owner);
        v.accept();
        let repaired = v.drain(&owner);
        assert!(v.shell.selected_document().unwrap().dirty);
        assert!(!repaired.contains("CA conflicts"));
        assert_eq!(repaired.contains("not-read.pem"), repair == Control::Verify);
        assert_eq!(
            v.screen.editor.form.as_ref().unwrap().enabled(Skip),
            repair == Control::RemoveCa
        );
        v.key(KeyCode::F(5));
        v.drain(&owner);
        assert!(!v.shell.selected_document().unwrap().dirty);
        assert_eq!(fs::read_to_string(path).unwrap(), CONFLICT);
        owner.join().unwrap();
    }
}

#[test]
fn masked_paste_save_exit_and_current_mouse_targets() {
    let dir = tempfile::tempdir().unwrap();
    let config = CONFIG.replace(
        "https://lab.invalid",
        "https://secret:fictional@lab.invalid/?hidden\n    extension-key: protected-value",
    );
    let path = write(dir.path(), "config.yaml", &config);
    let owner = owner(loaded(None, vec![CliPath::File(path.clone())]));
    let mut v = Harness::live(&owner);
    let frame = v.details(&owner);
    assert!(!frame.contains("fictional") && !frame.contains("protected-value"));
    assert!(frame.contains("extension-key") && frame.contains("Query or fragment"));
    v.click(Target::Server(Control::Field(Field::Server)));
    let old = v.hit(Target::Server(Control::Apply));
    v.resize(65, 12);
    v.mouse(MouseEventKind::Down(MouseButton::Left), old);
    assert!(!v.screen.editor.busy());
    v.draw();
    v.paste("https://new.invalid/?private-draft");
    assert!(!v.draw().contains("private-draft"));
    assert!(!format!("{:?}", v.screen.editor.form).contains("private-draft"));
    v.key(KeyCode::Tab);
    assert!(v.draw().contains("Replace hidden value"));
    v.key(KeyCode::Enter);
    assert_eq!(v.field(), Control::Field(Field::Server));
    v.key(KeyCode::Tab);
    v.paste("new.invalid");
    v.command('s');
    assert!(v.draw().contains("Discard this draft"));
    v.key(KeyCode::Enter);
    assert!(v.draw().contains("new.invalid"));
    v.key(KeyCode::F(4));
    v.drain(&owner);
    assert!(v.shell.selected_document().unwrap().dirty);
    v.type_text("qq");
    v.command('c');
    assert!(v.draw().contains("Discard this draft"));
    assert!(v.accept() == Action::Quit);
    v.screen.actions.quit(&mut v.shell);
    v.settle(&owner);
    assert!(v.draw().contains("Unsaved documents"));
    assert_eq!(fs::read_to_string(path).unwrap(), config);
    owner.join().unwrap();
}

#[test]
fn pem_literal_path_import_size_limit_and_data_never_echo() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "config.yaml", CONFIG);
    let owner = owner(loaded(None, vec![CliPath::File(path.clone())]));
    let mut v = Harness::live(&owner);
    v.details(&owner);
    v.click(Target::Server(Control::Field(Data)));
    v.paste("broken-base64-q?");
    assert!(!v.draw().contains("broken-base64"));
    v.key(KeyCode::F(4));
    v.drain(&owner);
    assert_eq!(v.field(), Control::Field(Data));
    assert!(v.screen.editor.form.as_ref().unwrap().error.is_some());
    v.command('k');
    let pem = include_str!("../../../../kubesmith-core/tests/fixtures/inspect/ca.pem");
    let file = write(dir.path(), "ca q $HOME.pem", "private-key");
    v.click(Target::Server(Control::Import));
    v.paste(file.to_str().unwrap());
    v.key(KeyCode::Tab);
    assert!(!v.screen.editor.busy());
    v.key(KeyCode::Enter);
    assert!(v.drain(&owner).contains("Cannot import certificates"));
    fs::write(
        &file,
        vec![0; kubesmith_core::cluster_editor::MAX_PEM_BYTES + 1],
    )
    .unwrap();
    v.key(KeyCode::Enter);
    assert!(v.drain(&owner).contains("CA bundle too large"));
    fs::write(&file, pem).unwrap();
    v.key(KeyCode::Enter);
    assert!(v.drain(&owner).contains("New CA pending"));
    v.key(KeyCode::F(4));
    let frame = v.drain(&owner);
    assert!(frame.contains("Certificates · 1") && frame.contains("UTC"));
    assert!(!frame.contains("BEGIN CERTIFICATE") && !frame.contains("$HOME.pem"));
    assert_eq!(fs::read_to_string(path).unwrap(), CONFIG);
    owner.join().unwrap();
}

#[test]
fn stale_draft_stays_blocked_until_discard() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "config.yaml", CONFIG);
    let owner = owner(loaded(None, vec![CliPath::File(path)]));
    let mut v = Harness::live(&owner);
    v.details(&owner);
    v.type_text("-mine");
    let doc = v.shell.selected_document().unwrap();
    owner
        .submit(OwnerRequest::Apply {
            id: doc.id,
            revision: doc.revision,
            operations: vec![Operation::RenameEntry {
                entry: EntryRef {
                    kind: EntryKind::Cluster,
                    index: 0,
                },
                to: "another".into(),
            }],
            now: clock(),
        })
        .unwrap()
        .recv()
        .unwrap()
        .unwrap();
    v.shell.poll(&owner.cache());
    let frame = v.draw();
    assert!(frame.contains("Outdated draft") && frame.contains("-mine"));
    v.key(KeyCode::F(4));
    assert!(!v.screen.editor.busy());
    v.key(KeyCode::Esc);
    v.key(KeyCode::Enter);
    assert!(v.draw().contains("-mine"));
    v.key(KeyCode::Esc);
    v.accept();
    assert!(v.screen.editor.form.is_none());
    assert!(v.draw().contains("another"));
    owner.join().unwrap();
}

#[test]
fn replacing_a_draft_ca_requires_review_and_switching_server_preserves_stay() {
    let dir = tempfile::tempdir().unwrap();
    let config = CONFIG.replace(
        "users:",
        "- name: second\n  cluster: {server: https://two.invalid}\nusers:",
    );
    let path = write(dir.path(), "config.yaml", &config);
    let owner = owner(loaded(None, vec![CliPath::File(path)]));
    let mut v = Harness::live(&owner);
    v.details(&owner);
    v.click(Target::Server(Control::Field(cluster::Path)));
    v.paste("literal q?.pem");
    v.key(KeyCode::Tab);
    v.click(Target::Server(Control::Field(Skip)));
    assert!(v.draw().contains("Remove CA path"));
    v.key(KeyCode::Esc);
    assert!(v.draw().contains("literal q?.pem"));
    v.key(KeyCode::Char(' '));
    v.click(Target::Answer(true));
    let frame = v.draw();
    assert!(frame.contains("TLS verification skipped") && !frame.contains("literal q?.pem"));
    let next = v.screen.entry_rows(&v.shell)[1].id;
    v.click(Target::Entry(next));
    v.click(Target::Answer(false));
    assert_ne!(v.shell.selected_entry(), Some(next));
    assert!(v.draw().contains("TLS verification skipped"));
    v.click(Target::Entry(next));
    v.click(Target::Answer(true));
    assert!(v.drain(&owner).contains("https://two.invalid"));
    assert_eq!(v.shell.selected_entry(), Some(next));
    assert!(!v.shell.selected_document().unwrap().dirty);
    owner.join().unwrap();
}

#[test]
fn narrow_mouse_scroll_help_and_reveal_keep_keyboard_focus() {
    let dir = tempfile::tempdir().unwrap();
    let file = write(dir.path(), "config.yaml", CONFIG);
    let owner = owner(loaded(None, vec![CliPath::File(file)]));
    let mut v = Harness::live(&owner);
    v.details(&owner);
    v.resize(65, 12);
    v.draw();
    for _ in 0..20 {
        v.mouse(MouseEventKind::ScrollDown, Position::new(8, 3));
    }
    assert!(v.draw().contains("one, two"));
    v.key(KeyCode::Enter);
    assert!(v.draw().contains("lab▏"));
    v.key(KeyCode::BackTab);
    assert_eq!(v.field(), Control::Cancel);
    v.key(KeyCode::F(1));
    assert!(v.draw().contains("Discard edits"));
    v.key(KeyCode::Esc);
    assert_eq!(v.field(), Control::Cancel);
    v.key(KeyCode::Enter);
    assert!(v.screen.editor.form.is_none());
    owner.join().unwrap();
}
