use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::Instant;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent, MouseEventKind};
use kubesmith_app::host::HostInputs;
use kubesmith_app::workspace::{
    LoadState, OwnerRequest, RowId, StartupProgress, StartupState, WorkspaceSnapshot,
};
use kubesmith_core::cli::{CliPath, CliPaths, CommonArgs};
use kubesmith_core::discovery::Origin;
use kubesmith_core::model::{EntryKind, EntryRef, Operation};
use kubesmith_core::settings::{Platform, SearchEnv};
use ratatui::backend::TestBackend;

use crate::screen::tests::visible_text;

use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Effect {
    Set(Mode, bool),
    Flush,
    Draw,
}

use Effect::{Draw, Flush, Set};
use Mode::{AlternateScreen, BracketedPaste, HiddenCursor, MouseCapture, Raw};

const SETUP: [Effect; 5] = [
    Set(Raw, true),
    Set(AlternateScreen, true),
    Set(HiddenCursor, true),
    Set(MouseCapture, true),
    Set(BracketedPaste, true),
];
const RESTORE: [Effect; 6] = [
    Set(BracketedPaste, false),
    Set(MouseCapture, false),
    Set(HiddenCursor, false),
    Set(AlternateScreen, false),
    Set(Raw, false),
    Flush,
];

#[derive(Default)]
struct RecordingTerminal {
    effects: Vec<Effect>,
    fail: Vec<Effect>,
    trace_cleanup: bool,
    restored: Option<Sender<()>>,
    last_startup: Option<StartupState>,
    last_progress: Option<StartupProgress>,
    last_user_count: Option<usize>,
    last_exit: ExitState,
    rendered: Option<Terminal<TestBackend>>,
    frames: Vec<String>,
    settings_ready: Option<Arc<AtomicBool>>,
}

impl RecordingTerminal {
    fn record(&mut self, effect: Effect) -> io::Result<()> {
        self.effects.push(effect);
        if self.trace_cleanup && matches!(effect, Set(_, false) | Flush) {
            writeln!(io::stderr(), "{effect:?}")?;
        }
        if self.fail.contains(&effect) {
            return Err(io::Error::other("fictional terminal error"));
        }
        Ok(())
    }

    fn assert_effects(&self, parts: &[&[Effect]]) {
        assert_eq!(self.effects, parts.concat());
    }
}

impl TerminalEffects for RecordingTerminal {
    fn set_mode(&mut self, mode: Mode, enabled: bool) -> io::Result<()> {
        self.record(Set(mode, enabled))
    }

    fn flush(&mut self) -> io::Result<()> {
        self.record(Flush)?;
        if let Some(restored) = self.restored.take() {
            restored.send(()).unwrap();
        }
        Ok(())
    }

    fn draw(&mut self, shell: &Shell, screen: &mut Screen) -> io::Result<()> {
        self.last_startup = shell.snapshot().map(|snapshot| snapshot.startup);
        self.last_progress = shell.snapshot().map(|snapshot| snapshot.progress);
        self.last_user_count = shell
            .selected_document()
            .and_then(|document| document.counts.users);
        self.last_exit = shell.exit_state();
        if let Some(terminal) = self.rendered.as_mut() {
            terminal.draw(|frame| screen.draw(frame, shell)).unwrap();
            let buffer = terminal.backend().buffer();
            let text = visible_text(buffer, buffer.area);
            if text.contains("Settings · General")
                && !text.contains("Saving settings")
                && let Some(ready) = &self.settings_ready
            {
                ready.store(true, Ordering::Release);
            }
            self.frames.push(text);
        }
        self.record(Draw)
    }
}

fn isolated_search() -> SearchEnv {
    SearchEnv {
        system_folder: None,
        ..SearchEnv::new(Platform::current())
    }
}

fn empty_host() -> LoadedHost {
    HostInputs::new(CommonArgs::default(), isolated_search(), None)
        .load()
        .unwrap()
}

fn host_with_language_override(language: Language) -> LoadedHost {
    HostInputs::new(
        CommonArgs {
            lang: Some(language),
            ..CommonArgs::default()
        },
        isolated_search(),
        None,
    )
    .load()
    .unwrap()
}

fn clock() -> UnixTime {
    UnixTime::from(SystemTime::UNIX_EPOCH)
}

fn key(code: char, modifiers: KeyModifiers) -> Event {
    Event::Key(KeyEvent::new(KeyCode::Char(code), modifiers))
}

fn next_input<I>(events: &mut I) -> io::Result<Option<Event>>
where
    I: Iterator<Item = Option<Event>>,
{
    let event = events
        .next()
        .ok_or_else(|| io::Error::other("fictional input exhausted"));
    if event.as_ref().is_ok_and(Option::is_none) {
        std::thread::sleep(Duration::from_millis(1));
    }
    event
}

fn quit(_: Duration) -> io::Result<Option<Event>> {
    Ok(Some(key('q', KeyModifiers::NONE)))
}

#[test]
fn each_partial_setup_restores_every_mode_it_may_have_changed() {
    for (index, effect) in SETUP.into_iter().enumerate() {
        let mut terminal = RecordingTerminal {
            fail: vec![effect],
            ..RecordingTerminal::default()
        };
        let result = run_with_owner(
            empty_host(),
            &mut terminal,
            |_| panic!("setup reached input"),
            &AtomicBool::new(false),
            clock,
        );
        assert_eq!(result, Err(SessionError::Setup));
        terminal.assert_effects(&[&SETUP[..=index], &RESTORE[4 - index..]]);
    }
}

#[test]
fn each_cleanup_failure_allows_the_remaining_inverses() {
    for index in 0..RESTORE.len() {
        let mut terminal = RecordingTerminal {
            fail: RESTORE[..=index].to_vec(),
            ..RecordingTerminal::default()
        };
        let result = run_with_owner(
            empty_host(),
            &mut terminal,
            quit,
            &AtomicBool::new(false),
            clock,
        );
        assert_eq!(result, Err(SessionError::Cleanup));
        terminal.assert_effects(&[&SETUP, &[Draw], &RESTORE]);
    }
}

#[test]
fn input_and_draw_errors_restore_modes_even_when_cleanup_also_fails() {
    let mut terminal = RecordingTerminal {
        fail: vec![Set(MouseCapture, false)],
        ..RecordingTerminal::default()
    };
    let result = run_with_owner(
        empty_host(),
        &mut terminal,
        |_| Err(io::Error::other("fictional input error")),
        &AtomicBool::new(false),
        clock,
    );
    assert_eq!(result, Err(SessionError::Input));
    terminal.assert_effects(&[&SETUP, &[Draw], &RESTORE]);

    let mut terminal = RecordingTerminal {
        fail: vec![Draw, Set(MouseCapture, false)],
        ..RecordingTerminal::default()
    };
    let result = run_with_owner(
        empty_host(),
        &mut terminal,
        |_| panic!("failed draw reached input"),
        &AtomicBool::new(false),
        clock,
    );
    assert_eq!(result, Err(SessionError::Draw));
    terminal.assert_effects(&[&SETUP, &[Draw], &RESTORE]);
}

#[test]
fn q_and_ctrl_c_exit_successfully_with_restoration() {
    for event in [
        key('q', KeyModifiers::NONE),
        key('c', KeyModifiers::CONTROL),
    ] {
        let mut terminal = RecordingTerminal::default();
        let result = run_with_owner(
            empty_host(),
            &mut terminal,
            |_| Ok(Some(event.clone())),
            &AtomicBool::new(false),
            clock,
        );
        assert_eq!(result, Ok(()));
        terminal.assert_effects(&[&SETUP, &[Draw], &RESTORE]);
    }
}

#[test]
fn idle_and_unhandled_events_do_not_redraw_but_resize_does() {
    let owner =
        WorkspaceOwner::spawn(empty_host().into_owner_start(), HISTORY_LIMIT, clock).unwrap();
    let cache = owner.cache();
    wait_for_snapshot(&cache, StartupState::Ready);
    let mut terminal = RecordingTerminal::default();
    let mut events = [
        None,
        Some(key('x', KeyModifiers::NONE)),
        Some(Event::Resize(72, 22)),
        None,
        Some(key('q', KeyModifiers::NONE)),
    ]
    .into_iter()
    .chain(std::iter::repeat_n(None, 10));
    let result = run_session(
        &mut terminal,
        |timeout| {
            assert!(!timeout.is_zero() && timeout <= Duration::from_millis(100));
            next_input(&mut events)
        },
        &owner,
        &AtomicBool::new(false),
        Language::En,
        1024,
        Default::default(),
    );
    owner.join().unwrap();
    assert_eq!(result, Ok(()));
    terminal.assert_effects(&[&SETUP, &[Draw, Draw], &RESTORE]);
}

#[test]
fn help_scroll_redraws_only_when_the_visible_lines_move() {
    let owner =
        WorkspaceOwner::spawn(empty_host().into_owner_start(), HISTORY_LIMIT, clock).unwrap();
    let cache = owner.cache();
    wait_for_snapshot(&cache, StartupState::Ready);
    let mut terminal = RecordingTerminal {
        rendered: Some(Terminal::new(TestBackend::new(65, 12)).unwrap()),
        ..RecordingTerminal::default()
    };
    let press = |code| Event::Key(KeyEvent::new(code, KeyModifiers::NONE));
    let wheel = |kind| {
        Event::Mouse(MouseEvent {
            kind,
            column: 10,
            row: 5,
            modifiers: KeyModifiers::NONE,
        })
    };
    let mut events = [
        press(KeyCode::F(1)),
        press(KeyCode::PageDown),
        press(KeyCode::End),
        press(KeyCode::End),
        wheel(MouseEventKind::ScrollUp),
        wheel(MouseEventKind::ScrollDown),
        press(KeyCode::PageUp),
        press(KeyCode::Home),
        wheel(MouseEventKind::ScrollUp),
        press(KeyCode::Down),
        press(KeyCode::Up),
        key('c', KeyModifiers::CONTROL),
    ]
    .into_iter()
    .map(Some)
    .chain(std::iter::repeat_n(None, 10));
    let result = run_session(
        &mut terminal,
        |_| next_input(&mut events),
        &owner,
        &AtomicBool::new(false),
        Language::En,
        1024,
        Default::default(),
    );
    owner.join().unwrap();
    assert_eq!(result, Ok(()));

    let frames = &terminal.frames;
    assert_eq!(frames.len(), 10, "one redraw per scroll that moves");
    let context = "Select a file to browse its contents.";
    let tail = "F1 opens help during input.";
    assert!(!frames[0].contains("Terminal help"));
    assert!(
        frames[1..]
            .iter()
            .all(|frame| frame.contains("Terminal help"))
    );
    assert!(frames[1].contains(context));
    assert_ne!(frames[1], frames[2]);
    assert!(frames[3].contains(tail));
    assert_ne!(frames[3], frames[4]);
    assert_eq!(frames[3], frames[5]);
    assert!(frames[7].contains(context));
    assert!(!frames[8].contains(context));
    assert!(frames[9].contains(context));
}

#[test]
fn settings_shortcut_loads_the_host_owned_editor_projection() {
    for (width, height) in [(208, 56), (80, 24), (65, 12)] {
        let owner =
            WorkspaceOwner::spawn(empty_host().into_owner_start(), HISTORY_LIMIT, clock).unwrap();
        let cache = owner.cache();
        wait_for_snapshot(&cache, StartupState::Ready);
        let settings_ready = Arc::new(AtomicBool::new(false));
        let mut terminal = RecordingTerminal {
            rendered: Some(Terminal::new(TestBackend::new(width, height)).unwrap()),
            settings_ready: Some(Arc::clone(&settings_ready)),
            ..RecordingTerminal::default()
        };
        let mut events = vec![Some(Event::Key(KeyEvent::new(
            KeyCode::Char(','),
            KeyModifiers::NONE,
        )))]
        .into_iter()
        .chain([
            Some(Event::Key(KeyEvent::new(
                KeyCode::Right,
                KeyModifiers::NONE,
            ))),
            Some(Event::Key(KeyEvent::new(
                KeyCode::Right,
                KeyModifiers::NONE,
            ))),
            Some(Event::Key(KeyEvent::new(
                KeyCode::Right,
                KeyModifiers::NONE,
            ))),
            Some(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))),
            None,
            Some(key('q', KeyModifiers::NONE)),
        ])
        .chain(std::iter::repeat_n(None, 20));
        let settings_deadline = Instant::now() + Duration::from_secs(5);
        let mut opened = false;
        let result = run_session(
            &mut terminal,
            |_| {
                if !opened {
                    opened = true;
                    return next_input(&mut events);
                }
                if !settings_ready.load(Ordering::Acquire) {
                    if Instant::now() >= settings_deadline {
                        return Err(io::Error::other("settings response timeout"));
                    }
                    std::thread::sleep(Duration::from_millis(1));
                    return Ok(None);
                }
                next_input(&mut events)
            },
            &owner,
            &AtomicBool::new(false),
            Language::En,
            1024,
            Default::default(),
        );
        owner.join().unwrap();
        assert_eq!(result, Ok(()));
        assert!(
            terminal
                .frames
                .iter()
                .any(|frame| frame.contains("Settings"))
        );
        assert!(
            terminal
                .frames
                .iter()
                .any(|frame| frame.contains("Secret argument patterns"))
        );
        assert!(
            terminal
                .frames
                .iter()
                .any(|frame| frame.contains("Secret environment patterns"))
        );
    }
}

#[test]
fn settings_override_is_visible_and_not_editable_in_tui() {
    let owner = WorkspaceOwner::spawn(
        host_with_language_override(Language::En).into_owner_start(),
        HISTORY_LIMIT,
        clock,
    )
    .unwrap();
    let cache = owner.cache();
    wait_for_snapshot(&cache, StartupState::Ready);
    let settings_ready = Arc::new(AtomicBool::new(false));
    let mut terminal = RecordingTerminal {
        rendered: Some(Terminal::new(TestBackend::new(80, 24)).unwrap()),
        settings_ready: Some(Arc::clone(&settings_ready)),
        ..RecordingTerminal::default()
    };
    let mut events = vec![Some(Event::Key(KeyEvent::new(
        KeyCode::Char(','),
        KeyModifiers::NONE,
    )))]
    .into_iter()
    .chain([
        Some(Event::Key(KeyEvent::new(
            KeyCode::Enter,
            KeyModifiers::NONE,
        ))),
        Some(Event::Key(KeyEvent::new(KeyCode::Esc, KeyModifiers::NONE))),
        None,
        Some(key('q', KeyModifiers::NONE)),
    ])
    .chain(std::iter::repeat_n(None, 20));
    let settings_deadline = Instant::now() + Duration::from_secs(5);
    let mut opened = false;
    let result = run_session(
        &mut terminal,
        |_| {
            if !opened {
                opened = true;
                return next_input(&mut events);
            }
            if !settings_ready.load(Ordering::Acquire) {
                if Instant::now() >= settings_deadline {
                    return Err(io::Error::other("settings response timeout"));
                }
                std::thread::sleep(Duration::from_millis(1));
                return Ok(None);
            }
            next_input(&mut events)
        },
        &owner,
        &AtomicBool::new(false),
        Language::En,
        1024,
        Default::default(),
    );
    owner.join().unwrap();
    assert_eq!(result, Ok(()));
    assert!(
        terminal
            .frames
            .iter()
            .any(|frame| frame.contains("Active override"))
    );
}

fn wait_for_snapshot(cache: &WorkspaceCache, state: StartupState) -> Arc<WorkspaceSnapshot> {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        let snapshot = cache.snapshot();
        if snapshot.startup == state {
            return snapshot;
        }
        assert!(
            Instant::now() < deadline,
            "last startup state: {:?}",
            snapshot.startup
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn write_config(root: &Path, path: &str) -> PathBuf {
    let file = root.join(path);
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(
        &file,
        "apiVersion: v1\nkind: Config\nusers: [{name: reader, user: {}}]\n",
    )
    .unwrap();
    file
}

struct ClockGate {
    allow: usize,
    entered: Sender<()>,
    release: Receiver<()>,
}

static CLOCK_GATE: Mutex<Option<ClockGate>> = Mutex::new(None);

fn paused_clock() -> UnixTime {
    let gate = {
        let mut slot = CLOCK_GATE.lock().unwrap();
        if let Some(gate) = slot.as_mut()
            && gate.allow > 0
        {
            gate.allow -= 1;
            return clock();
        }
        slot.take()
    };
    if let Some(gate) = gate {
        gate.entered.send(()).unwrap();
        gate.release.recv_timeout(Duration::from_secs(10)).unwrap();
    }
    clock()
}

#[test]
fn input_draw_and_restoration_continue_while_owner_loading_is_paused() {
    let temp = tempfile::tempdir().unwrap();
    let first = write_config(temp.path(), "first.yaml");
    let second = write_config(temp.path(), "second.yaml");
    let args = CommonArgs {
        paths: CliPaths(vec![CliPath::File(first), CliPath::File(second)]),
        ..CommonArgs::default()
    };
    let host = HostInputs::new(args, isolated_search(), None)
        .load()
        .unwrap();
    let (enter_tx, enter_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    *CLOCK_GATE.lock().unwrap() = Some(ClockGate {
        allow: 1,
        entered: enter_tx,
        release: release_rx,
    });
    let (restored_tx, restored_rx) = mpsc::channel();

    let session = std::thread::spawn(move || {
        let mut terminal = RecordingTerminal {
            restored: Some(restored_tx),
            rendered: Some(Terminal::new(TestBackend::new(108, 24)).unwrap()),
            ..RecordingTerminal::default()
        };
        let mut keys = [KeyCode::Tab, KeyCode::Right, KeyCode::Tab].into_iter();
        let mut first_input = true;
        let result = run_with_owner(
            host,
            &mut terminal,
            |timeout| {
                if std::mem::take(&mut first_input) {
                    enter_rx.recv_timeout(Duration::from_secs(5)).unwrap();
                }
                if let Some(code) = keys.next() {
                    Ok(Some(Event::Key(KeyEvent::new(code, KeyModifiers::NONE))))
                } else {
                    quit(timeout)
                }
            },
            &AtomicBool::new(false),
            paused_clock,
        );
        (result, terminal)
    });
    restored_rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(!session.is_finished());
    release_tx.send(()).unwrap();
    let (result, terminal) = session.join().unwrap();
    assert_eq!(result, Ok(()));
    assert_eq!(terminal.last_startup, Some(StartupState::Loading));
    let progress = terminal.last_progress.unwrap();
    assert_eq!(progress.attempted, Some(1));
    assert_eq!(progress.remaining, Some(1));
    assert!(progress.reconciliation_pending);
    assert_eq!(terminal.last_user_count, Some(1));
    let buffer = terminal.rendered.as_ref().unwrap().backend().buffer();
    let text = visible_text(buffer, buffer.area);
    for label in [
        "Loads attempted: 1",
        "Loads remaining: 1",
        "reader",
        "Users: 1",
    ] {
        assert!(text.contains(label), "{label}");
    }
    assert!(!text.contains("Workspace ready"));
    terminal.assert_effects(&[&SETUP, &[Draw, Draw, Draw, Draw], &RESTORE]);
}

#[test]
fn q_checks_dirty_state_published_during_input_wait() {
    let owner =
        WorkspaceOwner::spawn(empty_host().into_owner_start(), HISTORY_LIMIT, clock).unwrap();
    let cache = owner.cache();
    owner
        .submit(OwnerRequest::Paste {
            name: "example".into(),
            text: "kind: Config\nusers: [{name: reader, user: {}}]\n".into(),
            now: clock(),
        })
        .unwrap()
        .recv_timeout(Duration::from_secs(5))
        .unwrap()
        .unwrap();
    let loaded = cache.snapshot();
    let document = &loaded.projection.documents[0];
    let mut first_input = true;
    let mut terminal = RecordingTerminal {
        rendered: Some(Terminal::new(TestBackend::new(108, 24)).unwrap()),
        ..RecordingTerminal::default()
    };
    let mut waits = 0;
    let result = run_session(
        &mut terminal,
        |timeout| {
            if !std::mem::take(&mut first_input) {
                waits += 1;
                if waits < 50 {
                    std::thread::sleep(Duration::from_millis(2));
                    return Ok(None);
                }
                return Err(io::Error::other("end of fictional input"));
            }
            owner
                .submit(OwnerRequest::Apply {
                    id: document.id,
                    revision: document.revision,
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
                .recv_timeout(Duration::from_secs(5))
                .unwrap()
                .unwrap();
            quit(timeout)
        },
        &owner,
        &AtomicBool::new(false),
        Language::En,
        1024,
        Default::default(),
    );
    assert_eq!(cache.snapshot().projection.totals.changed_document_count, 1);
    owner.join().unwrap();
    assert_eq!(result, Err(SessionError::Input));
    assert_eq!(terminal.last_exit, ExitState::Running);
    assert!(
        terminal
            .frames
            .last()
            .unwrap()
            .contains("Unsaved documents: 1")
    );
    assert!(terminal.effects.ends_with(&RESTORE));
}

#[test]
fn local_owner_keeps_additive_order_and_the_first_alias_with_loaded_settings() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let home = root.join("home");
    let default = write_config(&home, ".kube/config");
    let home_backup = write_config(&home, ".kube/config.bak");
    let default_alias = home.join(".kube/../.kube/config");
    let settings_file = write_config(root, "settings-file.yaml");
    let settings_scan = write_config(root, "settings-dir/scanned.yaml");
    let environment = write_config(root, "environment.yaml");
    let position = write_config(root, "positional.yaml");
    let cli_file = write_config(root, "cli-file.yaml");
    let cli_scan = write_config(root, "cli-dir/scanned.yaml");
    let settings_path = root.join("settings.toml");
    std::fs::write(
        &settings_path,
        format!(
            "[general]\nlanguage = 'de'\n[sources]\nfiles = ['{}', '{}']\nfolders = ['{}']\n",
            default_alias.display(),
            settings_file.display(),
            settings_scan.parent().unwrap().display(),
        ),
    )
    .unwrap();
    let args = CommonArgs {
        config: Some(settings_path.clone()),
        paths: CliPaths(vec![
            CliPath::Positional(position.clone()),
            CliPath::File(cli_file.clone()),
            CliPath::Folder(cli_scan.parent().unwrap().to_path_buf()),
            CliPath::File(default_alias.clone()),
        ]),
        ..CommonArgs::default()
    };
    let search = SearchEnv {
        home: Some(home),
        ..isolated_search()
    };
    let env = std::env::join_paths([&default_alias, &environment]).unwrap();
    let loaded = HostInputs::new(args, search, Some(env)).load().unwrap();
    std::fs::write(settings_path, "[general]\nlanguage = 'es'\n").unwrap();

    let owner = start_owner(loaded, clock).unwrap();
    let snapshot = wait_for_snapshot(&owner.cache(), StartupState::Ready);
    owner.join().unwrap();

    let projection = &snapshot.projection;
    let expected = [
        (default, Origin::DefaultFile),
        (home_backup, Origin::DefaultFolder),
        (settings_file, Origin::File),
        (settings_scan, Origin::Folder),
        (environment, Origin::KubeconfigEnv),
        (position, Origin::File),
        (cli_file, Origin::File),
        (cli_scan, Origin::Folder),
    ];
    assert_eq!(projection.sources.len(), expected.len());
    assert_eq!(projection.totals.open_document_count, expected.len());
    assert_eq!(projection.totals.backup_row_count, 1);
    for ((path, origin), (source, row)) in expected
        .iter()
        .zip(projection.sources.iter().zip(&projection.rows))
    {
        assert_eq!(source.display_path.as_ref(), Some(path));
        assert_eq!(source.origin, *origin);
        assert_eq!(source.load_state, LoadState::Loaded);
        assert_eq!(row.primary_source, Some(source.id));
        assert_eq!(row.id, RowId::Document(source.document_id.unwrap()));
    }
    assert_eq!(projection.rows.len(), expected.len());
    assert_eq!(
        snapshot.settings.as_ref().unwrap().language.value,
        LanguageSetting::Fixed(Language::De)
    );
}

#[test]
fn panic_is_replaced_with_a_safe_failure_after_restoration() {
    let output = Command::new(std::env::current_exe().unwrap())
        .args([
            "--ignored",
            "--exact",
            "terminal::tests::panic_child",
            "--nocapture",
        ])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(
        String::from_utf8_lossy(&output.stderr),
        concat!(
            "Set(BracketedPaste, false)\nSet(MouseCapture, false)\nSet(HiddenCursor, false)\nSet(AlternateScreen, false)\n",
            "Set(Raw, false)\nFlush\nkubesmith: The terminal session failed.\n",
        )
    );
    assert!(!String::from_utf8_lossy(&output.stdout).contains("fictional-private-panic-token"));
}

#[test]
#[ignore = "subprocess fixture"]
fn panic_child() {
    panic::set_hook(Box::new(|_| eprintln!("previous panic hook")));
    run_child(|_| panic!("fictional-private-panic-token"));
}

#[test]
#[ignore = "PTY subprocess fixture"]
fn input_error_child() {
    run_child(|_| Err(io::Error::other("fictional-private-input-error")));
}

fn run_child(failure: fn(Duration) -> io::Result<Option<Event>>) -> ! {
    let mut keys = [KeyCode::F(2), KeyCode::Down, KeyCode::Down, KeyCode::Enter].into_iter();
    let mut submitted = false;
    let input = move |timeout| {
        if let Some(key) = keys.next() {
            return Ok(Some(Event::Key(KeyEvent::new(key, KeyModifiers::NONE))));
        }
        if !std::mem::replace(&mut submitted, true) {
            return Ok(Some(Event::Paste("fictional-private-YAML".into())));
        }
        failure(timeout)
    };
    let result = if io::stdin().is_terminal() && io::stdout().is_terminal() {
        run_interactive(empty_host(), &mut NativeTerminal::default(), input)
    } else {
        let mut terminal = RecordingTerminal {
            trace_cleanup: true,
            ..RecordingTerminal::default()
        };
        run_interactive(empty_host(), &mut terminal, input)
    };
    std::process::exit(i32::from(result != ExitCode::SUCCESS));
}

#[test]
fn cluster_editor_input_failure_restores_terminal_with_draft_open() {
    let root = tempfile::tempdir().unwrap();
    let file = crate::shell::tests::write(root.path(), "config.yaml", "kind: Config\n");
    let owner =
        crate::shell::tests::owner(crate::shell::tests::loaded(None, vec![CliPath::File(file)]));
    wait_for_snapshot(&owner.cache(), StartupState::Ready);
    let mut terminal = RecordingTerminal {
        rendered: Some(Terminal::new(TestBackend::new(80, 24)).unwrap()),
        ..RecordingTerminal::default()
    };
    let mut input = [
        Event::Key(KeyEvent::new(KeyCode::F(3), KeyModifiers::NONE)),
        Event::Paste("fictional".into()),
    ]
    .into_iter();
    let result = run_session(
        &mut terminal,
        |_| {
            input
                .next()
                .map(Some)
                .ok_or_else(|| io::Error::other("input failure"))
        },
        &owner,
        &AtomicBool::new(false),
        Language::En,
        1024,
        Default::default(),
    );
    assert_eq!(result, Err(SessionError::Input));
    assert!(terminal.frames.last().unwrap().contains("fictional"));
    assert!(terminal.effects.ends_with(&RESTORE));
    owner.join().unwrap();
}
