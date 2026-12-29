use super::*;
use cluster::user::{Cell, Control as C, Index, Section, UserForm};
use kubesmith_app::commands::UserFieldDto::{self as Field, *};

const JWT: &str = "eyJhbGciOiJSUzI1NiIsInR5cCI6IkpXVCIsImtpZCI6ImZha2UtaWQifQ.eyJzdWIiOiJmaWN0aW9uYWwtbWFya2VyIiwiaXNzIjoiaHR0cHM6Ly9kZW1vLmludmFsaWQiLCJleHAiOjE4OTM0NTYwMDAsIngiOjF9.ZmFrZQ";
const CONFIG: &str = "# fictional\napiVersion: v1\nkind: Config\nclusters: [{name: lab, cluster: {server: https://lab.invalid}}]\nusers:\n- name: reader\n  user:\n    token: fictional-secret\n    unknown: fictional-private\ncontexts:\n- name: one\n  context: {cluster: lab, user: reader}\n- name: two\n  context: {cluster: lab, user: reader}\n";
const CERT: &str =
    include_str!("../../../../kubesmith-core/tests/fixtures/inspect/client-ed25519.pem");
const KEY: &str =
    include_str!("../../../../kubesmith-core/tests/fixtures/inspect/client-ed25519.pkcs8.key");
const OTHER: &str =
    include_str!("../../../../kubesmith-core/tests/fixtures/inspect/other-ed25519.pkcs8.key");

fn users(path: &std::path::Path) -> (WorkspaceOwner, Harness) {
    let owner = owner(loaded(None, vec![CliPath::File(path.into())]));
    let mut v = Harness::live(&owner);
    v.resize(208, 56);
    v.draw();
    v.key(KeyCode::Tab);
    v.key(KeyCode::Right);
    v.key(KeyCode::Tab);
    v.draw();
    (owner, v)
}
impl Harness {
    fn user(&self) -> &UserForm {
        self.screen.editor.user.as_ref().unwrap()
    }
    fn user_click(&mut self, c: C) {
        self.click(Target::User(c));
    }
    fn focus_user(&mut self, c: C) {
        for _ in 0..96 {
            if self.user().focus == c {
                return;
            }
            self.key(KeyCode::Tab);
        }
        panic!("missing control {c:?}");
    }
    fn apply_user(&mut self, owner: &WorkspaceOwner) {
        self.key(KeyCode::F(4));
        self.drain(owner);
        if self.screen.editor.modal.is_some() {
            self.accept();
            self.drain(owner);
        }
        assert_eq!(self.user().error, None, "control {:?}", self.user().focus);
        assert!(self.shell.selected_document().unwrap().dirty);
    }
}
fn index(field: Field, row: usize) -> Index {
    Index {
        field,
        row,
        parent: None,
    }
}

#[test]
fn literal_masked_creation_and_mouse_navigation_protect_both_drafts() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "config.yaml", CONFIG);
    let (owner, mut v) = users(&path);
    v.key(KeyCode::F(3));
    v.type_text("new ?q");
    v.key(KeyCode::Tab);
    v.key(KeyCode::Tab);
    assert_eq!(v.user().focus, C::Scalar(Token));
    v.type_text("q?f ");
    v.paste("$HOME fictional-private");
    assert!(!v.draw().contains("fictional-private"));
    assert!(!format!("{:?}", v.screen.editor).contains("fictional-private"));
    let old = v.hit(Target::User(C::Apply));
    for (width, height) in [(65, 12), (80, 24), (208, 56)] {
        v.resize(width, height);
        v.mouse(MouseEventKind::Down(MouseButton::Left), old);
        assert!(!v.screen.editor.busy());
        let frame = v.draw();
        assert!(frame.contains("••••") && !frame.contains("fictional-private"));
        v.key(KeyCode::F(1));
        assert!(v.draw().contains("Bearer token"));
        v.key(KeyCode::Esc);
    }
    for event in [KeyCode::F(2), KeyCode::Esc] {
        v.key(event);
        assert!(v.draw().contains("Discard this draft"));
        v.key(KeyCode::Enter);
    }
    v.command('c');
    v.key(KeyCode::Esc);
    v.command('s');
    v.key(KeyCode::Esc);
    v.draw();
    v.choose_tab(Tab::Servers);
    assert!(v.draw().contains("Discard this draft"));
    v.key(KeyCode::Enter);
    assert_eq!(
        v.user().input(Token).unwrap().value,
        "q?f $HOME fictional-private"
    );
    v.apply_user(&owner);
    assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG);
    v.command('s');
    v.settle(&owner);
    assert!(
        fs::read_to_string(&path)
            .unwrap()
            .contains("q?f $HOME fictional-private")
    );
    v.draw();
    v.choose_tab(Tab::Servers);
    v.key(KeyCode::F(3));
    v.paste("draft-server");
    v.draw();
    v.choose_tab(Tab::Users);
    assert!(v.draw().contains("Discard this draft"));
    v.key(KeyCode::Enter);
    assert!(v.draw().contains("draft-server"));
    assert!(v.screen.editor.user.is_none());
    owner.join().unwrap();
}

#[test]
fn jwt_header_and_explicit_payload_scroll_and_stale_reveal() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(
        dir.path(),
        "config.yaml",
        &CONFIG.replace("fictional-secret", JWT),
    );
    let (owner, mut v) = users(&path);
    let id = v.shell.selected_entry().unwrap();
    v.click(Target::Entry(id));
    let frame = v.drain(&owner);
    assert!(
        frame.contains("one, two") && !frame.contains("fictional-private") && !frame.contains(JWT)
    );
    assert_eq!(v.hit(Target::User(C::Scalar(Token))), Position::new(87, 10));
    v.user_click(C::Scalar(Token));
    for lang in [
        Language::En,
        Language::Ru,
        Language::De,
        Language::Es,
        Language::Zh,
    ] {
        v.screen.texts = Texts(lang);
        for (w, h) in [(208, 56), (80, 24), (65, 12)] {
            v.resize(w, h);
            v.draw();
            v.command('d');
            let frame = v.drain(&owner);
            assert!(
                frame.contains("RS256")
                    && frame.contains("2030-01-01")
                    && frame.contains(v.screen.texts.label("user-jwt-unverified"))
            );
            assert!(!frame.contains("fictional-marker") && !frame.contains("eyJ"));
            v.user_click(C::Proceed);
            let frame = v.drain(&owner);
            assert!(frame.contains("fictional-marker"));
            v.key(KeyCode::End);
            let frame = v.draw();
            assert!(
                frame.contains("\"x\": 1")
                    && frame.contains(v.screen.texts.label("user-jwt-unverified"))
            );
            v.user_click(C::Proceed);
            assert!(!v.draw().contains("fictional-marker"));
            v.user_click(C::Close);
            assert_eq!(v.user().focus, C::Scalar(Token));
            assert!(!v.shell.selected_document().unwrap().dirty);
        }
    }
    v.command('r');
    assert!(v.drain(&owner).contains("eyJ"));
    let doc = v.shell.selected_document().unwrap();
    owner
        .submit(OwnerRequest::Apply {
            id: doc.id,
            revision: doc.revision,
            operations: vec![Operation::RenameEntry {
                entry: EntryRef {
                    kind: EntryKind::User,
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
    assert!(!v.draw().contains("eyJ"));
    assert!(v.user().stale && v.user().popup.is_none());
    v.key(KeyCode::F(4));
    assert!(!v.screen.editor.busy());
    owner.join().unwrap();
}

#[test]
fn credential_conflict_review_rename_and_history_group() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "config.yaml", CONFIG);
    let (owner, mut v) = users(&path);
    v.key(KeyCode::Enter);
    v.drain(&owner);
    v.command('u');
    v.type_text("changed");
    v.user_click(C::Choose(Section::Basic));
    v.user_click(C::Scalar(Username));
    v.paste("frank");
    v.user_click(C::Scalar(Password));
    v.paste("fictional-password");
    v.key(KeyCode::F(4));
    let review = v.drain(&owner);
    assert!(
        review.contains("Review changes")
            && review.contains("Bearer token")
            && !review.contains("fictional-password")
    );
    v.key(KeyCode::Enter);
    assert!(!v.shell.selected_document().unwrap().dirty);
    assert_eq!(
        v.user().input(Password).unwrap().value,
        "fictional-password"
    );
    v.apply_user(&owner);
    assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG);
    v.command('s');
    v.settle(&owner);
    let saved = fs::read_to_string(&path).unwrap();
    assert_eq!(saved.matches("changed").count(), 3);
    assert!(
        saved.contains("fictional-password")
            && saved.contains("fictional-private")
            && !saved.contains("fictional-secret")
    );
    v.key(KeyCode::F(5));
    v.drain(&owner);
    v.command('s');
    v.settle(&owner);
    assert_eq!(fs::read_to_string(&path).unwrap(), CONFIG);
    v.key(KeyCode::F(6));
    v.drain(&owner);
    v.command('s');
    v.settle(&owner);
    assert_eq!(fs::read_to_string(&path).unwrap(), saved);
    owner.join().unwrap();
}

#[test]
fn literal_file_import_recovery_pair_mismatch_and_token_file_scope() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "config.yaml", CONFIG);
    let file = dir.path().join("file q $HOME");
    let (owner, mut v) = users(&path);
    v.key(KeyCode::Enter);
    v.drain(&owner);
    v.user_click(C::Scalar(TokenFile));
    v.paste("never-read.yaml");
    v.user_click(C::Import(TokenFile));
    v.paste(file.to_str().unwrap());
    v.key(KeyCode::Tab);
    assert!(!v.screen.editor.busy());
    v.key(KeyCode::Enter);
    v.drain(&owner);
    assert!(v.user().error.is_some());
    assert_eq!(v.user().focus, C::Path);
    fs::write(&file, vec![0; 65537]).unwrap();
    v.key(KeyCode::Enter);
    assert!(v.drain(&owner).contains("Token too large"));
    fs::write(&file, JWT).unwrap();
    v.key(KeyCode::Enter);
    assert!(v.drain(&owner).contains("RS256"));
    v.key(KeyCode::Enter);
    assert!(v.draw().contains("fictional-marker"));
    v.key(KeyCode::Esc);
    assert!(!v.draw().contains("fictional-marker"));
    v.user_click(C::Choose(Section::Certificate));
    for (field, material) in [
        (ClientCertificateData, CERT),
        (ClientKeyData, OTHER),
        (ClientKeyData, KEY),
    ] {
        fs::write(&file, material).unwrap();
        if v.user().importing.is_none() {
            v.user_click(C::Import(field));
            v.paste(file.to_str().unwrap());
        }
        v.key(KeyCode::Enter);
        let frame = v.drain(&owner);
        assert!(!frame.contains("PRIVATE KEY") && !frame.contains("BEGIN CERTIFICATE"));
        if material == OTHER {
            assert!(frame.contains("do not match"));
            assert!(v.user().input(ClientKeyData).unwrap().value.is_empty());
        } else {
            if field == ClientKeyData {
                assert!(frame.contains("Certificate and key match"));
            }
            v.key(KeyCode::Esc);
        }
    }
    v.apply_user(&owner);
    v.command('s');
    v.settle(&owner);
    let saved = fs::read_to_string(&path).unwrap();
    assert!(
        saved.contains("never-read.yaml")
            && saved.contains("client-key-data")
            && !saved.contains(JWT)
    );
    owner.join().unwrap();
}

#[test]
fn keyboard_preset_preview_and_custom_edits_keep_secret_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "config.yaml", CONFIG);
    let (owner, mut v) = users(&path);
    v.key(KeyCode::F(3));
    v.paste("plugin");
    v.key(KeyCode::Tab);
    v.key(KeyCode::Right);
    v.key(KeyCode::Char(' '));
    v.key(KeyCode::Tab);
    assert_eq!(v.user().focus, C::Preset);
    for _ in 0..4 {
        v.key(KeyCode::Right);
    }
    assert!(v.draw().contains("OIDC login"));
    v.key(KeyCode::F(4));
    assert_eq!(v.user().focus, C::Parameter(0));
    assert!(!v.shell.selected_document().unwrap().dirty);
    v.key(KeyCode::BackTab);
    for (i, value) in [
        "https://issuer.invalid",
        "fictional-id",
        "fictional-client-secret",
    ]
    .into_iter()
    .enumerate()
    {
        v.key(KeyCode::Tab);
        assert_eq!(v.user().focus, C::Parameter(i));
        v.paste(value);
    }
    assert!(!v.draw().contains("fictional-client-secret"));
    v.focus_user(C::Propose);
    v.key(KeyCode::Enter);
    let preview = v.drain(&owner);
    assert!(preview.contains("kubectl") && !preview.contains("fictional-client-secret"));
    v.key(KeyCode::Esc);
    assert!(!v.shell.selected_document().unwrap().dirty);
    v.key(KeyCode::Enter);
    v.drain(&owner);
    v.key(KeyCode::Enter);
    assert_eq!(v.user().focus, C::Scalar(ExecCommand));
    assert!(v.draw().contains("Custom"));
    v.command('u');
    v.type_text("fictional-not-a-program");
    v.focus_user(C::Preview);
    v.key(KeyCode::Enter);
    assert!(
        v.draw().contains("fictional-not-a-program")
            && !v.draw().contains("fictional-client-secret")
    );
    v.key(KeyCode::Esc);
    v.apply_user(&owner);
    v.command('s');
    v.settle(&owner);
    let saved = fs::read_to_string(path).unwrap();
    assert!(saved.contains("fictional-not-a-program") && saved.contains("fictional-client-secret"));
    owner.join().unwrap();
}

#[test]
fn moved_argument_and_variable_modes_keep_literal_values_without_execution() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "config.yaml", CONFIG);
    let marker = dir.path().join("must-not-exist");
    let (owner, mut v) = users(&path);
    v.key(KeyCode::F(3));
    v.paste("exec-user");
    v.user_click(C::Choose(Section::Exec));
    for (field, value) in [
        (ExecCommand, "touch"),
        (ExecApiVersion, "client.authentication.k8s.io/v1"),
        (ExecInteractiveMode, "Never"),
    ] {
        v.user_click(C::Scalar(field));
        v.paste(value);
    }
    for field in [ExecArguments, ExecEnvironment] {
        let first = index(field, 0);
        let second = index(field, 1);
        v.user_click(C::Add(field, None));
        if field == ExecEnvironment {
            v.paste("PUBLIC_VAR");
            v.key(KeyCode::Tab);
            v.paste("visible-value");
        } else {
            v.paste(marker.to_str().unwrap());
        }
        v.user_click(C::Add(field, None));
        if field == ExecEnvironment {
            v.paste("OTHER");
            v.key(KeyCode::Tab);
        }
        v.key(KeyCode::Tab);
        assert_eq!(v.user().focus, C::Type(second));
        v.key(KeyCode::Left);
        v.key(KeyCode::BackTab);
        assert_eq!(v.user().focus, C::Cell(second, Cell::Value));
        v.resize(65, 12);
        v.paste("q? $HOME literal-hidden");
        v.type_text(" f");
        assert!(!v.draw().contains("literal-hidden"));
        v.resize(208, 56);
        v.user_click(C::Up(second));
        assert_eq!(v.user().focus, C::Cell(first, Cell::Value));
        assert!(!v.draw().contains("literal-hidden"));
        v.key(KeyCode::Tab);
        assert_eq!(v.user().focus, C::Type(first));
        assert!(v.draw().contains("[ Secret ]"));
    }
    v.user_click(C::Preview);
    let preview = v.draw();
    assert!(!preview.contains("literal-hidden") && !preview.contains("visible-value"));
    v.key(KeyCode::Esc);
    v.apply_user(&owner);
    v.command('s');
    v.settle(&owner);
    let saved = fs::read_to_string(path).unwrap();
    assert_eq!(saved.matches("q? $HOME literal-hidden f").count(), 2);
    assert!(saved.find("OTHER") < saved.find("PUBLIC_VAR"));
    assert!(!marker.exists());
    owner.join().unwrap();
}

#[test]
fn provider_jwt_and_impersonation_nested_values_survive_ordered_apply() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "config.yaml", CONFIG);
    let (owner, mut v) = users(&path);
    v.key(KeyCode::F(3));
    v.paste("old-provider");
    v.user_click(C::Choose(Section::Provider));
    v.user_click(C::Scalar(ProviderName));
    v.paste("oidc");
    v.user_click(C::Add(ProviderConfig, None));
    v.paste("id-token");
    v.key(KeyCode::Tab);
    v.paste(JWT);
    assert!(!v.draw().contains("eyJ"));
    v.command('d');
    assert!(v.draw().contains("RS256"));
    v.key(KeyCode::Enter);
    assert!(v.draw().contains("fictional-marker"));
    v.key(KeyCode::Esc);
    for (name, value) in [
        ("idp-issuer-url", "https://demo.invalid"),
        ("client-id", "fictional-id"),
    ] {
        v.user_click(C::Add(ProviderConfig, None));
        v.paste(name);
        v.key(KeyCode::Tab);
        v.paste(value);
    }
    v.user_click(C::Impersonation);
    v.user_click(C::Scalar(Impersonate));
    v.paste("alice");
    v.user_click(C::Scalar(ImpersonateUid));
    v.paste("id-5");
    v.user_click(C::Add(ImpersonateGroups, None));
    v.paste("readers");
    v.user_click(C::Add(ImpersonateExtra, None));
    v.paste("permissions");
    v.key(KeyCode::Tab);
    v.paste("read");
    v.user_click(C::Add(ImpersonateExtra, Some(0)));
    v.paste("write");
    v.user_click(C::Up(Index {
        field: ImpersonateExtra,
        row: 1,
        parent: Some(0),
    }));
    v.apply_user(&owner);
    assert!(!v.draw().contains("eyJ"));
    v.user_click(C::Jwt(Some(index(ProviderConfig, 0))));
    assert!(v.drain(&owner).contains("RS256"));
    v.key(KeyCode::Esc);
    v.command('s');
    v.settle(&owner);
    let saved = fs::read_to_string(path).unwrap();
    assert!(saved.contains("id-5") && saved.contains("readers") && saved.contains(JWT));
    let extra = saved.split("permissions").nth(1).unwrap();
    assert!(extra.find("write") < extra.find("read"));
    owner.join().unwrap();
}

#[test]
fn automatic_settings_match_names_and_inline_and_following_flags() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "config.yaml", CONFIG);
    let (owner, mut v) = users(&path);
    let patterns = |environment: &str| {
        let config = write(
            dir.path(),
            "preferences.toml",
            &format!("[secrets]\narg_patterns=['cred*']\nenv_patterns=[{environment}]\n"),
        );
        let host = HostInputs::new(
            CommonArgs {
                config: Some(config),
                ..CommonArgs::default()
            },
            SearchEnv {
                system_folder: None,
                ..SearchEnv::new(Platform::current())
            },
            None,
        )
        .load()
        .unwrap();
        Patterns::from_settings(host.settings())
    };
    v.screen.patterns = patterns("'*_TOKEN'");
    v.key(KeyCode::F(3));
    v.user_click(C::Choose(Section::Exec));
    for arg in [
        "--credential=fictional-private",
        "--cred",
        "following-private",
    ] {
        v.user_click(C::Add(ExecArguments, None));
        v.paste(arg);
    }
    for (name, value) in [
        ("NONSECRET", "sample-public"),
        ("MY_Token", "sample-private"),
    ] {
        v.user_click(C::Add(ExecEnvironment, None));
        v.paste(name);
        v.key(KeyCode::Tab);
        v.paste(value);
    }
    let frame = v.draw();
    assert!(
        frame.contains("sample-public")
            && !frame.contains("private")
            && frame.contains("--credential=••")
    );
    v.key(KeyCode::Tab);
    v.key(KeyCode::Right);
    assert!(v.draw().contains("sample-private"));
    v.key(KeyCode::Left);
    v.user_click(C::Preview);
    let preview = v.draw();
    assert!(!preview.contains("private"));
    v.key(KeyCode::Esc);
    v.screen.patterns = patterns("'[broken'");
    let frame = v.draw();
    assert!(!frame.contains("sample-public") && frame.contains("secrets.env_patterns"));
    owner.join().unwrap();
}

#[test]
fn stored_value_reveal_is_explicit_and_inert_and_cancel_has_no_history() {
    let dir = tempfile::tempdir().unwrap();
    let config = CONFIG.replace("fictional-secret", r#""fake\x1b[31mred\x07""#);
    let path = write(dir.path(), "config.yaml", &config);
    let (owner, mut v) = users(&path);
    v.key(KeyCode::Enter);
    assert!(!v.drain(&owner).contains("fake"));
    v.user_click(C::Reveal(Token, None));
    let frame = v.drain(&owner);
    assert!(frame.contains("fake�[31mred�") && !frame.contains(['\x1b', '\x07']));
    v.key(KeyCode::Esc);
    v.user_click(C::Scalar(Token));
    v.paste("replacement-secret");
    assert!(!v.draw().contains("replacement-secret"));
    v.user_click(C::Cancel);
    assert!(v.screen.editor.user.is_none());
    assert!(!v.shell.selected_document().unwrap().can_undo);
    assert_eq!(fs::read_to_string(path).unwrap(), config);
    owner.join().unwrap();
}

#[test]
fn quit_during_pending_disclosure_remasks_before_the_leave_decision() {
    let dir = tempfile::tempdir().unwrap();
    let path = write(dir.path(), "config.yaml", CONFIG);
    let (owner, mut v) = users(&path);
    v.key(KeyCode::Enter);
    v.drain(&owner);
    v.type_text("-draft");
    v.user_click(C::Reveal(Token, None));
    assert!(v.screen.editor.busy());
    v.command('c');
    v.drain(&owner);
    assert!(v.screen.editor.modal.is_some());
    v.key(KeyCode::Enter);
    let frame = v.draw();
    assert!(frame.contains("reader-draft") && !frame.contains("fictional-secret"));
    assert!(v.user().popup.is_none());
    owner.join().unwrap();
}

#[test]
fn refreshed_public_argument_after_a_positional_secret_stays_visible_until_edited() {
    let dir = tempfile::tempdir().unwrap();
    let config = "kind: Config\nusers:\n- name: test\n  user:\n    exec:\n      command: fictional-helper\n      apiVersion: client.authentication.k8s.io/v1\n      interactiveMode: Never\n      args: [--token=hidden-value, blue, raw-positional, green]\n";
    let path = write(dir.path(), "config.yaml", config);
    let (owner, mut v) = users(&path);
    v.key(KeyCode::Enter);
    let initial = v.drain(&owner);
    assert!(initial.contains("blue") && initial.contains("raw-positional"));
    let second = index(ExecArguments, 1);
    let third = index(ExecArguments, 2);
    v.focus_user(C::Type(third));
    v.key(KeyCode::Left);
    v.user_click(C::Up(third));
    v.apply_user(&owner);

    for mode in ["[ Auto ]", "[ Text ]"] {
        let frame = v.draw();
        assert!(
            frame
                .lines()
                .any(|line| line.contains("blue") && line.contains(mode))
        );
        assert!(!frame.contains("raw-positional") && !frame.contains("hidden-value"));
        v.user_click(C::Preview);
        let preview = v.draw();
        assert!(preview.contains("'blue'") && !preview.contains("raw-positional"));
        v.key(KeyCode::Esc);
        if mode == "[ Auto ]" {
            v.user_click(C::Type(third));
        }
    }

    v.user_click(C::Cell(third, Cell::Value));
    v.command('u');
    v.paste("replacement-value");
    assert!(!v.draw().contains("replacement-value"));
    v.command('k');
    assert!(v.draw().contains("blue"));
    v.user_click(C::Down(third));
    let frame = v.draw();
    assert!(frame.contains("blue") && !frame.contains("green"));
    v.user_click(C::Preview);
    assert!(!v.draw().contains("green"));
    v.key(KeyCode::Esc);
    v.user_click(C::Reveal(ExecArguments, Some(second)));
    assert!(v.drain(&owner).contains("raw-positional"));
    v.key(KeyCode::Esc);
    assert!(!v.draw().contains("raw-positional"));
    owner.join().unwrap();
}
