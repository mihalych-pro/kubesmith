//! Terminal effects and the local workspace session.

use std::io::{self, Stdout, Write};
use std::panic::{self, AssertUnwindSafe};
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime};

use crossterm::cursor::{Hide, Show};
use crossterm::event::{self, DisableMouseCapture, EnableMouseCapture, Event};
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use crossterm::{Command, ExecutableCommand};
use kubesmith_app::commands::{FileActionContext, SettingsContext};
use kubesmith_app::host::LoadedHost;
use kubesmith_app::workspace::{WorkspaceCache, WorkspaceOwner};
use kubesmith_core::i18n::{self, Language};
use kubesmith_core::inspect::time::UnixTime;
use kubesmith_core::settings::{ColorDepth, LanguageSetting, ThemeMode, ThemeSchemeSource};
use ratatui::Terminal;
use ratatui::backend::{Backend, CrosstermBackend};

use crate::screen::{Action, Screen};
use crate::shell::{ExitState, Shell};
use crate::terminal_theme::TerminalColors;

const HISTORY_LIMIT: usize = 100;
const INPUT_TIMEOUT: Duration = Duration::from_millis(100);

pub(super) fn run(host: LoadedHost) -> ExitCode {
    run_interactive(host, &mut NativeTerminal::default(), terminal_input)
}

fn run_interactive(
    host: LoadedHost,
    terminal: &mut impl TerminalEffects,
    input: impl FnMut(Duration) -> io::Result<Option<Event>>,
) -> ExitCode {
    let language = effective_language(&host);
    let theme = theme_settings(&host);
    let failure = i18n::text("tui", "session-failed", language)
        .and_then(|entry| entry.field("message"))
        .unwrap_or("The terminal session failed.");

    let panicked = Arc::new(AtomicBool::new(false));
    let panic_notice = Arc::clone(&panicked);
    // Let unwinding release terminal IO locks. Report the failure after cleanup.
    panic::set_hook(Box::new(move |_| {
        panic_notice.store(true, Ordering::Release)
    }));

    let result = run_with_owner_theme(host, theme, terminal, input, &panicked, || {
        UnixTime::from(SystemTime::now())
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => {
            let _ = writeln!(io::stderr(), "kubesmith: {failure}");
            ExitCode::from(crate::ERROR_EXIT_CODE)
        }
    }
}

pub(super) fn effective_language(host: &LoadedHost) -> Language {
    match host.settings().language().value {
        LanguageSetting::Fixed(language) => language,
        LanguageSetting::System => Language::En,
    }
}

#[derive(Clone)]
struct ThemeSettings {
    mode: ThemeMode,
    dark_scheme: String,
    light_scheme: String,
    source: ThemeSchemeSource,
    scheme: String,
    color_depth: ColorDepth,
}

impl Default for ThemeSettings {
    fn default() -> Self {
        Self {
            mode: ThemeMode::Dark,
            dark_scheme: "kubesmith-dark".to_owned(),
            light_scheme: "kubesmith-light".to_owned(),
            source: ThemeSchemeSource::App,
            scheme: "kubesmith-dark".to_owned(),
            color_depth: ColorDepth::Auto,
        }
    }
}

fn theme_settings(host: &LoadedHost) -> ThemeSettings {
    ThemeSettings {
        mode: host.settings().theme().value,
        dark_scheme: host.settings().dark_scheme().value,
        light_scheme: host.settings().light_scheme().value,
        source: host.settings().tui_scheme_source().value,
        scheme: host.settings().tui_scheme().value,
        color_depth: host.settings().color_depth().value,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SessionError {
    OwnerStart,
    Setup,
    Input,
    Draw,
    Cleanup,
    Panic,
}

#[cfg(test)]
fn run_with_owner(
    host: LoadedHost,
    terminal: &mut impl TerminalEffects,
    input: impl FnMut(Duration) -> io::Result<Option<Event>>,
    panicked: &AtomicBool,
    clock: fn() -> UnixTime,
) -> Result<(), SessionError> {
    let theme = theme_settings(&host);
    run_with_owner_theme(host, theme, terminal, input, panicked, clock)
}

fn run_with_owner_theme(
    host: LoadedHost,
    theme: ThemeSettings,
    terminal: &mut impl TerminalEffects,
    input: impl FnMut(Duration) -> io::Result<Option<Event>>,
    panicked: &AtomicBool,
    clock: fn() -> UnixTime,
) -> Result<(), SessionError> {
    let language = effective_language(&host);
    let limit = host.settings().scan_options().size_limit;
    let patterns = crate::screen::Patterns::from_settings(host.settings());
    let owner = start_owner(host, clock)?;
    let session = panic::catch_unwind(AssertUnwindSafe(|| {
        run_session_with_theme(
            terminal, input, &owner, panicked, language, limit, patterns, theme,
        )
    }));
    let joined = owner.join().map_err(discard_panic);
    session.map_err(discard_panic)?.and(joined)
}

fn start_owner(host: LoadedHost, clock: fn() -> UnixTime) -> Result<WorkspaceOwner, SessionError> {
    WorkspaceOwner::spawn(host.into_owner_start(), HISTORY_LIMIT, clock)
        .map_err(|_| SessionError::OwnerStart)
}

fn discard_panic(payload: Box<dyn std::any::Any + Send>) -> SessionError {
    // Do not run a destructor supplied by a panic payload.
    std::mem::forget(payload);
    SessionError::Panic
}

#[cfg(test)]
fn run_session(
    terminal: &mut impl TerminalEffects,
    input: impl FnMut(Duration) -> io::Result<Option<Event>>,
    owner: &WorkspaceOwner,
    panicked: &AtomicBool,
    language: Language,
    limit: u64,
    patterns: crate::screen::Patterns,
) -> Result<(), SessionError> {
    run_session_with_theme(
        terminal,
        input,
        owner,
        panicked,
        language,
        limit,
        patterns,
        ThemeSettings::default(),
    )
}

#[allow(clippy::too_many_arguments)]
fn run_session_with_theme(
    terminal: &mut impl TerminalEffects,
    input: impl FnMut(Duration) -> io::Result<Option<Event>>,
    owner: &WorkspaceOwner,
    panicked: &AtomicBool,
    language: Language,
    limit: u64,
    patterns: crate::screen::Patterns,
    theme: ThemeSettings,
) -> Result<(), SessionError> {
    let mut session = Session {
        terminal,
        attempted_modes: 0,
    };
    let result = session.setup().and_then(|terminal_colors| {
        let mut shell = Shell::default();
        let mut screen = Screen::new(language);
        screen.configure_palette(
            theme.mode,
            &theme.dark_scheme,
            &theme.light_scheme,
            theme.source,
            &theme.scheme,
            theme.color_depth,
            terminal_colors,
        );
        screen.patterns = patterns;
        let context = FileActionContext::new(owner).map_err(|_| SessionError::OwnerStart)?;
        screen.actions.attach(context, limit);
        screen.attach_settings(SettingsContext::new(owner.submission()));
        let result = run_loop(
            session.terminal,
            input,
            &owner.cache(),
            panicked,
            &mut shell,
            &mut screen,
        );
        shell.stop();
        result
    });
    result.and(session.restore())
}

fn run_loop(
    terminal: &mut impl TerminalEffects,
    mut input: impl FnMut(Duration) -> io::Result<Option<Event>>,
    cache: &WorkspaceCache,
    panicked: &AtomicBool,
    shell: &mut Shell,
    screen: &mut Screen,
) -> Result<(), SessionError> {
    let mut redraw = true;
    loop {
        if panicked.load(Ordering::Acquire) {
            return Err(SessionError::Panic);
        }
        let changed = shell.poll(cache);
        let completed = screen.actions.poll(shell, cache)
            | screen.poll_editor(shell, cache)
            | screen.poll_yaml(shell, cache)
            | screen.poll_settings();
        if shell.exit_state() == ExitState::Exiting {
            return Ok(());
        }
        let selected = shell.initialize_selection();
        let links = screen.poll_links(shell);
        if redraw || changed || selected || completed || links {
            terminal
                .draw(shell, screen)
                .map_err(|_| SessionError::Draw)?;
        }
        redraw = match input(INPUT_TIMEOUT).map_err(|_| SessionError::Input)? {
            Some(event) => match screen.handle(event, shell) {
                Action::None => false,
                Action::Redraw => true,
                Action::Retry => shell.retry(cache),
                Action::Quit => {
                    shell.poll(cache);
                    screen.actions.quit(shell);
                    false
                }
            },
            None => false,
        };
        if shell.exit_state() == ExitState::Exiting {
            return Ok(());
        }
    }
}

fn terminal_input(timeout: Duration) -> io::Result<Option<Event>> {
    if event::poll(timeout)? {
        event::read().map(Some)
    } else {
        Ok(None)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Mode {
    Raw,
    AlternateScreen,
    HiddenCursor,
    MouseCapture,
    BracketedPaste,
}

const MODES: [Mode; 5] = [
    Mode::Raw,
    Mode::AlternateScreen,
    Mode::HiddenCursor,
    Mode::MouseCapture,
    Mode::BracketedPaste,
];

trait TerminalEffects {
    fn set_mode(&mut self, mode: Mode, enabled: bool) -> io::Result<()>;
    fn flush(&mut self) -> io::Result<()>;
    fn draw(&mut self, shell: &Shell, screen: &mut Screen) -> io::Result<()>;
    fn probe_theme(&mut self) -> Option<TerminalColors> {
        None
    }
}

struct Session<'a, T: TerminalEffects> {
    terminal: &'a mut T,
    attempted_modes: usize,
}

impl<T: TerminalEffects> Session<'_, T> {
    fn setup(&mut self) -> Result<Option<TerminalColors>, SessionError> {
        for mode in MODES {
            // A write can change the terminal before it reports an error.
            self.attempted_modes += 1;
            self.terminal
                .set_mode(mode, true)
                .map_err(|_| SessionError::Setup)?;
        }
        Ok(self.terminal.probe_theme())
    }

    fn restore(&mut self) -> Result<(), SessionError> {
        let count = std::mem::take(&mut self.attempted_modes);
        if count == 0 {
            return Ok(());
        }
        let mut failed = false;
        for &mode in MODES[..count].iter().rev() {
            failed |= self.terminal.set_mode(mode, false).is_err();
        }
        failed |= self.terminal.flush().is_err();
        if failed {
            Err(SessionError::Cleanup)
        } else {
            Ok(())
        }
    }
}

impl<T: TerminalEffects> Drop for Session<'_, T> {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

#[derive(Default)]
struct NativeTerminal {
    surface: Option<Terminal<CrosstermBackend<Stdout>>>,
}

impl TerminalEffects for NativeTerminal {
    fn set_mode(&mut self, mode: Mode, enabled: bool) -> io::Result<()> {
        match (mode, enabled) {
            (Mode::Raw, true) => enable_raw_mode(),
            (Mode::Raw, false) => disable_raw_mode(),
            (Mode::AlternateScreen, true) => execute(EnterAlternateScreen),
            (Mode::AlternateScreen, false) => execute(LeaveAlternateScreen),
            (Mode::HiddenCursor, true) => execute(Hide),
            (Mode::HiddenCursor, false) => execute(Show),
            (Mode::MouseCapture, true) => execute(EnableMouseCapture),
            (Mode::MouseCapture, false) => execute(DisableMouseCapture),
            (Mode::BracketedPaste, enabled) => {
                #[cfg(windows)]
                if !event::EnableBracketedPaste.is_ansi_code_supported() {
                    return Ok(());
                }
                if enabled {
                    execute(event::EnableBracketedPaste)
                } else {
                    execute(event::DisableBracketedPaste)
                }
            }
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        io::stdout().flush()
    }

    fn probe_theme(&mut self) -> Option<TerminalColors> {
        crate::terminal_theme::query()
    }

    fn draw(&mut self, shell: &Shell, screen: &mut Screen) -> io::Result<()> {
        let terminal = match &mut self.surface {
            Some(surface) => surface,
            slot => slot.insert(Terminal::new(CrosstermBackend::new(io::stdout()))?),
        };
        // The session owns cursor changes.
        terminal.autoresize()?;
        let mut frame = terminal.get_frame();
        screen.draw(&mut frame, shell);
        terminal.flush()?;
        terminal.swap_buffers();
        Backend::flush(terminal.backend_mut())
    }
}

fn execute(command: impl Command) -> io::Result<()> {
    #[cfg(windows)]
    if !command.is_ansi_code_supported() {
        // Run native console commands even if stdout cannot flush.
        return command.execute_winapi();
    }
    io::stdout().execute(command).map(drop)
}

#[cfg(test)]
mod tests;
