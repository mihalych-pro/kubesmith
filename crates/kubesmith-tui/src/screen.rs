//! Terminal navigation, focus and hit targets from the last frame.

mod actions;
mod cluster;
mod contexts;
pub(crate) use cluster::user::Patterns;
mod render;
mod settings;
mod text;
mod yaml;

use crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use kubesmith_app::workspace::{
    EntryCollection, EntryId, EntrySummary, FileRow, RowId, WorkspaceId,
};
use kubesmith_core::settings::{ColorDepth, ThemeMode, ThemeSchemeSource};
use kubesmith_core::{i18n::Language, model::EntryKind};
use ratatui::layout::{Position, Rect};

use crate::shell::Shell;
use crate::terminal_theme::TerminalColors;

use text::Texts;

#[cfg(test)]
pub(crate) mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Action {
    None,
    Redraw,
    Quit,
    Retry,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Focus {
    #[default]
    Files,
    Tabs,
    Entries,
}

impl Focus {
    fn next(self, reverse: bool) -> Self {
        match (self, reverse) {
            (Self::Files, false) | (Self::Entries, true) => Self::Tabs,
            (Self::Tabs, false) | (Self::Files, true) => Self::Entries,
            (Self::Entries, false) | (Self::Tabs, true) => Self::Files,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Tab {
    #[default]
    Servers,
    Users,
    Contexts,
    Linker,
    Yaml,
    Problems,
}

impl Tab {
    const ALL: [Self; 6] = [
        Self::Servers,
        Self::Users,
        Self::Contexts,
        Self::Linker,
        Self::Yaml,
        Self::Problems,
    ];

    fn key(self) -> &'static str {
        match self {
            Self::Servers => "tab-servers",
            Self::Users => "tab-users",
            Self::Contexts => "tab-contexts",
            Self::Linker => "tab-linker",
            Self::Yaml => "tab-yaml",
            Self::Problems => "tab-problems",
        }
    }

    fn kind(self) -> Option<EntryKind> {
        match self {
            Self::Servers => Some(EntryKind::Cluster),
            Self::Users => Some(EntryKind::User),
            Self::Contexts => Some(EntryKind::Context),
            _ => None,
        }
    }

    fn move_by(self, right: bool) -> Self {
        let index = Self::ALL
            .iter()
            .position(|tab| *tab == self)
            .unwrap_or_default();
        let delta = if right { 1 } else { Self::ALL.len() - 1 };
        Self::ALL[(index + delta) % Self::ALL.len()]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Target {
    File(RowId),
    Backups,
    Tab(Tab),
    Entry(EntryId),
    Menu,
    Command(cluster::Command),
    Server(cluster::Control),
    User(cluster::user::Control),
    Context(contexts::Control),
    LinkNode(EntryId),
    Answer(bool),
    Control(usize),
    Files,
    Entries,
}

impl Target {
    fn help_key(self) -> &'static str {
        match self {
            Self::File(_) | Self::Files => "files",
            Self::Backups => "group-backups",
            Self::Tab(tab) => tab.key(),
            Self::Entry(_) | Self::Entries => "entry-name",
            Self::Command(command) => command.label().1,
            Self::Server(control) => control.key(),
            Self::User(_) => "user-terminal-help",
            Self::Context(control) => control.key(),
            Self::LinkNode(_) => "linker-terminal-help",
            Self::Answer(_) => "cluster-review",
            Self::Menu | Self::Control(_) => "file-action-menu",
        }
    }
}

#[derive(Clone, Copy)]
enum FileItem<'a> {
    Row(&'a FileRow),
    Backups,
}

impl FileItem<'_> {
    fn target(self) -> Target {
        match self {
            Self::Row(row) => Target::File(row.id),
            Self::Backups => Target::Backups,
        }
    }

    fn height(self, selected: Option<RowId>) -> u16 {
        match self {
            Self::Row(row) if Some(row.id) == selected => 3,
            Self::Row(_) => 2,
            Self::Backups => 1,
        }
    }
}

fn file_items(shell: &Shell) -> Vec<FileItem<'_>> {
    let Some(snapshot) = shell.snapshot() else {
        return Vec::new();
    };
    let rows = &snapshot.projection.rows;
    let mut items: Vec<_> = rows
        .iter()
        .filter(|row| !row.is_backup)
        .map(FileItem::Row)
        .collect();
    if snapshot.projection.totals.backup_row_count > 0 {
        items.push(FileItem::Backups);
        if shell.backups_expanded() {
            items.extend(rows.iter().filter(|row| row.is_backup).map(FileItem::Row));
        }
    }
    items
}

#[derive(Default)]
struct Targets {
    files: Rect,
    entries: Rect,
    help: Rect,
    prompt: Rect,
    form: Rect,
    hits: Vec<(Rect, Target)>,
}

impl Targets {
    fn at(&self, point: Position) -> Option<Target> {
        self.hits
            .iter()
            .find_map(|(area, target)| area.contains(point).then_some(*target))
            .or_else(|| {
                if self.files.contains(point) {
                    Some(Target::Files)
                } else if self.entries.contains(point) {
                    Some(Target::Entries)
                } else {
                    None
                }
            })
    }
}

#[derive(Default)]
struct Scroll {
    offset: usize,
    page: usize,
    reveal: bool,
}

impl Scroll {
    fn shift(&mut self, down: bool, max_offset: usize) -> Action {
        let next = if down {
            self.offset.saturating_add(1).min(max_offset)
        } else {
            self.offset.saturating_sub(1)
        };
        self.reveal = false;
        redraw(next != std::mem::replace(&mut self.offset, next))
    }
}

#[derive(Default)]
struct Help {
    offset: usize,
    max_offset: usize,
    page: usize,
}

pub(super) struct Screen {
    pub(super) actions: actions::Actions,
    editor: cluster::Editor,
    pub(super) yaml: yaml::State,
    links: contexts::Graph,
    pub(crate) patterns: Patterns,
    texts: Texts,
    focus: Focus,
    tab: Tab,
    backups_focused: bool,
    files: Scroll,
    entries: Scroll,
    help: Option<Help>,
    pointer: Option<Position>,
    targets: Targets,
    workspace: Option<WorkspaceId>,
    drawn_row: Option<RowId>,
    drawn_entry: Option<EntryId>,
    compact_layout: bool,
    settings: Option<settings::State>,
    pub(crate) palette: render::Palette,
}

impl Screen {
    pub(super) fn new(language: Language) -> Self {
        Self {
            editor: cluster::Editor::default(),
            yaml: yaml::State::default(),
            links: contexts::Graph::default(),
            patterns: Patterns::default(),
            texts: Texts(language),
            actions: actions::Actions::new(Texts(language)),
            focus: Focus::default(),
            tab: Tab::default(),
            backups_focused: false,
            files: Scroll::default(),
            entries: Scroll::default(),
            help: None,
            pointer: None,
            targets: Targets::default(),
            workspace: None,
            drawn_row: None,
            drawn_entry: None,
            compact_layout: false,
            settings: None,
            palette: render::Palette::default(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn configure_palette(
        &mut self,
        mode: ThemeMode,
        dark_scheme: &str,
        light_scheme: &str,
        source: ThemeSchemeSource,
        tui_scheme: &str,
        depth: ColorDepth,
        terminal: Option<TerminalColors>,
    ) {
        let mode_scheme = match mode {
            ThemeMode::Light => light_scheme,
            ThemeMode::Dark | ThemeMode::System => dark_scheme,
        };
        let selected = match source {
            ThemeSchemeSource::Builtin => tui_scheme,
            ThemeSchemeSource::App | ThemeSchemeSource::Terminal => mode_scheme,
        };
        let scheme = kubesmith_core::theme::find_scheme(selected)
            .or_else(|| kubesmith_core::theme::find_scheme("kubesmith-dark"))
            .expect("built-in theme catalog contains kubesmith-dark");
        let terminal = (source == ThemeSchemeSource::Terminal)
            .then_some(terminal)
            .flatten();
        self.palette = render::Palette::from_scheme(scheme, depth, terminal);
    }

    pub(super) fn attach_settings(&mut self, context: kubesmith_app::commands::SettingsContext) {
        self.settings = Some(settings::State::new(context));
    }

    pub(super) fn poll_settings(&mut self) -> bool {
        self.settings.as_mut().is_some_and(settings::State::poll)
    }

    fn sync_selection(&mut self, shell: &Shell) {
        let workspace = shell.snapshot().map(|snapshot| snapshot.workspace_id());
        if self.workspace.is_some() && workspace != self.workspace {
            let cleared = self.editor.active();
            let settings_context = self.settings.as_ref().map(|state| state.context.clone());
            *self = Self::new(self.texts.0);
            if let Some(context) = settings_context {
                self.attach_settings(context);
            }
            if cleared {
                self.actions.notice = Some(self.texts.label("cluster-invalidated").into());
            }
        }
        self.workspace = workspace;
        self.yaml.sync(shell);
        self.sync_editor(shell);
        if self.drawn_row != shell.selected_row() {
            self.files.reveal = true;
            self.entries = Scroll::default();
            self.drawn_row = shell.selected_row();
        }
        if self.drawn_entry != shell.selected_entry() {
            self.entries.reveal = true;
            self.drawn_entry = shell.selected_entry();
        }
    }

    fn collection<'a>(&self, shell: &'a Shell) -> Option<&'a EntryCollection> {
        shell.entries(self.tab.kind()?)
    }

    fn entry_rows<'a>(&self, shell: &'a Shell) -> &'a [EntrySummary] {
        match self.collection(shell) {
            Some(EntryCollection::Available { rows }) => rows,
            _ => &[],
        }
    }

    fn file_cursor(&self, items: &[FileItem<'_>], shell: &Shell) -> Option<Target> {
        let row = shell.selected_row().map(Target::File);
        let visible = row.filter(|selected| items.iter().any(|item| item.target() == *selected));
        if (self.backups_focused || visible.is_none())
            && items.iter().any(|item| matches!(item, FileItem::Backups))
        {
            return Some(Target::Backups);
        }
        visible
    }

    fn context(&self, shell: &Shell) -> Target {
        self.pointer
            .and_then(|point| self.targets.at(point))
            .unwrap_or_else(|| match self.focus {
                Focus::Files => {
                    let visible = shell
                        .selected_row()
                        .filter(|id| shell.rows().any(|row| row.id == *id));
                    if (self.backups_focused || visible.is_none())
                        && shell
                            .snapshot()
                            .is_some_and(|snapshot| snapshot.projection.totals.backup_row_count > 0)
                    {
                        Target::Backups
                    } else {
                        visible.map_or(Target::Files, Target::File)
                    }
                }
                Focus::Tabs => Target::Tab(self.tab),
                Focus::Entries => shell
                    .selected_entry()
                    .map_or(Target::Tab(self.tab), Target::Entry),
            })
    }

    pub(super) fn handle(&mut self, event: Event, shell: &mut Shell) -> Action {
        match event {
            Event::Resize(_, _) => {
                self.targets = Targets::default();
                self.pointer = None;
                if let Some(form) = &mut self.editor.form {
                    form.reveal = true;
                }
                if let Some(form) = &mut self.editor.user {
                    form.reveal = true;
                }
                if let Some(form) = &mut self.editor.context {
                    form.reveal = true;
                }
                self.files.reveal = true;
                self.entries.reveal = true;
                Action::Redraw
            }
            Event::Key(key) if key.kind != KeyEventKind::Release => self.key(key, shell),
            Event::Mouse(mouse) => self.mouse(mouse, shell),
            Event::Paste(value)
                if self
                    .settings
                    .as_ref()
                    .is_some_and(|settings| settings.editing.is_some()) =>
            {
                self.settings
                    .as_mut()
                    .map_or(Action::None, |settings| settings.paste(&value))
            }
            Event::Paste(value) if self.help.is_none() => {
                if matches!(self.tab, Tab::Yaml | Tab::Problems) {
                    self.yaml.paste(&value)
                } else {
                    redraw(self.actions.paste(&value) || self.cluster_paste(&value))
                }
            }
            _ => Action::None,
        }
    }

    pub(super) fn poll_yaml(
        &mut self,
        shell: &mut Shell,
        cache: &kubesmith_app::workspace::WorkspaceCache,
    ) -> bool {
        self.yaml.sync(shell);
        let requested = self.yaml.ensure(&self.actions, self.tab, shell);
        self.yaml.poll(shell, cache) || requested
    }

    fn key(&mut self, key: KeyEvent, shell: &mut Shell) -> Action {
        if let Some(settings) = self.settings.as_mut()
            && (settings.response.is_some() || settings.is_pending() || settings.notice.is_some())
        {
            if key.code == KeyCode::Esc && settings.response.is_none() {
                return Action::None;
            }
            return settings.handle(key, self.texts);
        }
        if key.code == KeyCode::Char(',')
            && key.modifiers.is_empty()
            && let Some(settings) = self.settings.as_mut()
        {
            settings.open();
            return Action::Redraw;
        }
        if key.code == KeyCode::Char('c') && key.modifiers == KeyModifiers::CONTROL {
            let closed_help = self.help.take().is_some();
            if self.actions.exit_pending {
                return redraw(closed_help);
            }
            return self.cluster_quit(shell);
        }
        let help_key = matches!(key.code, KeyCode::F(1) | KeyCode::Char('?'));
        if let Some(help) = self.help.as_mut() {
            if help_key || key.code == KeyCode::Esc {
                self.help = None;
                return Action::Redraw;
            }
            return help_scroll(help, key.code);
        }
        if key.code == KeyCode::F(1)
            || (help_key && !self.actions.entering() && !self.editor.entering())
        {
            self.help = Some(Help::default());
            return Action::Redraw;
        }
        if self.actions.prompt.is_some() {
            return redraw(self.actions.key(key, shell));
        }
        if let Some(action) = self.cluster_key(key, shell) {
            self.pointer = None;
            return action;
        }
        if let Some(action) = self.yaml.key(&self.actions, self.tab, shell, key.code) {
            self.pointer = None;
            return action;
        }
        let save = key.modifiers == KeyModifiers::CONTROL && key.code == KeyCode::Char('s');
        if save
            || matches!(key.code, KeyCode::F(2) | KeyCode::Char('f')) && key.modifiers.is_empty()
        {
            if self.actions.busy() {
                return Action::None;
            }
            self.actions.menu(shell, save);
            return Action::Redraw;
        }
        let tab_key = matches!(key.code, KeyCode::Tab | KeyCode::BackTab);
        if !matches!(key.modifiers, KeyModifiers::NONE | KeyModifiers::SHIFT)
            || (key.modifiers == KeyModifiers::SHIFT && !tab_key)
        {
            return Action::None;
        }
        self.actions.notice = None;

        match key.code {
            KeyCode::Char('q') => return Action::Quit,
            KeyCode::Char('r') if shell.stale() => return Action::Retry,
            _ if self.compact_layout && self.actions.context().is_err() => return Action::None,
            KeyCode::Tab | KeyCode::BackTab => {
                self.pointer = None;
                self.focus = self
                    .focus
                    .next(key.code == KeyCode::BackTab || key.modifiers == KeyModifiers::SHIFT);
                if self.focus == Focus::Entries
                    && shell.selected_entry().is_none()
                    && let Some(entry) = self.entry_rows(shell).first()
                {
                    shell.select_entry(entry.id);
                }
                return Action::Redraw;
            }
            _ => {}
        }

        let action = match self.focus {
            Focus::Files => self.file_key(key.code, shell),
            Focus::Tabs if matches!(key.code, KeyCode::Left | KeyCode::Right) => {
                self.tab_to(self.tab.move_by(key.code == KeyCode::Right), shell);
                Action::Redraw
            }
            Focus::Entries => self.entry_key(key.code, shell),
            Focus::Tabs => Action::None,
        };
        if action == Action::Redraw {
            self.pointer = None;
        }
        action
    }

    fn file_key(&mut self, key: KeyCode, shell: &mut Shell) -> Action {
        let items = file_items(shell);
        let target = self.file_cursor(&items, shell);
        if matches!(key, KeyCode::Enter | KeyCode::Char(' ')) && target == Some(Target::Backups) {
            shell.set_backups_expanded(!shell.backups_expanded());
            self.files.reveal = true;
            return Action::Redraw;
        }
        let current = items.iter().position(|item| Some(item.target()) == target);
        let Some(next) = list_index(key, current, items.len(), self.files.page) else {
            return Action::None;
        };
        let target = items[next].target();
        self.file_to(target, shell);
        Action::Redraw
    }

    fn entry_key(&mut self, key: KeyCode, shell: &mut Shell) -> Action {
        let rows = self.entry_rows(shell);
        let current = shell.selected_entry().map(|entry| entry.index);
        let Some(next) = list_index(key, current, rows.len(), self.entries.page) else {
            return Action::None;
        };
        shell.select_entry(rows[next].id);
        self.entries.reveal = true;
        Action::Redraw
    }

    fn file_to(&mut self, target: Target, shell: &mut Shell) {
        self.focus = Focus::Files;
        self.backups_focused = target == Target::Backups;
        if self.backups_focused {
            shell.intent = shell.intent.wrapping_add(1);
        }
        if let Target::File(id) = target {
            shell.select_row(id);
        }
        self.files.reveal = true;
    }

    fn tab_to(&mut self, tab: Tab, shell: &mut Shell) {
        self.focus = Focus::Tabs;
        if self.tab != tab {
            self.tab = tab;
            shell.clear_entry();
            self.entries = Scroll::default();
        }
    }

    fn mouse(&mut self, mouse: MouseEvent, shell: &mut Shell) -> Action {
        let point = Position::new(mouse.column, mouse.row);
        let target = self.targets.at(point);
        if let Some(help) = self.help.as_mut() {
            if !self.targets.help.contains(point) {
                return Action::None;
            }
            return match mouse.kind {
                MouseEventKind::ScrollUp => help_scroll(help, KeyCode::Up),
                MouseEventKind::ScrollDown => help_scroll(help, KeyCode::Down),
                _ => Action::None,
            };
        }

        if let Some(prompt) = &mut self.actions.prompt {
            if !self.targets.prompt.contains(point) {
                return Action::None;
            }
            match mouse.kind {
                MouseEventKind::Down(MouseButton::Left) => {
                    if let Some(Target::Control(index)) = target {
                        self.actions.activate(index, shell);
                        return Action::Redraw;
                    }
                }
                MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                    prompt.shift(mouse.kind == MouseEventKind::ScrollDown, 1);
                    return Action::Redraw;
                }
                _ => {}
            }
            return Action::None;
        }
        if let Some(action) = self.cluster_mouse(mouse, point, target, shell) {
            return action;
        }
        match mouse.kind {
            MouseEventKind::Moved => {
                let previous = self
                    .pointer
                    .replace(point)
                    .and_then(|point| self.targets.at(point));
                redraw(previous != target)
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                let down = mouse.kind == MouseEventKind::ScrollDown;
                if self.targets.files.contains(point) {
                    self.files
                        .shift(down, file_items(shell).len().saturating_sub(1))
                } else if self.targets.entries.contains(point) {
                    self.entries
                        .shift(down, self.entry_rows(shell).len().saturating_sub(1))
                } else {
                    Action::None
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                self.pointer = Some(point);
                target.map_or(Action::None, |target| self.click(target, shell))
            }
            _ => Action::None,
        }
    }

    fn click(&mut self, target: Target, shell: &mut Shell) -> Action {
        match target {
            target @ Target::File(_) => self.file_to(target, shell),
            Target::Backups => {
                self.file_to(Target::Backups, shell);
                shell.set_backups_expanded(!shell.backups_expanded());
            }
            Target::Tab(tab) => self.tab_to(tab, shell),
            Target::Entry(id) => {
                self.focus = Focus::Entries;
                shell.select_entry(id);
            }
            Target::Files => self.focus = Focus::Files,
            Target::Menu => self.actions.menu(shell, false),
            Target::Entries => self.focus = Focus::Entries,
            _ => return Action::None,
        }
        Action::Redraw
    }
}

fn list_index(key: KeyCode, current: Option<usize>, len: usize, page: usize) -> Option<usize> {
    let last = len.checked_sub(1)?;
    let index = current.unwrap_or(0);
    Some(
        match key {
            KeyCode::Up => index.saturating_sub(1),
            KeyCode::Down => current.map_or(0, |index| index.saturating_add(1)),
            KeyCode::Home => 0,
            KeyCode::End => last,
            KeyCode::PageUp => index.saturating_sub(page.max(1)),
            KeyCode::PageDown => current.map_or(0, |index| index.saturating_add(page.max(1))),
            _ => return None,
        }
        .min(last),
    )
}

fn help_scroll(help: &mut Help, key: KeyCode) -> Action {
    let next = match key {
        KeyCode::Up => help.offset.saturating_sub(1),
        KeyCode::Down => help.offset.saturating_add(1),
        KeyCode::PageUp => help.offset.saturating_sub(help.page.max(1)),
        KeyCode::PageDown => help.offset.saturating_add(help.page.max(1)),
        KeyCode::Home => 0,
        KeyCode::End => help.max_offset,
        _ => return Action::None,
    };
    let next = next.min(help.max_offset);
    redraw(next != std::mem::replace(&mut help.offset, next))
}

fn redraw(changed: bool) -> Action {
    if changed {
        Action::Redraw
    } else {
        Action::None
    }
}
