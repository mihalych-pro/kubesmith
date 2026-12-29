use super::*;
use std::fs;

const CONFIG: &str = r#"# context fixture
apiVersion: v1
kind: Config
clusters:
- name: lab
  cluster:
    server: https://lab.invalid
users:
- name: reader
  user: {}
contexts:
- name: current
  context:
    cluster: lab
    user: reader
    namespace: team-a
current-context: current
"#;

impl Harness {
    fn drain_context(&mut self, owner: &WorkspaceOwner) -> String {
        self.drain(owner)
    }

    fn contexts_tab(&mut self) {
        self.key(KeyCode::Tab);
        self.key(KeyCode::Right);
        self.key(KeyCode::Right);
    }

    fn settle_links(&mut self, owner: &WorkspaceOwner) -> String {
        let started = std::time::Instant::now();
        loop {
            self.shell.poll(&owner.cache());
            self.screen.poll_links(&self.shell);
            if !self.screen.links.waiting() {
                return self.draw();
            }
            assert!(started.elapsed() < std::time::Duration::from_secs(8));
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}

#[test]
fn context_draft_applies_as_one_revision_and_undo_keeps_file_bytes() {
    let directory = tempfile::tempdir().unwrap();
    let path = write(directory.path(), "context.yaml", CONFIG);
    let owner = owner(loaded(None, vec![CliPath::File(path.clone())]));
    let mut view = Harness::live(&owner);
    view.contexts_tab();
    for (width, height) in [(208, 56), (80, 24), (65, 12)] {
        view.resize(width, height);
        assert!(view.draw().contains("Contexts"));
    }
    view.resize(208, 56);
    view.key(KeyCode::F(3));
    view.type_text("next");
    view.key(KeyCode::Tab);
    view.key(KeyCode::Right);
    view.key(KeyCode::Tab);
    view.key(KeyCode::Right);
    view.key(KeyCode::F(4));
    let frame = view.drain_context(&owner);
    assert!(frame.contains("next"));
    assert!(view.shell.selected_document().unwrap().dirty);
    assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG);
    let revision = view.shell.selected_document().unwrap().revision;
    view.key(KeyCode::F(5));
    view.drain_context(&owner);
    assert!(!view.shell.selected_document().unwrap().dirty);
    assert_ne!(view.shell.selected_document().unwrap().revision, revision);
    assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG);
    owner.join().unwrap();
}

#[test]
fn contexts_keep_selection_scoped_and_linker_uses_selected_document() {
    let directory = tempfile::tempdir().unwrap();
    let first = write(directory.path(), "first.yaml", CONFIG);
    let second = write(
        directory.path(),
        "second.yaml",
        &CONFIG.replace("current", "other"),
    );
    let owner = owner(loaded(
        None,
        vec![CliPath::File(first.clone()), CliPath::File(second.clone())],
    ));
    let mut view = Harness::live(&owner);
    view.resize(208, 56);
    view.contexts_tab();
    let selected = view.shell.selected_row().unwrap();
    view.key(KeyCode::Right);
    view.key(KeyCode::Tab);
    assert_eq!(view.shell.selected_row(), Some(selected));
    let frame = view.settle_links(&owner);
    assert!(frame.contains("Servers") && frame.contains("Contexts") && frame.contains("Users"));
    assert!(frame.contains("current") || frame.contains("other"));
    view.key(KeyCode::Left);
    view.key(KeyCode::Char(' '));
    assert_eq!(
        view.screen.links.lane,
        crate::screen::contexts::Lane::Servers
    );
    assert!(view.screen.links.visible(&view.shell).is_some());
    view.key(KeyCode::Right);
    view.key(KeyCode::Right);
    view.key(KeyCode::Char(' '));
    assert!(view.screen.links.pair(&view.shell).is_some());
    for (width, height) in [(80, 24), (65, 12)] {
        view.resize(width, height);
        assert!(view.draw().contains("Linker"));
    }
    view.key(KeyCode::F(3));
    view.drain_context(&owner);
    assert!(view.screen.editor.context.is_some());
    assert!(view.draw().contains("New link"));
    owner.join().unwrap();
}
