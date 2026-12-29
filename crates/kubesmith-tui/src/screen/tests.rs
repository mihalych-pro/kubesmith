use std::fs;
use std::sync::Arc;

use kubesmith_app::host::HostInputs;
use kubesmith_app::workspace::{
    ExternalState, MonitorFailure, MonitorState, StartupFailure, StartupState, VerificationFailure,
};
use kubesmith_app::{
    commands::{FileActionContext, SettingsContext},
    workspace::{OwnerRequest, WorkspaceOwner},
};
use kubesmith_core::cli::{CliPath, CommonArgs};
use kubesmith_core::model::{EntryRef, Operation};
use kubesmith_core::settings::{Platform, SearchEnv};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier};
use ratatui::text::Span;

use crate::shell::tests::{ONE_USER, clock, loaded, local, owner, publication, wait_for, write};

use super::*;

struct Harness {
    shell: Shell,
    screen: Screen,
    terminal: Terminal<TestBackend>,
}

impl Harness {
    fn new(shell: Shell, language: Language, width: u16, height: u16) -> Self {
        Self {
            shell,
            screen: Screen::new(language),
            terminal: Terminal::new(TestBackend::new(width, height)).unwrap(),
        }
    }

    fn draw(&mut self) -> String {
        self.shell.initialize_selection();
        self.terminal
            .draw(|frame| self.screen.draw(frame, &self.shell))
            .unwrap();
        let buffer = self.terminal.backend().buffer();
        visible_text(buffer, buffer.area)
    }

    fn key(&mut self, code: KeyCode) -> Action {
        self.send(KeyEvent::new(code, KeyModifiers::NONE))
    }

    fn send(&mut self, key: KeyEvent) -> Action {
        self.screen.handle(Event::Key(key), &mut self.shell)
    }

    fn hit(&self, target: Target) -> Position {
        let (rect, _) = self
            .screen
            .targets
            .hits
            .iter()
            .find(|(_, item)| *item == target)
            .unwrap();
        Position::new(rect.x, rect.y)
    }

    fn mouse(&mut self, kind: MouseEventKind, point: Position) -> Action {
        self.screen.handle(
            Event::Mouse(MouseEvent {
                kind,
                column: point.x,
                row: point.y,
                modifiers: KeyModifiers::NONE,
            }),
            &mut self.shell,
        )
    }

    fn choose_tab(&mut self, tab: Tab) {
        let target = self.hit(Target::Tab(tab));
        self.mouse(MouseEventKind::Down(MouseButton::Left), target);
    }

    fn underlined(&self, point: Position) -> bool {
        self.terminal
            .backend()
            .buffer()
            .cell(point)
            .unwrap()
            .modifier
            .contains(Modifier::UNDERLINED)
    }

    fn resize(&mut self, width: u16, height: u16) {
        self.terminal.backend_mut().resize(width, height);
        self.screen
            .handle(Event::Resize(width, height), &mut self.shell);
    }
}

pub(crate) fn visible_text(buffer: &Buffer, area: Rect) -> String {
    let mut text = String::new();
    for y in area.top()..area.bottom() {
        let mut x = area.left();
        while x < area.right() {
            let symbol = buffer.cell((x, y)).unwrap().symbol();
            text.push_str(symbol);
            x += Span::raw(symbol).width().max(1) as u16;
        }
        text.push('\n');
    }
    text
}

fn shell_for(workspace: &kubesmith_app::workspace::Workspace) -> Shell {
    let mut shell = Shell::default();
    shell.accept_test_snapshot(publication(workspace, 1));
    shell
}

fn poll_settings(screen: &mut Screen) {
    for _ in 0..200 {
        if screen.poll_settings() {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    panic!("settings request did not complete");
}

#[test]
fn compact_settings_follow_selection_across_scroll_and_resize() {
    let owner = owner(loaded(None, vec![]));
    let mut view = Harness::live(&owner);
    view.screen
        .attach_settings(SettingsContext::new(owner.submission()));
    view.resize(65, 12);
    view.key(KeyCode::Char(','));
    poll_settings(&mut view.screen);

    for key in [
        "settings-theme",
        "settings-dark-scheme",
        "settings-light-scheme",
        "settings-tui-scheme-source",
        "settings-tui-scheme",
        "settings-tui-color-depth",
    ] {
        view.key(KeyCode::Down);
        let selected = format!(">  {}", view.screen.texts.label(key));
        assert!(view.draw().contains(&selected), "{selected}");
    }
    for (width, height) in [(208, 56), (80, 24), (65, 10), (65, 12)] {
        view.resize(width, height);
        assert!(view.draw().contains(">  Terminal color depth"));
    }
    view.key(KeyCode::Up);
    assert!(view.draw().contains(">  Terminal UI scheme"));
    view.key(KeyCode::Right);
    assert!(view.draw().contains(&format!(
        ">  {}",
        view.screen.texts.label("settings-source-files")
    )));
}

#[test]
fn compact_shortcuts_stop_at_whole_actions_before_counts() {
    let owner = owner(loaded(None, vec![]));
    let mut view = Harness::live(&owner);
    for language in Language::ALL {
        let texts = Texts(language);
        view.screen.texts = texts;
        let quit = format!("q {}", texts.native("shortcut-quit"));
        let save = format!("Ctrl+S {}", texts.native("shortcut-save"));
        let errors = texts.count("count-errors", Some(0));
        let warnings = texts.count("count-warnings", Some(0));
        view.resize(65, 12);
        let screen = view.draw();
        let footer = screen.lines().last().unwrap();
        let (actions, counts) = footer.split_once('✗').unwrap();
        assert!(actions.ends_with(' '), "{footer}");
        assert!(
            actions.trim_end().ends_with(&quit) || actions.trim_end().ends_with(&save),
            "{footer}"
        );
        assert!(
            counts.contains(&errors) && counts.contains(&warnings),
            "{footer}"
        );

        view.resize(208, 56);
        assert!(view.draw().lines().last().unwrap().contains(&save));
    }
}

#[test]
fn compact_settings_keep_complete_actions_and_origin() {
    let owner = owner(loaded(None, vec![]));
    let mut view = Harness::live(&owner);
    view.screen
        .attach_settings(SettingsContext::new(owner.submission()));
    view.resize(65, 12);
    view.key(KeyCode::Char(','));
    poll_settings(&mut view.screen);

    for language in Language::ALL {
        let texts = Texts(language);
        view.screen.texts = texts;
        let rendered = view.draw();
        for (key, label) in [
            ("Enter", "settings-edit"),
            ("a", "settings-apply"),
            ("c", "settings-cancel"),
            ("v", "settings-revert"),
            ("p", "settings-preview"),
            ("r", "settings-reload"),
        ] {
            let hint = format!("{key} {}", texts.label(label));
            assert!(rendered.contains(&hint), "{hint}: {rendered}");
        }
        assert!(rendered.contains("Esc"), "{rendered}");
    }
    let built_in = view.screen.texts.label("settings-origin-built-in");
    assert!(view.draw().contains(built_in), "{}", view.draw());
}

#[test]
fn settings_screen_keeps_draft_actions_revision_bound_and_cancelable() {
    let folder = tempfile::tempdir().unwrap();
    let settings_path = folder.path().join("settings.toml");
    fs::write(&settings_path, "[appearance]\nmode = \"system\"\n").unwrap();
    let host = HostInputs::new(
        CommonArgs {
            config: Some(settings_path),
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
    let owner = owner(host);
    let mut shell = Shell::default();
    let mut screen = Screen::new(Language::En);
    screen.attach_settings(SettingsContext::new(owner.submission()));

    assert!(matches!(
        screen.handle(
            Event::Key(KeyEvent::new(KeyCode::Char(','), KeyModifiers::NONE)),
            &mut shell,
        ),
        Action::Redraw
    ));
    poll_settings(&mut screen);
    assert!(screen.settings.as_ref().unwrap().response.is_some());

    screen.handle(
        Event::Key(KeyEvent::new(KeyCode::Down, KeyModifiers::NONE)),
        &mut shell,
    );
    screen.handle(
        Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
        &mut shell,
    );
    for _ in 0..6 {
        screen.handle(
            Event::Key(KeyEvent::new(KeyCode::Backspace, KeyModifiers::NONE)),
            &mut shell,
        );
    }
    screen.handle(Event::Paste("dark".to_owned()), &mut shell);
    screen.handle(
        Event::Key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE)),
        &mut shell,
    );
    poll_settings(&mut screen);
    assert_eq!(screen.settings.as_ref().unwrap().editing, None);
    assert_eq!(
        screen
            .settings
            .as_ref()
            .unwrap()
            .response
            .as_ref()
            .unwrap()
            .changes
            .len(),
        1
    );

    screen.handle(
        Event::Key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE)),
        &mut shell,
    );
    assert!(
        screen.settings.as_ref().unwrap().is_pending(),
        "preview was not submitted"
    );
    poll_settings(&mut screen);
    assert!(screen.settings.as_ref().unwrap().response.is_some());

    screen.handle(
        Event::Key(KeyEvent::new(KeyCode::Char('v'), KeyModifiers::NONE)),
        &mut shell,
    );
    poll_settings(&mut screen);
    assert!(
        screen
            .settings
            .as_ref()
            .unwrap()
            .response
            .as_ref()
            .unwrap()
            .changes
            .is_empty()
    );

    screen.handle(
        Event::Key(KeyEvent::new(KeyCode::Char('r'), KeyModifiers::NONE)),
        &mut shell,
    );
    poll_settings(&mut screen);
    screen.handle(
        Event::Key(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::NONE)),
        &mut shell,
    );
    poll_settings(&mut screen);
    assert!(
        screen
            .settings
            .as_ref()
            .unwrap()
            .response
            .as_ref()
            .unwrap()
            .changes
            .is_empty()
    );
    owner.join().unwrap();
}

#[test]
fn wide_shell_keeps_reference_panels_and_visible_selection() {
    let temp = tempfile::tempdir().unwrap();
    let mut workspace = local(
        None,
        [
            "config",
            "config.prod",
            "config.staging",
            "k3d-local.yaml",
            "config.bak",
        ]
        .into_iter()
        .map(|name| {
            let contents = if name == "config.prod" {
                "kind: Config\nusers: [{name: reader}, {name: reader}]\nextra-one: safe\nextra-two: safe\n"
            } else {
                ONE_USER
            };
            CliPath::File(write(temp.path(), name, contents))
        })
        .collect(),
    );
    workspace.load_all(clock()).unwrap();
    let mut view = Harness::new(shell_for(&workspace), Language::En, 208, 56);
    view.draw();
    let file_positions = view
        .shell
        .rows()
        .map(|row| view.hit(Target::File(row.id)).y)
        .collect::<Vec<_>>();
    assert_eq!(file_positions, [3, 6, 8, 10]);
    assert_eq!(view.hit(Target::Backups).y, 12);

    view.choose_tab(Tab::Users);
    view.draw();
    view.key(KeyCode::Tab);
    let text = view.draw();
    let tab = view.hit(Target::Tab(Tab::Users));
    let entry = view.hit(Target::Entry(view.shell.selected_entry().unwrap()));
    let buffer = view.terminal.backend().buffer();
    for (x, y, glyph) in [
        (0, 1, "╭"),
        (33, 1, "╮"),
        (34, 1, "╭"),
        (86, 4, "╭"),
        (0, 53, "╰"),
    ] {
        assert_eq!(buffer.cell((x, y)).unwrap().symbol(), glyph);
    }
    let indigo = Color::Rgb(49, 46, 129);
    assert_eq!(buffer.cell(tab).unwrap().bg, indigo);
    assert_eq!(buffer.cell(entry).unwrap().bg, indigo);
    assert!(view.underlined(entry) && !view.underlined(tab));
    assert_ne!(buffer.cell((87, entry.y)).unwrap().bg, indigo);
    assert_eq!(buffer.cell((1, 54)).unwrap().bg, Color::Rgb(96, 165, 250));
    assert_eq!(buffer.cell((0, 0)).unwrap().bg, Color::Rgb(79, 70, 229));
    assert_eq!(buffer.cell((0, 1)).unwrap().fg, Color::Rgb(63, 63, 70));
    assert_eq!(buffer.cell((34, 4)).unwrap().fg, Color::Rgb(63, 63, 70));
    assert_eq!(buffer.cell((86, 4)).unwrap().fg, Color::Rgb(129, 140, 248));
    let rows = text.lines().collect::<Vec<_>>();
    assert!(rows[2].contains("Problems(1,2)"));
    let severity = rows[55].find("✗ Errors: 1").unwrap();
    assert!(severity > 150 && rows[55].contains("⚠ Warnings: 2"));
    assert!(text.contains("Entry details unavailable"));
    assert!(text.contains("Users: 1") && text.contains("Open documents: 5"));

    view.resize(80, 16);
    view.draw();
    view.key(KeyCode::BackTab);
    view.key(KeyCode::BackTab);
    view.key(KeyCode::F(1));
    let summary = view.draw();
    assert!(summary.contains("File path") && summary.contains("Users: 1"));
}

#[test]
fn keyboard_tabs_show_focused_names_and_typed_availability() {
    let mut workspace = local(None, vec![]);
    let id = workspace
        .paste(
            "literal{count}\u{1b}[31m\u{07}\u{85}".into(),
            concat!(
                "kind: Config\nclusters: {wrong: shape}\ncontexts: null\ncurrent-context: '{name}'\n",
                "users: [{name: same}, {name: same}, {user: {}}, {name: 42}, broken, {name: \"shown{count}\\u001B[32m\\u0085\"}]\n",
            )
            .into(),
            clock(),
        )
        .unwrap();
    let mut view = Harness::new(shell_for(&workspace), Language::En, 120, 26);
    let text = view.draw();
    assert!(text.contains("literal{count}�[31m��"));
    assert!(text.contains("Entries unavailable"));
    assert!(text.contains("Servers: Unavailable"));
    assert!(text.contains("Users: 6"));
    assert!(text.contains("Contexts: 0"));
    assert!(text.contains("Current context: {name}"));
    assert!(text.contains("Tab Focus"));
    assert!(!text.contains('\u{1b}') && !text.contains('\u{07}') && !text.contains('\u{85}'));
    assert!(view.underlined(view.hit(Target::File(RowId::Document(id)))));

    view.key(KeyCode::Tab);
    view.key(KeyCode::Right);
    let text = view.draw();
    assert!(view.underlined(view.hit(Target::Tab(Tab::Users))));
    assert!(text.lines().filter(|line| line.contains(" same")).count() >= 2);
    for known in [
        "Unnamed entry",
        "Invalid name",
        "Invalid entry",
        "shown{count}�[32m�",
    ] {
        assert!(text.contains(known), "{known}");
    }
    view.key(KeyCode::Tab);
    view.key(KeyCode::Down);
    view.draw();
    let entry = view.shell.selected_entry().unwrap();
    assert_eq!(entry.index, 1);
    assert!(view.underlined(view.hit(Target::Entry(entry))));
    view.send(KeyEvent::new(KeyCode::BackTab, KeyModifiers::SHIFT));
    for (tab, message) in [
        (Tab::Contexts, "No entries"),
        (Tab::Linker, "Linker unavailable"),
        (Tab::Yaml, "YAML view unavailable"),
        (Tab::Problems, "Problem details unavailable"),
    ] {
        view.key(KeyCode::Right);
        assert!(view.draw().contains(message));
        assert_eq!(view.screen.tab, tab);
    }
}

#[test]
fn focus_hover_help_and_backup_expansion_preserve_the_file_selection() {
    let temp = tempfile::tempdir().unwrap();
    let visible = write(temp.path(), "sample.yaml", ONE_USER);
    let backup = write(
        temp.path(),
        "backup.bak",
        "kind: Config\nusers: [{name: duplicate}, {name: duplicate}]\nunknown: safe\n",
    );
    let mut workspace = local(
        None,
        vec![
            CliPath::File(visible.clone()),
            CliPath::File(backup.clone()),
        ],
    );
    workspace.load_all(clock()).unwrap();
    let mut view = Harness::new(shell_for(&workspace), Language::En, 120, 29);
    let text = view.draw();
    assert!(text.contains("Backups: 1"));
    assert!(!text.contains("backup.bak"));
    assert!(text.contains("✗ Errors: 1"));
    assert!(text.contains("⚠ Warnings:"));
    let reason = view
        .terminal
        .backend()
        .buffer()
        .content
        .iter()
        .any(|cell| cell.symbol() == "✗" && cell.modifier.contains(Modifier::BOLD));
    assert!(reason);

    let file = view.shell.selected_row().unwrap();
    view.key(KeyCode::Down);
    view.draw();
    let backup_target = view.hit(Target::Backups);
    assert!(view.underlined(backup_target));
    view.key(KeyCode::F(1));
    view.resize(100, 11);
    let before = view.draw();
    assert!(before.contains("Terminal help"));
    assert!(before.contains("Show or hide the backup files."));
    assert!(view.key(KeyCode::PageDown) == Action::Redraw);
    let later = view.draw();
    assert!(later.contains("Retry when the workspace view is out of date."));
    assert_ne!(before, later);
    assert!(view.key(KeyCode::Char('q')) == Action::None);
    assert!(view.send(KeyEvent::new(KeyCode::Char('c'), KeyModifiers::CONTROL)) == Action::Quit);
    assert!(view.key(KeyCode::Char(' ')) == Action::None);
    view.resize(120, 29);
    view.key(KeyCode::Esc);
    view.draw();
    assert!(view.underlined(view.hit(Target::Backups)));
    assert_eq!(view.shell.selected_row(), Some(file));
    assert!(!view.shell.backups_expanded());

    view.key(KeyCode::Char(' '));
    assert!(view.draw().contains("backup.bak"));
    let other = view.shell.rows().find(|row| row.is_backup).unwrap().id;
    let pos = view.hit(Target::File(other));
    view.mouse(MouseEventKind::Moved, pos);
    assert!(view.draw().contains(backup.to_str().unwrap()));
    assert_eq!(view.shell.selected_row(), Some(file));
    let pos = view.hit(Target::File(file));
    view.mouse(MouseEventKind::Moved, pos);
    let text = view.draw();
    assert!(text.contains("File path"));
    assert!(text.contains(visible.to_str().unwrap()));
    assert_eq!(view.shell.selected_row(), Some(file));
    view.send(KeyEvent::new(KeyCode::Char('?'), KeyModifiers::SHIFT));
    view.draw();
    let overlay = visible_text(view.terminal.backend().buffer(), view.screen.targets.help);
    assert!(overlay.contains("File path"));
    assert!(
        overlay
            .lines()
            .collect::<String>()
            .contains(visible.to_str().unwrap())
    );
    view.key(KeyCode::F(1));
    assert!(view.screen.help.is_none());
}

#[test]
fn mouse_uses_redrawn_rectangles_and_scrolls_only_the_list_under_it() {
    let mut workspace = local(None, vec![]);
    let users = (0..30)
        .map(|i| format!("  - name: user-{i}\n"))
        .collect::<String>();
    for i in 0..6 {
        workspace
            .paste(
                format!("file-{i}"),
                format!("kind: Config\nusers:\n{users}"),
                clock(),
            )
            .unwrap();
    }
    let mut view = Harness::new(shell_for(&workspace), Language::En, 120, 29);
    view.draw();
    let old = view.hit(Target::Tab(Tab::Users));
    view.resize(90, 22);
    assert!(view.mouse(MouseEventKind::Down(MouseButton::Left), old) == Action::None);
    view.draw();
    let tab = view.hit(Target::Tab(Tab::Users));
    assert_ne!(old, tab);
    assert!(view.mouse(MouseEventKind::Down(MouseButton::Left), tab) == Action::Redraw);
    assert!(view.draw().contains("user-0"));
    let first = view.shell.selected_row();
    let files = Position::new(view.screen.targets.files.x, view.screen.targets.files.y);
    view.mouse(MouseEventKind::ScrollDown, files);
    let text = view.draw();
    assert!(text.contains("file-1"));
    assert!(text.contains("user-0"));
    assert_eq!(view.screen.files.offset, 1);
    assert_eq!(view.screen.entries.offset, 0);
    assert_eq!(view.shell.selected_row(), first);

    let entries = Position::new(view.screen.targets.entries.x, view.screen.targets.entries.y);
    view.mouse(MouseEventKind::ScrollDown, entries);
    let text = view.draw();
    assert!(!text.contains("user-0"));
    assert!(text.contains("user-1"));
    assert_eq!(view.screen.files.offset, 1);
    let id = view.screen.entry_rows(&view.shell)[1].id;
    let entry = view.hit(Target::Entry(id));
    view.mouse(MouseEventKind::Down(MouseButton::Left), entry);
    view.draw();
    assert_eq!(view.shell.selected_entry(), Some(id));
    assert!(view.underlined(view.hit(Target::Entry(id))));
    view.key(KeyCode::End);
    assert!(view.draw().contains("user-29"));
    assert_eq!(view.shell.selected_entry().unwrap().index, 29);
    view.key(KeyCode::Home);
    assert!(view.draw().contains("user-0"));
    assert_eq!(view.shell.selected_entry().unwrap().index, 0);
}

#[test]
fn effective_language_controls_wide_labels_and_compact_resize() {
    let temp = tempfile::tempdir().unwrap();
    let config = write(
        temp.path(),
        "preferences.toml",
        "[general]\nlanguage = 'de'\n",
    );
    let search = || SearchEnv {
        system_folder: None,
        ..SearchEnv::new(Platform::current())
    };
    let choose = |language| {
        let loaded = HostInputs::new(
            CommonArgs {
                config: Some(config.clone()),
                lang: language,
                ..CommonArgs::default()
            },
            search(),
            None,
        )
        .load()
        .unwrap();
        crate::terminal::effective_language(&loaded)
    };
    assert_eq!(choose(None), Language::De);
    assert_eq!(choose(Some(Language::Zh)), Language::Zh);
    assert_eq!(
        crate::terminal::effective_language(&loaded(None, vec![])),
        Language::En
    );

    let mut workspace = local(None, vec![]);
    let name = format!(
        "{} · {} · {}",
        "\u{0416}".repeat(16),
        "Datenträgerstatus".repeat(4),
        "\u{6587}\u{4ef6}".repeat(30)
    );
    workspace.paste(name, ONE_USER.into(), clock()).unwrap();
    for lang in [Language::Ru, choose(None), choose(Some(Language::Zh))] {
        let mut view = Harness::new(shell_for(&workspace), lang, 80, 16);
        let text = view.draw();
        assert!(text.contains(Texts(lang).label("files")));
        let file = view.shell.selected_row();
        assert!(text.contains(Texts(lang).label("tab-users")));
        view.resize(64, 10);
        let text = view.draw();
        assert!(text.contains(Texts(lang).native("compact")));
        assert!(!text.contains(&format!("Tab {}", Texts(lang).native("shortcut-focus"))));
        assert!(!text.contains("Datenträgerstatus"));
        assert!(view.key(KeyCode::F(1)) == Action::Redraw);
        assert!(view.draw().contains(Texts(lang).native("help-title")));
        view.key(KeyCode::Esc);
        view.resize(108, 24);
        assert!(view.draw().contains(Texts(lang).label("tab-users")));
        assert_eq!(view.shell.selected_row(), file);
    }

    let mut workspace = local(None, vec![]);
    workspace
        .paste("\u{754c}".repeat(50), ONE_USER.into(), clock())
        .unwrap();
    let mut view = Harness::new(shell_for(&workspace), Language::Zh, 80, 16);
    view.draw();
    let file = view.hit(Target::File(view.shell.selected_row().unwrap()));
    let buffer = view.terminal.backend().buffer();
    assert_eq!(
        buffer.cell((file.x + 2, file.y)).unwrap().symbol(),
        "\u{754c}"
    );
    assert_eq!(buffer.cell((file.x + 3, file.y)).unwrap().symbol(), " ");
    assert_eq!(buffer.cell((80 / 3 - 1, file.y)).unwrap().symbol(), "│");
}

impl Harness {
    fn live(owner: &WorkspaceOwner) -> Self {
        wait_for(&owner.cache(), |s| s.startup == StartupState::Ready);
        let mut shell = Shell::default();
        shell.poll(&owner.cache());
        shell.initialize_selection();
        let mut view = Self::new(shell, Language::En, 110, 26);
        view.screen
            .actions
            .attach(FileActionContext::new(owner).unwrap(), 4096);
        view.draw();
        view
    }
    fn settle(&mut self, owner: &WorkspaceOwner) {
        let start = std::time::Instant::now();
        while self.screen.actions.busy() {
            self.shell.poll(&owner.cache());
            self.screen.actions.poll(&mut self.shell, &owner.cache());
            assert!(start.elapsed() < std::time::Duration::from_secs(8));
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        self.draw();
    }
}

#[test]
fn dirty_exit_is_visible_and_requires_explicit_confirmation() {
    let temp = tempfile::tempdir().unwrap();
    let file = write(temp.path(), "safe.yaml", ONE_USER);
    let owner = owner(loaded(None, vec![CliPath::File(file.clone())]));
    let mut view = Harness::live(&owner);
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
                to: "changed".into(),
            }],
            now: clock(),
        })
        .unwrap()
        .recv()
        .unwrap()
        .unwrap();
    view.shell.poll(&owner.cache());
    assert!(view.draw().contains("* safe.yaml"));
    let selected = view.shell.selected_row();
    for close in [KeyCode::Enter, KeyCode::Esc] {
        assert!(view.key(KeyCode::Char('q')) == Action::Quit);
        view.screen.actions.quit(&mut view.shell);
        view.settle(&owner);
        let text = view.draw();
        assert!(text.contains("Quit without saving?"));
        assert!(text.contains("Unsaved documents: 1"));
        assert!(view.underlined(view.hit(Target::Control(0))));
        if close == KeyCode::Esc {
            view.key(KeyCode::Right);
            view.draw();
            assert!(view.underlined(view.hit(Target::Control(1))));
            assert!(view.key(KeyCode::Char('q')) == Action::None);
        }
        view.key(close);
        view.settle(&owner);
        assert_eq!(view.shell.selected_row(), selected);
        assert_eq!(view.shell.exit_state(), crate::shell::ExitState::Running);
    }
    view.screen.actions.quit(&mut view.shell);
    view.settle(&owner);
    let discard = view.hit(Target::Control(1));
    view.mouse(MouseEventKind::Down(MouseButton::Left), discard);
    view.settle(&owner);
    assert_eq!(view.shell.exit_state(), crate::shell::ExitState::Exiting);
    owner.join().unwrap();
    assert_eq!(fs::read_to_string(file).unwrap(), ONE_USER);
}

#[test]
fn pending_materialization_and_status_keep_names_and_counts_available() {
    let temp = tempfile::tempdir().unwrap();
    let first = write(temp.path(), "first.yaml", ONE_USER);
    let second = write(temp.path(), "second.yaml", ONE_USER);
    let mut workspace = local(
        None,
        vec![CliPath::File(first.clone()), CliPath::File(second)],
    );
    let mut view = Harness::new(shell_for(&workspace), Language::En, 112, 27);
    let initial = view.draw();
    assert!(matches!(view.shell.selected_row(), Some(RowId::Source(_))));
    assert!(initial.contains("Pending load") && initial.contains("Entries unavailable"));
    workspace.load_next(clock()).unwrap();
    let mut progress = publication(&workspace, 2);
    Arc::make_mut(&mut progress).monitor = MonitorState::Reconciling { generation: 1 };
    view.shell.accept_test_snapshot(Arc::clone(&progress));
    view.draw();
    view.choose_tab(Tab::Users);
    let text = view.draw();
    let selected = view.shell.selected_row();
    assert!(matches!(selected, Some(RowId::Document(_))));
    for label in [
        "Loads attempted: 1",
        "Loads remaining: 1",
        "Checking disk files",
        "reader",
        "Users: 1",
    ] {
        assert!(text.contains(label), "{label}");
    }
    assert!(!text.contains("Workspace ready"));

    let mut incomplete = progress.as_ref().clone();
    incomplete.cursor = kubesmith_app::workspace::Cursor::from_value(3);
    incomplete.startup = StartupState::Incomplete(StartupFailure::Cancelled);
    incomplete.projection.startup_state = incomplete.startup;
    incomplete.monitor = MonitorState::Degraded {
        generation: 1,
        reason: MonitorFailure::Cancelled,
    };
    view.shell.accept_test_snapshot(Arc::new(incomplete));
    let text = view.draw();
    for label in ["Startup incomplete", "Cancelled", "reader", "Users: 1"] {
        assert!(text.contains(label), "{label}");
    }

    workspace.load_all(clock()).unwrap();
    let mut unknown = publication(&workspace, 4).as_ref().clone();
    unknown.startup = StartupState::Ready;
    unknown.projection.startup_state = unknown.startup;
    unknown.progress.remaining = Some(0);
    unknown.progress.attempted = Some(2);
    unknown.progress.reconciliation_pending = false;
    unknown.monitor = MonitorState::Degraded {
        generation: 1,
        reason: MonitorFailure::Verification,
    };
    unknown.projection.documents[0].external_state =
        ExternalState::Unknown(VerificationFailure::PermissionDenied);
    view.shell.accept_test_snapshot(Arc::new(unknown));
    let text = view.draw();
    for label in ["Disk state unknown: Access denied", "reader", "Users: 1"] {
        assert!(text.contains(label), "{label}");
    }
    assert!(!text.contains("Unchanged on disk") && !text.contains("Workspace ready"));
    assert_eq!(view.shell.selected_row(), selected);
    assert_eq!(fs::read_to_string(first).unwrap(), ONE_USER);
}

#[test]
fn stale_view_keeps_loaded_rendering_until_explicit_retry() {
    let temp = tempfile::tempdir().unwrap();
    let file = write(temp.path(), "visible.yaml", ONE_USER);
    let owner = owner(loaded(None, vec![CliPath::File(file)]));
    let cache = owner.cache();
    wait_for(&cache, |snapshot| snapshot.startup == StartupState::Ready);
    let mut shell = Shell::default();
    assert!(shell.poll(&cache));
    let mut view = Harness::new(shell, Language::En, 110, 26);
    view.draw();
    view.choose_tab(Tab::Users);
    assert!(view.draw().contains("reader"));
    view.shell.fail_test_read();
    let text = view.draw();
    assert!(
        text.contains("Workspace data is out of date")
            && text.contains("reader")
            && text.contains("r Retry")
    );
    view.key(KeyCode::F(1));
    assert!(view.key(KeyCode::Char('r')) == Action::None);
    view.key(KeyCode::Esc);
    assert!(view.key(KeyCode::Char('r')) == Action::Retry);
    assert!(view.shell.retry(&cache));
    let text = view.draw();
    assert!(!text.contains("Workspace data is out of date") && text.contains("reader"));
    owner.join().unwrap();
}

#[test]
fn empty_files_distinguish_initializing_reconciling_and_ready() {
    let workspace = local(None, vec![]);
    let mut initializing = publication(&workspace, 1).as_ref().clone();
    initializing.startup = StartupState::Initializing;
    initializing.projection.startup_state = initializing.startup;
    initializing.progress.attempted = None;
    initializing.progress.remaining = None;
    let mut shell = Shell::default();
    shell.accept_test_snapshot(Arc::new(initializing));
    let mut view = Harness::new(shell, Language::En, 100, 24);
    let text = view.draw();
    assert!(text.contains("Initializing workspace"));
    assert!(text.contains("Loads remaining: Unavailable"));
    assert!(!text.contains("No files in the workspace"));

    let mut checking = publication(&workspace, 2).as_ref().clone();
    checking.startup = StartupState::Ready;
    checking.projection.startup_state = checking.startup;
    checking.monitor = MonitorState::Reconciling { generation: 1 };
    view.shell.accept_test_snapshot(Arc::new(checking.clone()));
    let text = view.draw();
    assert!(text.contains("Checking disk files"));
    assert!(!text.contains("Workspace ready") && !text.contains("No files in the workspace"));
    checking.cursor = kubesmith_app::workspace::Cursor::from_value(3);
    checking.progress.reconciliation_pending = false;
    checking.monitor = MonitorState::Ready {
        generation: 1,
        reconciliation: 1,
    };
    view.shell.accept_test_snapshot(Arc::new(checking));
    assert!(view.draw().contains("No files in the workspace"));
}

#[cfg(unix)]
#[test]
fn displayed_aliases_use_one_producer_row_and_one_document_total() {
    let temp = tempfile::tempdir().unwrap();
    let file = write(temp.path(), "example.yaml", ONE_USER);
    let alias = temp.path().join("second-spelling.yml");
    std::os::unix::fs::symlink(&file, &alias).unwrap();
    let mut workspace = local(None, vec![CliPath::File(file), CliPath::File(alias)]);
    workspace.load_all(clock()).unwrap();
    let mut view = Harness::new(shell_for(&workspace), Language::En, 114, 28);
    let text = view.draw();
    assert!(text.contains("example.yaml"));
    assert!(!text.contains("second-spelling.yml"));
    assert!(text.contains("Files: 1 · Open documents: 1"));
    assert!(
        view.screen
            .targets
            .hits
            .iter()
            .any(|(_, target)| { matches!(target, Target::File(RowId::Document(_))) })
    );
}
mod cluster_editor;
mod contexts;
mod file_actions;
mod user_editor;
