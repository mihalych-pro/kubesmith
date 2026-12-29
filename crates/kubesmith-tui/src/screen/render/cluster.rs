use super::*;
use crate::screen::{
    Texts,
    cluster::{Command, Control, Data, Field, Form, Path as CaFile, Skip},
};
use kubesmith_app::commands::{ClusterSeverityDto, ClusterValue};
use kubesmith_core::schema;
use time::OffsetDateTime;

impl Screen {
    pub(super) fn command_bar(
        &mut self,
        frame: &mut Frame,
        mut area: Rect,
        commands: &[Command],
    ) -> Rect {
        for &command in commands {
            let (key, label) = command.label_for(self.tab);
            let text = Line::from(vec![
                Span::styled(key, ACCENT),
                Span::styled(format!(" {} ", self.texts.label(label)), MUTED),
            ]);
            let (hit, rest) = split_columns(area, text.width() as u16);
            if hit.is_empty() {
                break;
            }
            self.targets.hits.push((hit, Target::Command(command)));
            frame.render_widget(text, hit);
            area = rest;
        }
        area
    }

    pub(super) fn editor_shortcuts(&mut self, frame: &mut Frame, area: Rect, shell: &Shell) {
        let mut commands = vec![Command::Back];
        if self.editor.form.as_ref().is_some_and(|f| !f.stale)
            || self.editor.user.as_ref().is_some_and(|u| !u.stale)
            || self
                .editor
                .context
                .as_ref()
                .is_some_and(|form| form.can_edit())
        {
            commands.push(Command::Apply);
            if area.width < WIDE {
                commands.extend(self.editor_commands(shell));
            }
        }
        let rest = self.command_bar(frame, area, &commands);
        let mut help = format!(
            "F1 {}  Tab ↕  PgUp/PgDn",
            self.texts.native("shortcut-help")
        );
        if area.width >= WIDE {
            let files = self.texts.native("shortcut-files");
            let hit = split_columns(
                split_columns(rest, Span::raw(help.as_str()).width() as u16 + 2).1,
                Span::raw(files).width() as u16 + 3,
            )
            .0;
            self.targets.hits.push((hit, Target::Menu));
            help.push_str(&format!(
                "  F2 {}  Ctrl+S {}",
                self.texts.native("shortcut-files"),
                self.texts.native("shortcut-save")
            ));
        }
        line(frame, rest, help, ACCENT);
    }

    pub(super) fn server_help(&self, shell: &Shell, sections: &mut Vec<String>) {
        let t = self.texts;
        if let Some(modal) = &self.editor.modal {
            *sections = vec![
                t.help(modal.title).into(),
                t.help(modal.buttons[usize::from(modal.accept)]).into(),
            ];
            return;
        }
        if self.editor.context.is_some() || matches!(self.tab, Tab::Contexts | Tab::Linker) {
            self.context_help(sections);
            return;
        }
        if self.tab == Tab::Users {
            self.user_help(shell, sections);
            return;
        }
        if let Some(form) = &self.editor.form {
            *sections = vec![form.focus.title(t).into(), form.focus.hint(t).into()];
            if let Some(help) = schema::help(form.focus.key(), t.0) {
                sections.push(help.description.clone());
            }
            if matches!(form.focus, Control::Field(Field::Server | Field::ProxyUrl)) {
                sections.push(t.help("cluster-url-warning").into());
            }
            sections.push(t.help("cluster-terminal-input").into());
            for command in [
                Command::Keep,
                Command::Replace,
                Command::Clear,
                Command::Apply,
            ] {
                let (key, label) = command.label_for(self.tab);
                sections.push(format!("{} · {}", key.replace('^', "Ctrl+"), t.help(label)));
            }
        } else if !self.editable(shell) || self.focus != Focus::Entries {
            return;
        }
        sections.push(t.help("cluster-terminal-help").into());
        for command in self.editor_commands(shell) {
            let (key, label) = command.label_for(self.tab);
            sections.push(format!("{key} · {}", t.help(label)));
        }
    }

    pub(super) fn draw_editor(&mut self, frame: &mut Frame, area: Rect, shell: &Shell, wide: bool) {
        if self.editor.context.is_some() {
            self.draw_context(frame, area);
            return;
        }
        if self.editor.user.is_some() {
            self.draw_user(frame, area, shell, wide);
            return;
        }
        let Some(form) = &self.editor.form else {
            return;
        };
        let t = self.texts;
        let mut title = if form.detail.is_some() {
            form.text(Field::Name)
                .map(literal)
                .unwrap_or_else(|| t.label("cluster-edit").into())
        } else {
            t.label("cluster-add").into()
        };
        if form.stale {
            title = format!("{} · {title}", t.label("cluster-stale"));
        } else if form.modified() {
            title = format!("* {} · {title}", t.label("cluster-draft"));
        }
        let inside = panel(frame, area, &title, true);
        let totals = if wide {
            self.workspace_lines(shell, inside.width)
        } else {
            vec![]
        };
        let (body, summary) = split_rows(inside, inside.height.saturating_sub(totals.len() as u16));
        for (i, total) in totals.into_iter().enumerate() {
            frame.render_widget(total, row(summary, i as u16));
        }
        let (body, bar) = split_rows(body, body.height.saturating_sub(1));
        let body = if let Some(error) = &form.error {
            paragraph(frame, body, error, ERROR, 2)
        } else {
            body
        };
        let commands = match form.focus {
            Control::Field(_) if !form.stale && form.focus.text() => {
                vec![Command::Keep, Command::Replace, Command::Clear]
            }
            Control::Field(_) if !form.stale => vec![Command::Keep, Command::Clear],
            _ => vec![],
        };
        let rows = editor_rows(form, t, body.width, wide);
        if form.focus == Control::ImportPath {
            let hint = format!(
                "Enter · {}    Esc · {}",
                t.label("cluster-ca-import"),
                t.label("cluster-cancel")
            );
            line(frame, bar, hint, ACCENT);
            self.targets.hits.push((
                split_columns(
                    bar,
                    Span::raw(t.label("cluster-ca-import")).width() as u16 + 8,
                )
                .0,
                Target::Server(Control::Import),
            ));
        } else {
            self.command_bar(frame, bar, &commands);
        }
        let Some(form) = &mut self.editor.form else {
            return;
        };
        self.targets.form = body;
        form.scroll.page = usize::from(body.height);
        form.scroll.max_offset = rows.len().saturating_sub(form.scroll.page);
        if std::mem::take(&mut form.reveal)
            && let Some(index) = rows.iter().position(|r| r.control == Some(form.focus))
        {
            form.scroll.offset = form
                .scroll
                .offset
                .min(index)
                .max((index + 2).saturating_sub(form.scroll.page));
        }
        form.scroll.offset = form.scroll.offset.min(form.scroll.max_offset);
        for (i, r) in rows
            .into_iter()
            .skip(form.scroll.offset)
            .take(form.scroll.page)
            .enumerate()
        {
            let hit = row(body, i as u16);
            if let Some(c) = r.control {
                if c == form.focus {
                    frame.buffer_mut().set_style(hit, NORMAL.bg(rgb(0x15151c)));
                }
                self.targets.hits.push((hit, Target::Server(c)));
            }
            frame.render_widget(r.line, hit);
        }
        if let Some(index) = (form.scroll.offset * form.scroll.page.saturating_sub(1))
            .checked_div(form.scroll.max_offset)
        {
            line(
                frame,
                split_columns(row(body, index as u16), body.width.saturating_sub(1)).1,
                "┃",
                ACCENT,
            );
        }
    }

    pub(super) fn draw_cluster_modal(&mut self, frame: &mut Frame, area: Rect) {
        let Some(modal) = &mut self.editor.modal else {
            return;
        };
        let t = self.texts;
        let width = area.width.min(76);
        let effects: Vec<_> = modal
            .effects
            .iter()
            .flat_map(|text| wrap(text, width.saturating_sub(4)))
            .collect();
        let window = overlay(
            area,
            width,
            effects.len().saturating_add(6).min(area.height as usize) as u16,
        );
        frame.render_widget(Clear, window);
        frame.buffer_mut().set_style(window, POPUP);
        let inside = panel(frame, window, t.label(modal.title), true);
        self.targets = Targets::default();
        modal.scroll.page = inside.height.saturating_sub(2) as usize;
        modal.scroll.max_offset = effects.len().saturating_sub(modal.scroll.page);
        modal.scroll.offset = modal.scroll.offset.min(modal.scroll.max_offset);
        for (i, effect) in effects
            .into_iter()
            .skip(modal.scroll.offset)
            .take(modal.scroll.page)
            .enumerate()
        {
            line(
                frame,
                split_columns(row(inside, i as u16), 1).1,
                effect,
                WARNING,
            );
        }
        for (i, key) in modal.buttons.iter().enumerate() {
            let hit = row(inside, inside.height.saturating_sub(2) + i as u16);
            let active = usize::from(modal.accept) == i;
            let style = if active {
                selection(true, true)
            } else {
                NORMAL
            };
            self.targets.hits.push((hit, Target::Answer(i == 1)));
            line(
                frame,
                hit,
                format!("{} {}", pointer(active), t.label(key)),
                style,
            );
        }
    }
}

struct Row {
    control: Option<Control>,
    line: Line<'static>,
}

fn note(rows: &mut Vec<Row>, text: &str, style: Style, width: u16) {
    for value in wrap(text, width.saturating_sub(4)) {
        rows.push(Row {
            control: None,
            line: Line::styled(format!("  {value}"), style),
        });
    }
}

fn editor_rows(form: &Form, t: Texts, width: u16, wide: bool) -> Vec<Row> {
    let mut rows = vec![];
    if wide {
        note(&mut rows, "", NORMAL, width);
    }
    for control in form.controls() {
        let focused = form.focus == control;
        let label = control.title(t);
        let style = if focused { ACCENT } else { MUTED };
        let mut spans = vec![Span::styled(format!("{} ", pointer(focused)), style)];
        if control.text() || matches!(control, Control::Field(_)) {
            let label_width = Span::raw(label).width();
            let start = (label_width.max(12) + 4) as u16;
            spans.push(Span::styled(
                format!(
                    "{label}{}",
                    " ".repeat(1 + 12usize.saturating_sub(label_width))
                ),
                style,
            ));
            let size = width
                .saturating_sub(start + 2)
                .min(if wide { 42 } else { width });
            let value = display(form, control, t, size);
            let clipped = clip(&value, size.saturating_sub(2));
            let padding = usize::from(size).saturating_sub(1 + Span::raw(&clipped).width());
            let style = if focused {
                NORMAL.fg(rgb(0xe0e7ff)).bg(rgb(0x1e1b4b))
            } else {
                NORMAL.bg(rgb(0x18181b))
            };
            spans.push(Span::styled(
                format!(" {clipped}{}", " ".repeat(padding)),
                style,
            ));
        } else {
            spans.push(Span::styled(
                format!("[ {label} ]"),
                if focused {
                    selection(true, true)
                } else {
                    ACCENT
                },
            ));
        }
        rows.push(Row {
            control: Some(control),
            line: Line::from(spans),
        });
        if let Control::Field(field) = control {
            field_notes(&mut rows, form, field, t, width);
        }
        if wide {
            note(&mut rows, "", NORMAL, width);
        }
    }
    if let Some(detail) = &form.detail {
        let names = |names: &Option<Vec<Option<String>>>, empty: &str| match names {
            None => t.label("unavailable").into(),
            Some(names) if names.is_empty() => t.label(empty).into(),
            Some(names) => names
                .iter()
                .map(|name| {
                    name.as_deref()
                        .map(literal)
                        .unwrap_or_else(|| t.label("entry-name-missing").into())
                })
                .collect::<Vec<_>>()
                .join(", "),
        };
        let usage = names(&detail.contexts, "cluster-unused");
        note(
            &mut rows,
            &format!("{}  {usage}", t.label("cluster-usage")),
            NORMAL.fg(rgb(0x60a5fa)),
            width,
        );
        if detail.ambiguous {
            note(&mut rows, t.label("cluster-ambiguous"), WARNING, width);
        }
        if let Some(help) = schema::help("Cluster.extensions", t.0) {
            let extensions = names(&detail.extensions, "entries-empty");
            note(
                &mut rows,
                &format!("{}  {extensions}", help.title),
                MUTED,
                width,
            );
        }
        if !detail.extra_keys.is_empty() {
            note(
                &mut rows,
                &format!(
                    "{}  {}",
                    t.label("cluster-extra"),
                    literal(&detail.extra_keys.join(", "))
                ),
                MUTED,
                width,
            );
        }
        field_notes(&mut rows, form, Field::Cluster, t, width);
    }
    rows
}

pub(super) fn clip(value: &str, width: u16) -> String {
    let mut left = usize::from(width);
    let mut visible = String::new();
    for glyph in Span::raw(value).styled_graphemes(NORMAL) {
        let Some(next) = left.checked_sub(Span::raw(glyph.symbol).width()) else {
            break;
        };
        visible.push_str(glyph.symbol);
        left = next;
    }
    visible
}

fn display(form: &Form, control: Control, t: Texts, width: u16) -> String {
    let input = form.input.as_ref().filter(|_| control == form.focus);
    if input.is_some_and(|f| f.overflow) {
        return t
            .label(if control == Control::Field(Data) {
                "cluster-ca-limit"
            } else {
                "reason-too-large"
            })
            .into();
    }
    let Control::Field(field) = control else {
        return input.map_or_else(String::new, |f| {
            prompt::cursor_text(f, usize::from(width.saturating_sub(4)))
        });
    };
    let state = form.state(field);
    let modified = input.is_some_and(|f| f.changed) || state == "cluster-replace";
    if matches!(field, Skip | Field::DisableCompression) {
        let checked = form.enabled(field);
        let key = if checked {
            "cluster-on"
        } else if matches!(state, "cluster-keep" | "cluster-replace") {
            "cluster-off"
        } else {
            state
        };
        return format!("[{}] {}", if checked { "x" } else { " " }, t.label(key));
    }
    if field == Data || (modified && matches!(field, Field::Server | Field::ProxyUrl)) {
        if modified {
            if let Some(f) = input
                && f.changed
            {
                if f.value.is_empty() {
                    return t.label("cluster-clear").into();
                }
                return format!(
                    "••••  {}",
                    t.count("file-review-bytes", Some(f.value.len()))
                );
            }
            return t
                .label(if field == Data {
                    "cluster-ca-pending"
                } else {
                    "cluster-protected"
                })
                .into();
        }
        if field == Data && state == "cluster-keep" {
            return t.label("cluster-protected").into();
        }
    }
    if let Some(input) = input
        && (input.changed || !input.value.is_empty())
    {
        return prompt::cursor_text(input, usize::from(width.saturating_sub(4)));
    }
    form.text(field)
        .map(literal)
        .unwrap_or_else(|| t.label(state).into())
}

fn field_notes(rows: &mut Vec<Row>, form: &Form, field: Field, t: Texts, width: u16) {
    if matches!(field, Field::Server | Field::ProxyUrl) && form.warn(field) {
        note(rows, t.label("cluster-url-warning"), WARNING, width);
    }
    if field == Skip && form.enabled(Skip) {
        let conflict = form.present(CaFile) || form.present(Data);
        let key = if conflict {
            "cluster-tls-conflict"
        } else {
            "cluster-insecure"
        };
        note(
            rows,
            t.label(key),
            if conflict { ERROR } else { WARNING },
            width,
        );
    }
    if field == CaFile && form.present(CaFile) && form.present(Data) {
        note(rows, t.label("cluster-ca-conflict"), ERROR, width);
    }
    if field == Data {
        note(rows, t.label("cluster-ca-paste"), MUTED, width);
    }
    let Some(detail) = &form.detail else { return };
    if field == Data && form.state(Data) == "cluster-invalid" {
        note(rows, t.label("cluster-cert-invalid"), ERROR, width);
    }
    if field == Data
        && form.state(Data) == "cluster-keep"
        && let ClusterValue::Present { value: cert } = &detail.certificate_authority_data
    {
        let date = |seconds: &str| {
            seconds
                .parse()
                .ok()
                .and_then(|time| OffsetDateTime::from_unix_timestamp(time).ok())
                .map_or_else(
                    || t.label("unavailable").to_owned(),
                    |time| time.date().to_string(),
                )
        };
        note(
            rows,
            &t.count("cluster-cert-count", Some(cert.count)),
            BOLD,
            width,
        );
        if let Some(name) = &cert.common_name {
            note(
                rows,
                &format!("{}  {}", t.label("cluster-cert-name"), literal(name)),
                NORMAL,
                width,
            );
        }
        note(
            rows,
            &format!(
                "{} {} · {} {} UTC",
                t.label("cluster-cert-from"),
                date(&cert.not_before),
                t.label("cluster-cert-until"),
                date(&cert.not_after)
            ),
            NORMAL,
            width,
        );
        if cert.expired {
            note(rows, t.label("cluster-cert-expired"), WARNING, width);
        }
    }
    for finding in &detail.diagnostics {
        if finding.field == field || finding.related.contains(&field) {
            let style = match finding.severity {
                ClusterSeverityDto::Error => ERROR,
                ClusterSeverityDto::Warning => WARNING,
                ClusterSeverityDto::Info => MUTED,
            };
            note(rows, &literal(&finding.message), style, width);
        }
    }
}
