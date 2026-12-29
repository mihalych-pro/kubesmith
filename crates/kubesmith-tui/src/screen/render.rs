use std::path::Path;

use kubesmith_app::workspace::{EntryCollection, EntrySummary, NameState};
use kubesmith_core::model::EntryKind;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, BorderType, Borders, Clear, Paragraph, Wrap};

use crate::shell::Shell;

use super::text::literal;
use super::{Focus, Screen, Tab, Target, Targets};

mod cluster;
mod contexts;
mod prompt;
mod user;
mod workspace;

use workspace::{document_for, file_facts, severity};

const MIN_COLS: u16 = 80;
const MIN_ROWS: u16 = 16;
const FILES_WIDTH: u16 = 34;
const ENTRIES_WIDTH: u16 = 52;
const DETAILS_MIN_WIDTH: u16 = 104;
const WIDE: u16 = 144;

const fn rgb(value: u32) -> Color {
    Color::Rgb((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

const BACKGROUND: Color = rgb(0x0b0b0f);
const NORMAL: Style = Style::new().fg(rgb(0xd4d4d8));
const BOLD: Style = NORMAL.add_modifier(Modifier::BOLD);
const MUTED: Style = NORMAL.fg(rgb(0x71717a));
const ACCENT: Style = BOLD.fg(rgb(0x818cf8));
const BORDER: Style = NORMAL.fg(rgb(0x3f3f46));
const BRAND: Style = BOLD.fg(rgb(0xffffff)).bg(rgb(0x4f46e5));
const SELECTED: Style = BOLD.fg(rgb(0xe0e7ff)).bg(rgb(0x312e81));
const FILE_SELECTED: Style = BOLD.fg(rgb(0xfafafa)).bg(rgb(0x18181b));
const PASS: Style = BOLD.fg(rgb(0x22c55e));
const ERROR: Style = BOLD.fg(rgb(0xef4444));
const WARNING: Style = BOLD.fg(rgb(0xf59e0b));
const CONTEXT: Style = NORMAL.bg(rgb(0x111114));
const HELP_MARKER: Style = BOLD.fg(BACKGROUND).bg(rgb(0x60a5fa));
const POPUP: Style = NORMAL.bg(rgb(0x141418));

/// Runtime palette resolved from the selected scheme and terminal probe.
#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub(crate) background: Color,
    pub(crate) foreground: Color,
    pub(crate) muted: Color,
    pub(crate) primary_foreground: Color,
    pub(crate) card: Color,
    pub(crate) sidebar: Color,
    pub(crate) primary: Color,
    pub(crate) border: Color,
    pub(crate) warning: Color,
    pub(crate) destructive: Color,
    pub(crate) success: Color,
    dynamic: bool,
}

impl Default for Palette {
    fn default() -> Self {
        Self {
            background: BACKGROUND,
            foreground: NORMAL.fg.unwrap_or(BACKGROUND),
            muted: MUTED.fg.unwrap_or(BACKGROUND),
            primary_foreground: BRAND.fg.unwrap_or(BACKGROUND),
            card: POPUP.bg.unwrap_or(BACKGROUND),
            sidebar: CONTEXT.bg.unwrap_or(BACKGROUND),
            primary: ACCENT.fg.unwrap_or(BACKGROUND),
            border: BORDER.fg.unwrap_or(BACKGROUND),
            warning: WARNING.fg.unwrap_or(BACKGROUND),
            destructive: ERROR.fg.unwrap_or(BACKGROUND),
            success: PASS.fg.unwrap_or(BACKGROUND),
            dynamic: false,
        }
    }
}

impl Palette {
    pub(crate) fn from_scheme(
        scheme: &kubesmith_core::theme::Scheme,
        depth: kubesmith_core::settings::ColorDepth,
        terminal: Option<crate::terminal_theme::TerminalColors>,
    ) -> Self {
        let depth = resolve_depth(
            depth,
            std::env::var("COLORTERM").ok().as_deref(),
            std::env::var("TERM").ok().as_deref(),
        );
        let convert = |hex: &str| quantize(parse_hex(hex), depth);
        let mut palette = Self {
            background: convert(scheme.background),
            foreground: convert(scheme.foreground),
            muted: convert(scheme.muted_fg),
            primary_foreground: convert(scheme.primary_fg),
            card: convert(scheme.card),
            sidebar: convert(scheme.sidebar),
            primary: convert(scheme.primary),
            border: convert(scheme.border),
            warning: convert(scheme.warning),
            destructive: convert(scheme.destructive),
            success: convert(scheme.success.unwrap_or(scheme.primary)),
            dynamic: true,
        };
        if let Some(terminal) = terminal {
            palette.foreground = quantize(
                Color::Rgb(
                    terminal.foreground.0,
                    terminal.foreground.1,
                    terminal.foreground.2,
                ),
                depth,
            );
            palette.background = quantize(
                Color::Rgb(
                    terminal.background.0,
                    terminal.background.1,
                    terminal.background.2,
                ),
                depth,
            );
        }
        palette
    }

    pub(crate) fn remap_buffer(&self, buffer: &mut ratatui::buffer::Buffer) {
        if !self.dynamic {
            return;
        }
        for cell in &mut buffer.content {
            cell.fg = self.remap(cell.fg);
            cell.bg = self.remap(cell.bg);
        }
    }

    fn remap(&self, color: Color) -> Color {
        match color {
            Color::Rgb(0x0b, 0x0b, 0x0f) => self.background,
            Color::Rgb(0xd4, 0xd4, 0xd8) => self.foreground,
            Color::Rgb(0x71, 0x71, 0x7a) => self.muted,
            Color::Rgb(0x81, 0x8c, 0xf8) => self.primary,
            Color::Rgb(0x3f, 0x3f, 0x46) => self.border,
            Color::Rgb(0xff, 0xff, 0xff) => self.primary_foreground,
            Color::Rgb(0x4f, 0x46, 0xe5) => self.primary,
            Color::Rgb(0xe0, 0xe7, 0xff) => self.primary_foreground,
            Color::Rgb(0x31, 0x2e, 0x81) => self.sidebar,
            Color::Rgb(0xfa, 0xfa, 0xfa) => self.primary_foreground,
            Color::Rgb(0x18, 0x18, 0x1b) => self.card,
            Color::Rgb(0x22, 0xc5, 0x5e) => self.success,
            Color::Rgb(0xef, 0x44, 0x44) => self.destructive,
            Color::Rgb(0xf5, 0x9e, 0x0b) => self.warning,
            Color::Rgb(0x11, 0x11, 0x14) => self.sidebar,
            Color::Rgb(0x60, 0xa5, 0xfa) => self.primary,
            Color::Rgb(0x14, 0x14, 0x18) => self.card,
            other => other,
        }
    }
}

fn parse_hex(value: &str) -> Color {
    let value = value.strip_prefix('#').unwrap_or(value);
    let number = u32::from_str_radix(value, 16).unwrap_or(0);
    Color::Rgb((number >> 16) as u8, (number >> 8) as u8, number as u8)
}

fn quantize(color: Color, depth: kubesmith_core::settings::ColorDepth) -> Color {
    let Color::Rgb(red, green, blue) = color else {
        return color;
    };
    match depth {
        kubesmith_core::settings::ColorDepth::Auto
        | kubesmith_core::settings::ColorDepth::Truecolor => Color::Rgb(red, green, blue),
        kubesmith_core::settings::ColorDepth::Colors256 => {
            let r = ((red as u16 * 5 + 127) / 255) as u8;
            let g = ((green as u16 * 5 + 127) / 255) as u8;
            let b = ((blue as u16 * 5 + 127) / 255) as u8;
            Color::Indexed(16 + 36 * r + 6 * g + b)
        }
        kubesmith_core::settings::ColorDepth::Colors16 => {
            let index = [
                (0, 0, 0),
                (128, 0, 0),
                (0, 128, 0),
                (128, 128, 0),
                (0, 0, 128),
                (128, 0, 128),
                (0, 128, 128),
                (192, 192, 192),
                (128, 128, 128),
                (255, 0, 0),
                (0, 255, 0),
                (255, 255, 0),
                (0, 0, 255),
                (255, 0, 255),
                (0, 255, 255),
                (255, 255, 255),
            ]
            .into_iter()
            .enumerate()
            .min_by_key(|(_, (r, g, b))| {
                let dr = red as i32 - r;
                let dg = green as i32 - g;
                let db = blue as i32 - b;
                dr * dr + dg * dg + db * db
            })
            .map_or(7, |(index, _)| index as u8);
            Color::Indexed(index)
        }
    }
}

fn resolve_depth(
    depth: kubesmith_core::settings::ColorDepth,
    color_terminal: Option<&str>,
    terminal: Option<&str>,
) -> kubesmith_core::settings::ColorDepth {
    if depth != kubesmith_core::settings::ColorDepth::Auto {
        return depth;
    }
    if color_terminal.is_some_and(|value| {
        value.eq_ignore_ascii_case("truecolor") || value.eq_ignore_ascii_case("24bit")
    }) {
        kubesmith_core::settings::ColorDepth::Truecolor
    } else if terminal.is_some_and(|value| value.to_ascii_lowercase().contains("256color")) {
        kubesmith_core::settings::ColorDepth::Colors256
    } else {
        kubesmith_core::settings::ColorDepth::Colors16
    }
}

impl Screen {
    pub(crate) fn draw(&mut self, frame: &mut Frame, shell: &Shell) {
        self.sync_selection(shell);
        self.targets = Targets::default();
        let area = frame.area();
        if area.is_empty() {
            return;
        }

        frame.buffer_mut().set_style(
            area,
            Style::default()
                .fg(self.palette.foreground)
                .bg(self.palette.background),
        );
        self.compact_layout = area.width < MIN_COLS || area.height < MIN_ROWS;
        if self.editor.active() && (area.width < WIDE || area.height < 20) {
            let (body, footer) = split_rows(area, area.height.saturating_sub(2));
            self.draw_editor(frame, body, shell, false);
            self.footer(frame, footer, shell, Vec::new());
        } else if self.compact_layout
            && self.actions.context().is_ok()
            && area.width >= 48
            && area.height >= 10
        {
            let (body, footer) = split_rows(area, area.height.saturating_sub(2));
            match self.focus {
                Focus::Files => self.draw_files(frame, body, shell),
                Focus::Tabs => {
                    let content = self.draw_tabs(frame, body, shell);
                    self.draw_content(frame, content, shell, true, false);
                }
                Focus::Entries => self.draw_content(frame, body, shell, true, false),
            }
            self.footer(frame, footer, shell, Vec::new());
        } else if self.compact_layout {
            self.compact(frame, area, shell);
        } else {
            let wide = area.width >= WIDE && area.height >= 20;
            let (top, body) = split_rows(area, 1);
            let footer_lines = if wide {
                Vec::new()
            } else {
                self.workspace_lines(shell, area.width)
            };
            let (body, footer) = split_rows(
                body,
                body.height.saturating_sub(footer_lines.len() as u16 + 2),
            );
            let (files, content) = split_columns(body, (body.width / 3).min(FILES_WIDTH));
            let selected = self.selected_file(shell);
            self.header(frame, top, shell, selected, wide);
            self.draw_files(frame, files, shell);
            let inside = self.draw_tabs(frame, content, shell);
            if self.tab == Tab::Linker && !self.editor.active() {
                self.draw_links(frame, inside, shell);
            } else if area.width >= DETAILS_MIN_WIDTH {
                let (entries, details) =
                    split_columns(inside, (inside.width / 2).min(ENTRIES_WIDTH));
                self.draw_content(frame, entries, shell, true, wide);
                if self.editor.active() {
                    self.draw_editor(frame, details, shell, wide);
                } else {
                    self.draw_details(frame, details, shell, selected, wide);
                }
            } else {
                self.draw_content(frame, inside, shell, false, false);
            }
            self.footer(frame, footer, shell, footer_lines);
        }

        self.draw_user_popup(frame, area);
        if self.editor.modal.is_some() {
            self.draw_cluster_modal(frame, area);
        }
        if self.actions.prompt.is_some() {
            self.draw_prompt(frame, area);
        }
        if self.help.is_some() {
            self.draw_help(frame, area, shell);
        }
        if self.settings.as_ref().is_some_and(|settings| {
            settings.response.is_some() || settings.is_pending() || settings.notice.is_some()
        }) {
            self.draw_settings(frame, area);
        }
        self.palette.remap_buffer(frame.buffer_mut());
    }

    fn draw_settings(&mut self, frame: &mut Frame, area: Rect) {
        let Some(settings) = self.settings.as_ref() else {
            return;
        };
        let width = area.width.saturating_sub(8).min(112);
        let height = area.height.saturating_sub(4).min(30);
        let popup = Self::centered(area, width, height);
        frame.render_widget(Clear, popup);
        let title = format!(
            "{} · {}",
            self.texts.label("settings-title"),
            settings.section_label(self.texts)
        );
        let block = Block::default()
            .title(title)
            .borders(Borders::ALL)
            .border_type(BorderType::Rounded)
            .style(POPUP);
        let inner = block.inner(popup);
        frame.render_widget(block, popup);
        let footer_lines = if let Some(notice) = &settings.notice {
            vec![Line::from(notice.as_str().to_owned()).style(MUTED)]
        } else if let Some(preview) = &settings.preview {
            vec![Line::from(preview.lines().next().unwrap_or_default().to_owned()).style(MUTED)]
        } else {
            pack(
                [
                    ("Enter", "settings-edit"),
                    ("a", "settings-apply"),
                    ("c", "settings-cancel"),
                    ("v", "settings-revert"),
                    ("p", "settings-preview"),
                    ("r", "settings-reload"),
                    ("Esc", ""),
                ]
                .into_iter()
                .map(|(key, label)| {
                    let text = if label.is_empty() {
                        key.to_owned()
                    } else {
                        format!("{key} {}", self.texts.label(label))
                    };
                    Span::styled(text, MUTED)
                })
                .collect(),
                inner.width,
            )
        };
        let footer_height = footer_lines
            .len()
            .min(usize::from(inner.height.saturating_sub(1)));
        // Reserve one row for the sections and the footer.
        let rows = usize::from(inner.height).saturating_sub(1 + footer_height);
        let section_line = (0..super::settings::SECTION_COUNT)
            .into_iter()
            .map(|index| {
                let label = settings.section_label_at(index, self.texts);
                if index == settings.section {
                    Span::styled(format!("[ {label} ] "), SELECTED)
                } else {
                    Span::styled(format!("  {label}  "), MUTED)
                }
            })
            .collect::<Line>();
        frame.render_widget(
            section_line,
            Rect {
                x: inner.x,
                y: inner.y,
                width: inner.width,
                height: 1,
            },
        );
        let first = (settings.selected + 1).saturating_sub(rows);
        for (index, key) in settings.keys().iter().skip(first).take(rows).enumerate() {
            let selected = first + index == settings.selected;
            let label = settings.key_label_for(*key, self.texts);
            let value = if selected && settings.editing.is_some() {
                settings.editing.as_deref().unwrap_or_default().to_owned()
            } else if settings.response.is_some() {
                settings.value_text_for(*key)
            } else {
                self.texts.label("settings-pending").to_owned()
            };
            let origin = if settings.response.is_some() {
                settings.origin_text_for(*key, self.texts)
            } else {
                String::new()
            };
            let override_marker = if settings.is_overridden(*key) {
                "*"
            } else {
                " "
            };
            let marker = if selected { ">" } else { " " };
            let prefix = format!("{marker}{override_marker} ");
            let padded_label = format!("{label:<28}");
            let padded_width =
                Span::raw(format!("{prefix}{padded_label} {value}  {origin}")).width();
            let label_text = if padded_width <= usize::from(inner.width) {
                padded_label
            } else {
                label.to_owned()
            };
            let prefix_width = Span::raw(format!("{prefix}{label_text} {value}  ")).width();
            let origin =
                truncate_with_ellipsis(&origin, inner.width.saturating_sub(prefix_width as u16));
            let line = Line::from(vec![
                Span::raw(prefix),
                Span::raw(label_text),
                Span::raw(" "),
                Span::raw(value),
                Span::raw("  "),
                Span::raw(origin),
            ])
            .style(if selected { SELECTED } else { NORMAL });
            frame.render_widget(
                line,
                Rect {
                    x: inner.x,
                    y: inner.y + 1 + index as u16,
                    width: inner.width,
                    height: 1,
                },
            );
        }
        for (index, line) in footer_lines.into_iter().take(footer_height).enumerate() {
            frame.render_widget(
                line,
                Rect {
                    x: inner.x,
                    y: inner.y + inner.height.saturating_sub(footer_height as u16) + index as u16,
                    width: inner.width,
                    height: 1,
                },
            );
        }
    }

    fn centered(area: Rect, width: u16, height: u16) -> Rect {
        let width = width.min(area.width);
        let height = height.min(area.height);
        Rect {
            x: area.x + area.width.saturating_sub(width) / 2,
            y: area.y + area.height.saturating_sub(height) / 2,
            width,
            height,
        }
    }

    fn compact(&mut self, frame: &mut Frame, area: Rect, shell: &Shell) {
        line(frame, row(area, 0), self.texts.native("compact"), BOLD);
        if area.height > 2 && shell.stale() {
            line(
                frame,
                row(area, 1),
                self.texts.label("workspace-stale"),
                WARNING,
            );
        }
        if area.height > 1 {
            self.draw_shortcuts(frame, row(area, area.height - 1), shell);
        }
        if area.height > 3
            && let Some(message) = &self.actions.notice
        {
            line(frame, row(area, 2), message.as_str(), ACCENT);
        }
    }

    fn draw_content(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        shell: &Shell,
        separate_details: bool,
        wide: bool,
    ) {
        if self.tab == Tab::Linker {
            self.draw_links(frame, area, shell);
            return;
        }
        let focused = self.focus == Focus::Entries && !self.editor.active();
        let label = self.texts.label(self.tab.key());
        let title = shell
            .selected_document()
            .and_then(|document| match self.tab.kind()? {
                EntryKind::Cluster => document.counts.clusters,
                EntryKind::User => document.counts.users,
                EntryKind::Context => document.counts.contexts,
            })
            .map_or_else(|| label.into(), |count| format!("{label} ({count})"));
        let detail_has_focus =
            separate_details && shell.selected_entry().is_some() && !self.editable(shell);
        let mut list = panel(frame, area, &title, focused && !detail_has_focus);
        if !separate_details && let Some(file) = self.selected_file(shell) {
            list = self.draw_file_notices(frame, list, shell, file, false);
        }
        if wide {
            list = split_rows(list, 1).1;
        }
        if self.editable(shell) {
            let commands = self.editor_commands(shell);
            let count = if commands.is_empty() { 0 } else { 1 };
            let (rest, bar) = split_rows(list, list.height.saturating_sub(count));
            list = rest;
            self.command_bar(frame, bar, &commands);
        }
        self.targets.entries = list;
        if self.tab == Tab::Yaml {
            self.draw_yaml(frame, list);
            return;
        }
        if self.tab == Tab::Problems {
            self.draw_problems(frame, list);
            return;
        }
        let rows = match self.collection(shell) {
            Some(EntryCollection::Available { rows }) if rows.is_empty() => {
                line(frame, list, self.texts.label("entries-empty"), NORMAL);
                return;
            }
            Some(EntryCollection::Available { rows }) => rows,
            _ => {
                line(frame, list, self.texts.label("entries-unavailable"), NORMAL);
                return;
            }
        };
        let stride = if wide { 2 } else { 1 };
        self.entries.page = usize::from(list.height.div_ceil(stride));
        let max_offset = rows.len().saturating_sub(1);
        self.entries.offset = self.entries.offset.min(max_offset);
        if std::mem::take(&mut self.entries.reveal)
            && let Some(selected) = shell.selected_entry()
        {
            if selected.index < self.entries.offset {
                self.entries.offset = selected.index;
            } else if self.entries.page > 0
                && selected.index - self.entries.offset >= self.entries.page
            {
                self.entries.offset = selected.index + 1 - self.entries.page;
            }
        }
        let current = (self.tab == Tab::Contexts)
            .then(|| super::contexts::current_entry(shell))
            .flatten();
        for (index, entry) in rows
            .iter()
            .skip(self.entries.offset)
            .take(self.entries.page)
            .enumerate()
        {
            let target = row(list, index as u16 * stride);
            let active = shell.selected_entry() == Some(entry.id);
            let name = self.entry_name(entry);
            let marker = Span::styled(pointer(active).to_string(), ACCENT);
            let mut cells = vec![marker, Span::raw(format!(" {name}"))];
            if Some(entry.id) == current {
                cells.push(Span::styled(" ★", ACCENT));
            }
            if active
                && wide
                && let Some(form) = self
                    .editor
                    .user
                    .as_ref()
                    .filter(|u| u.detail.is_some() && !u.stale)
            {
                let padding = 16usize.saturating_sub(Span::raw(&name).width()).max(1);
                cells.push(Span::styled(
                    format!("{}{}", " ".repeat(padding), self.texts.label(form.method())),
                    NORMAL.fg(rgb(0xe0e7ff)),
                ));
            }
            let label =
                Line::from(cells).style(selection(active, focused || self.editor.user.is_some()));
            frame.render_widget(label, target);
            self.targets.hits.push((target, Target::Entry(entry.id)));
        }
    }

    fn draw_yaml(&self, frame: &mut Frame, area: Rect) {
        let text = self.yaml.draft.as_deref().or(self.yaml.text.as_deref());
        if text.is_none() || (text == Some("") && self.yaml.syntax_message.is_some()) {
            let label = self
                .yaml
                .syntax_message
                .as_ref()
                .map(|_| self.texts.label("file-invalid-yaml"))
                .unwrap_or_else(|| self.texts.label("placeholder-yaml"));
            line(frame, area, label, NORMAL);
            return;
        }
        let text = text.expect("text is present after the empty-state check");
        let syntax_line = self.yaml.syntax_line;
        let mut lines = text
            .lines()
            .enumerate()
            .map(|(index, value)| {
                let style = (syntax_line == Some(index + 1)).then_some(ERROR);
                let line = Line::from(literal(value));
                match style {
                    Some(style) => line.style(style),
                    None => line,
                }
            })
            .collect::<Vec<_>>();
        if lines.is_empty() {
            lines.push(Line::from(String::new()));
        }
        let paragraph = Paragraph::new(lines)
            .style(NORMAL)
            .wrap(Wrap { trim: false });
        frame.render_widget(paragraph, area);
        if let Some(error) = &self.yaml.error {
            line(frame, area, literal(error), ERROR);
        }
    }

    fn draw_problems(&self, frame: &mut Frame, area: Rect) {
        if self.yaml.problems.is_empty() {
            let label = if self.yaml.problems_subject == self.yaml.subject {
                self.texts.label("validation-clear")
            } else {
                self.texts.label("placeholder-problems")
            };
            line(frame, area, label, NORMAL);
            if let Some(error) = &self.yaml.error {
                line(frame, area, literal(error), ERROR);
            }
            return;
        }
        let lines = self
            .yaml
            .problems
            .iter()
            .enumerate()
            .map(|(index, problem)| {
                let style = if problem.severity.eq_ignore_ascii_case("error") {
                    ERROR
                } else if problem.severity.eq_ignore_ascii_case("warning") {
                    WARNING
                } else {
                    NORMAL
                };
                let marker = if index == self.yaml.selected_problem {
                    "▸"
                } else {
                    " "
                };
                Line::from(vec![
                    Span::styled(marker, ACCENT),
                    Span::styled(
                        format!(
                            " {} {} {} ",
                            literal(&problem.severity),
                            literal(&problem.code),
                            literal(&problem.field)
                        ),
                        style,
                    ),
                    Span::raw(literal(&problem.message)),
                ])
            })
            .collect::<Vec<_>>();
        frame.render_widget(Paragraph::new(lines).wrap(Wrap { trim: false }), area);
    }

    fn entry_name(&self, entry: &EntrySummary) -> String {
        match entry.name_state {
            NameState::Present => literal(entry.name.as_deref().unwrap_or_default()),
            NameState::Missing => self.texts.label("entry-name-missing").into(),
            NameState::InvalidType => self.texts.label("entry-name-invalid").into(),
            NameState::InvalidEntry => self.texts.label("entry-invalid").into(),
        }
    }

    fn draw_tabs(&mut self, frame: &mut Frame, area: Rect, shell: &Shell) -> Rect {
        let totals = shell.snapshot().map(|snapshot| snapshot.projection.totals);
        let tabs = Tab::ALL.map(|tab| {
            let selected = tab == self.tab;
            let style = if selected {
                selection(true, self.focus == Focus::Tabs)
            } else {
                MUTED
            };
            let (open, close) = if selected { ("[", "]") } else { (" ", " ") };
            let mut spans = vec![Span::raw(format!("{open}{}", self.texts.label(tab.key())))];
            if tab == Tab::Problems
                && let Some(totals) = totals
            {
                spans.extend([
                    Span::raw("("),
                    Span::styled(totals.known_error_count.to_string(), ERROR),
                    Span::raw(","),
                    Span::styled(totals.known_warning_count.to_string(), WARNING),
                    Span::raw(")"),
                ]);
            }
            spans.push(Span::raw(close));
            (tab, Line::from(spans).style(style))
        });
        let width = area.width.saturating_sub(2);
        let mut x = 0;
        let mut y = 0;
        let positions = tabs.each_ref().map(|(_, label)| {
            let tab_width = label.width().min(usize::from(width)) as u16;
            if x + tab_width > width {
                x = 0;
                y += 1;
            }
            let position = (x, y, tab_width);
            x += tab_width;
            position
        });
        let (strip, remaining) = split_rows(area, y + 3);
        let inside = panel(frame, strip, "", self.focus == Focus::Tabs);
        for ((tab, label), (x, y, width)) in tabs.into_iter().zip(positions) {
            if y < inside.height {
                let hit = Rect::new(inside.x + x, inside.y + y, width, 1);
                frame.render_widget(label, hit);
                self.targets.hits.push((hit, Target::Tab(tab)));
            }
        }
        remaining
    }

    fn footer(&mut self, frame: &mut Frame, area: Rect, shell: &Shell, lines: Vec<Line<'static>>) {
        let height = lines.len() as u16;
        for (index, line) in lines.into_iter().enumerate() {
            frame.render_widget(line, row(area, index as u16));
        }
        let target = self.context(shell);
        let help = if self.actions.busy() {
            vec![Span::styled(
                self.texts.label("file-result-pending"),
                ACCENT,
            )]
        } else if self.editor.busy() {
            vec![Span::styled(
                self.texts.label(if self.tab == Tab::Users {
                    "user-loading"
                } else {
                    "cluster-loading"
                }),
                ACCENT,
            )]
        } else if let Some(user) = &self.editor.user {
            let hovered = match target {
                Target::User(c) => Some(c),
                _ => None,
            };
            vec![Span::raw(user.hint(self.texts, hovered))]
        } else if let Some(form) = &self.editor.form {
            vec![Span::raw(if form.stale {
                self.texts.help("cluster-stale")
            } else {
                form.focus.hint(self.texts)
            })]
        } else if let Some(notice) = &self.actions.notice {
            vec![Span::styled(notice.clone(), ACCENT)]
        } else if let Some(error) = &self.yaml.error {
            vec![Span::styled(literal(error), ERROR)]
        } else if matches!(self.tab, Tab::Yaml | Tab::Problems) && self.yaml.pending.is_some() {
            vec![Span::styled(
                self.texts.label("file-result-pending"),
                ACCENT,
            )]
        } else if matches!(self.tab, Tab::Yaml | Tab::Problems) && self.yaml.draft.is_some() {
            vec![Span::styled(
                format!(
                    "F4 {} · Esc {} · Ctrl+S {}",
                    self.texts.label("cluster-apply"),
                    self.texts.label("cluster-back"),
                    self.texts.native("shortcut-save")
                ),
                ACCENT,
            )]
        } else if self.editable(shell) && self.focus == Focus::Entries {
            vec![Span::raw(self.texts.help(if self.tab == Tab::Users {
                "user-terminal-help"
            } else {
                "cluster-terminal-help"
            }))]
        } else if let Some(path) = self.path_for(shell, target) {
            vec![
                Span::styled(self.texts.label("file-path"), ACCENT),
                Span::raw(format!("  {}", literal(&path.to_string_lossy()))),
            ]
        } else {
            vec![Span::raw(self.texts.help(self.help_key(shell, target)))]
        };
        let help = [
            Span::raw(" "),
            Span::styled(" ? ", HELP_MARKER),
            Span::raw(" "),
        ]
        .into_iter()
        .chain(help)
        .collect::<Vec<_>>();
        frame.render_widget(Line::from(help).style(CONTEXT), row(area, height));

        let keys = row(area, height + 1);
        if self.editor.active() && area.width < WIDE {
            self.draw_shortcuts(frame, keys, shell);
            return;
        }
        let severity = shell
            .snapshot()
            .map(|snapshot| {
                let totals = snapshot.projection.totals;
                severity(
                    self.texts,
                    totals.known_error_count,
                    totals.known_warning_count,
                )
            })
            .unwrap_or_default();
        let severity = Line::from(severity);
        let severity_width = severity.width().min(usize::from(keys.width)) as u16;
        let (_, keys) = split_columns(keys, 1);
        let (shortcuts, counts) =
            split_columns(keys, keys.width.saturating_sub(severity_width + 1));
        self.draw_shortcuts(frame, shortcuts, shell);
        frame.render_widget(severity, counts);
    }

    fn draw_shortcuts(&mut self, frame: &mut Frame, shortcuts: Rect, shell: &Shell) {
        if self.editor.active() {
            self.editor_shortcuts(frame, shortcuts, shell);
            return;
        }
        let mut hints = vec![
            ("F2", "shortcut-files"),
            ("F1/?", "shortcut-help"),
            ("q", "shortcut-quit"),
            ("Ctrl+S", "shortcut-save"),
        ];
        if shell.stale() {
            hints.push(("r", "shortcut-retry"));
        }
        if !self.compact_layout {
            hints.extend([
                ("Tab", "shortcut-focus"),
                ("↑/↓", "shortcut-list"),
                ("←/→", "shortcut-tabs"),
            ]);
        }
        let gap = if self.compact_layout { 1 } else { 2 };
        let mut rest = shortcuts;
        for (key, label) in hints {
            let hint = Line::from(vec![
                Span::styled(key, ACCENT),
                Span::styled(format!(" {}", self.texts.native(label)), MUTED),
            ]);
            let width = hint.width();
            // Keep one cell free before the counts.
            if width >= usize::from(rest.width) {
                break;
            }
            let (area, next) = split_columns(rest, width as u16);
            if key == "F2" {
                self.targets.hits.push((area, Target::Menu));
            }
            frame.render_widget(hint, area);
            rest = split_columns(next, gap).1;
        }
    }

    fn path_for<'a>(&self, shell: &'a Shell, target: Target) -> Option<&'a Path> {
        let Target::File(id) = target else {
            return None;
        };
        shell
            .snapshot()?
            .projection
            .rows
            .iter()
            .find(|row| row.id == id)?
            .display_path
            .as_deref()
    }

    fn help_key(&self, shell: &Shell, target: Target) -> &'static str {
        if let Target::Entry(id) = target
            && let Some(EntryCollection::Available { rows }) = shell.entries(id.kind)
            && let Some(entry) = rows.get(id.index).filter(|entry| entry.id == id)
        {
            return match entry.name_state {
                NameState::Present => "entry-name",
                NameState::Missing => "entry-name-missing",
                NameState::InvalidType => "entry-name-invalid",
                NameState::InvalidEntry => "entry-invalid",
            };
        }
        target.help_key()
    }

    fn draw_help(&mut self, frame: &mut Frame, area: Rect, shell: &Shell) {
        let window = overlay(area, 76, 15);
        frame.render_widget(Clear, window);
        frame.buffer_mut().set_style(window, POPUP);
        let inside = panel(frame, window, self.texts.native("help-title"), true);
        self.targets.help = inside;
        let target = self.context(shell);
        let mut sections = vec![self.texts.help(self.help_key(shell, target)).to_owned()];
        if let Some(path) = self.path_for(shell, target) {
            sections.push(self.texts.label("file-path").into());
            sections.push(literal(&path.to_string_lossy()));
        }
        if let Target::File(id) = target
            && let Some(snapshot) = shell.snapshot()
            && let Some(file) = snapshot.projection.rows.iter().find(|row| row.id == id)
        {
            sections.push(self.texts.file_status(file, &snapshot.projection));
            sections.extend(
                file_facts(self.texts, &snapshot.projection, file)
                    .into_iter()
                    .map(|(text, _)| text),
            );
            if let Some(document) = document_for(&snapshot.projection, file)
                && let Some(external) = self.texts.external(document.external_state)
            {
                sections.push(external);
            }
        }
        if let Some(p) = &self.actions.prompt {
            sections = vec![self.texts.help(p.focused()).to_owned()];
        }
        if self.actions.prompt.is_none() {
            self.server_help(shell, &mut sections);
        }
        sections.push(String::new());
        sections.extend(
            [
                "help-focus",
                "help-lists",
                "help-tabs",
                "help-backups",
                "help-mouse",
                "help-close",
                "help-quit",
                "help-retry",
            ]
            .into_iter()
            .map(|key| self.texts.native(key).to_owned()),
        );
        sections.push(format!(
            "F2 · {}    Ctrl+S · {}",
            self.texts.native("shortcut-files"),
            self.texts.native("shortcut-save")
        ));
        sections.extend(
            [
                "help-file-actions",
                "help-file-paths",
                "help-file-paste",
                "help-file-save",
                "help-file-prompts",
            ]
            .into_iter()
            .map(|key| self.texts.native(key).to_owned()),
        );
        let lines: Vec<_> = sections
            .iter()
            .flat_map(|text| wrap(text, inside.width))
            .collect();
        if let Some(help) = self.help.as_mut() {
            help.page = usize::from(inside.height);
            help.max_offset = lines.len().saturating_sub(help.page);
            help.offset = help.offset.min(help.max_offset);
            for (index, text) in lines
                .into_iter()
                .skip(help.offset)
                .take(help.page)
                .enumerate()
            {
                line(frame, row(inside, index as u16), text, NORMAL);
            }
        }
    }
}

fn truncate_with_ellipsis(text: &str, width: u16) -> String {
    if Span::raw(text).width() <= usize::from(width) {
        return text.to_owned();
    }
    if width == 0 {
        return String::new();
    }
    if width == 1 {
        return "…".to_owned();
    }
    let limit = usize::from(width - 1);
    let mut result = String::new();
    let mut used = 0;
    for glyph in Span::raw(text).styled_graphemes(NORMAL) {
        let cells = Span::raw(glyph.symbol).width();
        if used + cells > limit {
            break;
        }
        result.push_str(glyph.symbol);
        used += cells;
    }
    result.push('…');
    result
}

fn pack(parts: Vec<Span<'static>>, width: u16) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    let mut spans = Vec::new();
    let mut used = 0;
    for part in parts {
        if used > 0 && used + 3 + part.width() > usize::from(width) {
            lines.push(Line::from(std::mem::take(&mut spans)));
            used = 0;
        }
        if used > 0 {
            spans.push(Span::styled(" · ", MUTED));
            used += 3;
        }
        used += part.width();
        spans.push(part);
    }
    if !spans.is_empty() {
        lines.push(Line::from(spans));
    }
    lines
}

fn paragraph(frame: &mut Frame, area: Rect, text: &str, style: Style, max_lines: u16) -> Rect {
    let lines = wrap(text, area.width);
    let (visible, rest) = split_rows(area, lines.len().min(usize::from(max_lines)) as u16);
    for (index, text) in lines
        .into_iter()
        .take(usize::from(visible.height))
        .enumerate()
    {
        line(frame, row(visible, index as u16), text, style);
    }
    rest
}

fn pointer(selected: bool) -> char {
    if selected { '›' } else { ' ' }
}

fn focus_style(style: Style, focused: bool) -> Style {
    if focused {
        style.add_modifier(Modifier::UNDERLINED)
    } else {
        style
    }
}

fn selection(selected: bool, focused: bool) -> Style {
    if selected {
        focus_style(SELECTED, focused)
    } else {
        NORMAL
    }
}

fn panel(frame: &mut Frame, area: Rect, title: &str, focused: bool) -> Rect {
    if area.width <= 2 || area.height <= 2 {
        return area;
    }
    let style = if focused { ACCENT } else { BORDER };
    let mut block = Block::default()
        .borders(Borders::ALL)
        .border_type(BorderType::Rounded)
        .border_style(style);
    if !title.is_empty() {
        let title_style = if focused { ACCENT } else { BOLD };
        block = block.title(Line::styled(format!("  {title} "), title_style));
    }
    let inside = block.inner(area);
    frame.render_widget(block, area);
    inside
}

fn line<'a>(
    frame: &mut Frame,
    area: Rect,
    text: impl Into<std::borrow::Cow<'a, str>>,
    style: Style,
) {
    frame.render_widget(Line::styled(text, style), row(area, 0));
}

fn row(area: Rect, index: u16) -> Rect {
    let (_, remaining) = split_rows(area, index);
    split_rows(remaining, 1).0
}

fn split_rows(area: Rect, height: u16) -> (Rect, Rect) {
    let height = height.min(area.height);
    (
        Rect { height, ..area },
        Rect {
            y: area.y + height,
            height: area.height - height,
            ..area
        },
    )
}

fn split_columns(area: Rect, width: u16) -> (Rect, Rect) {
    let width = width.min(area.width);
    (
        Rect { width, ..area },
        Rect {
            x: area.x + width,
            width: area.width - width,
            ..area
        },
    )
}

fn overlay(area: Rect, width: u16, height: u16) -> Rect {
    let width = width.min(area.width);
    let height = height.min(area.height);
    Rect::new(
        area.x + (area.width - width) / 2,
        area.y + (area.height - height) / 2,
        width,
        height,
    )
}

fn wrap(text: &str, width: u16) -> Vec<String> {
    let width = usize::from(width);
    if width == 0 {
        return Vec::new();
    }
    let span = Span::raw(text);
    let mut lines = vec![];
    let mut line = String::new();
    let mut columns = 0;
    for glyph in span.styled_graphemes(NORMAL) {
        let cells = Span::raw(glyph.symbol).width();
        if cells > width {
            continue;
        }
        if columns + cells > width {
            lines.push(std::mem::take(&mut line));
            columns = 0;
        }
        line.push_str(glyph.symbol);
        columns += cells;
    }
    lines.push(line);
    lines
}

#[cfg(test)]
mod theme_tests {
    use super::resolve_depth;
    use kubesmith_core::settings::ColorDepth;

    #[test]
    fn auto_depth_uses_terminal_capability_hints() {
        assert_eq!(
            resolve_depth(ColorDepth::Auto, Some("truecolor"), None),
            ColorDepth::Truecolor
        );
        assert_eq!(
            resolve_depth(ColorDepth::Auto, None, Some("xterm-256color")),
            ColorDepth::Colors256
        );
        assert_eq!(
            resolve_depth(ColorDepth::Auto, None, Some("dumb")),
            ColorDepth::Colors16
        );
        assert_eq!(
            resolve_depth(
                ColorDepth::Colors16,
                Some("truecolor"),
                Some("xterm-256color")
            ),
            ColorDepth::Colors16
        );
    }
}
