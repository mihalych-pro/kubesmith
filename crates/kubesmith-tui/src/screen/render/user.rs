use super::*;
use crate::screen::{
    Patterns, Texts,
    cluster::{
        Command,
        user::{Cell, Control as C, UserForm, View, key, label},
    },
};
use kubesmith_app::commands::{ClusterSeverityDto, UserFieldDto::*};
use kubesmith_core::schema;

impl Screen {
    pub(super) fn user_help(&self, shell: &Shell, sections: &mut Vec<String>) {
        let t = self.texts;
        if let Some(form) = &self.editor.user {
            let k = form
                .popup
                .as_ref()
                .map_or_else(|| form.focus.key(form), |p| p.title);
            *sections = vec![label(t, k).into(), form.hint(t, None).into()];
            if let Some(help) = schema::help(k, t.0) {
                sections.push(help.description.clone());
            }
            if matches!(form.focus, C::Scalar(ClientCertificateData | ClientKeyData)) {
                sections.push(t.help("user-credential-paste-encoding").into());
            }
            if matches!(form.focus, C::Type(_)) {
                for mode in [
                    "user-exec-mode-automatic",
                    "user-exec-mode-text",
                    "user-exec-mode-secret",
                ] {
                    sections.push(format!("{} · {}", t.label(mode), t.help(mode)));
                }
            }
            sections.push(format!(
                "Ctrl+R · {}   Ctrl+D · {}",
                t.help("user-reveal"),
                t.help("user-jwt-open")
            ));
            for command in [
                Command::Keep,
                Command::Replace,
                Command::Clear,
                Command::Apply,
            ] {
                let (key, label) = command.label();
                sections.push(format!("{} · {}", key.replace('^', "Ctrl+"), t.help(label)));
            }
        } else if !self.editable(shell) || self.focus != Focus::Entries {
            return;
        }
        sections.push(t.help("user-terminal-help").into());
        for command in self.editor_commands(shell) {
            let (k, l) = command.label_for(self.tab);
            sections.push(format!("{k} · {}", t.help(l)));
        }
    }

    pub(super) fn draw_user(&mut self, frame: &mut Frame, area: Rect, shell: &Shell, wide: bool) {
        let Some(form) = &self.editor.user else {
            return;
        };
        let t = self.texts;
        let mut title = if form.detail.is_some() {
            form.input(Name)
                .map(|v| literal(&v.value))
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| t.label("user-edit").into())
        } else {
            t.label("user-add").into()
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
        let rows = form_rows(form, t, body.width.saturating_sub(1), &self.patterns, wide);
        if !form.stale {
            if let Some(field) = form.importing {
                let action = C::Import(field);
                let caption = format!(" Enter {} ", t.label(action.key(form)));
                let (ok, cancel) = split_columns(bar, Span::raw(&caption).width() as u16);
                line(frame, ok, caption, ACCENT);
                line(
                    frame,
                    cancel,
                    format!(" Esc {} ", t.label("cluster-cancel")),
                    MUTED,
                );
                self.targets.hits.extend([
                    (ok, Target::User(action)),
                    (cancel, Target::User(C::Cancel)),
                ]);
            } else if form.focus.text() {
                self.command_bar(
                    frame,
                    bar,
                    &[Command::Keep, Command::Replace, Command::Clear],
                );
            } else if matches!(form.focus, C::Choose(_) | C::Type(_) | C::Preset) {
                line(
                    frame,
                    bar,
                    format!(" ← →   {}", t.help("user-terminal-help")),
                    MUTED,
                );
            }
        }
        let Some(form) = &mut self.editor.user else {
            return;
        };
        self.targets.form = body;
        let scroll = &mut form.scroll;
        scroll.page = body.height as usize;
        scroll.max_offset = rows.len().saturating_sub(scroll.page);
        if std::mem::take(&mut form.reveal)
            && let Some(focus) = rows
                .iter()
                .position(|r| r.iter().any(|(c, _)| *c == Some(form.focus)))
        {
            scroll.offset = scroll
                .offset
                .min(focus)
                .max((focus + 2).saturating_sub(scroll.page));
        }
        scroll.offset = scroll.offset.min(scroll.max_offset);
        for (i, r) in rows
            .into_iter()
            .skip(scroll.offset)
            .take(scroll.page)
            .enumerate()
        {
            let mut rest = row(body, i as u16);
            if r.iter().any(|(c, _)| *c == Some(form.focus)) {
                frame.buffer_mut().set_style(rest, NORMAL.bg(rgb(0x15151c)));
            }
            for (control, value) in r {
                let (hit, next) = split_columns(rest, value.width().min(u16::MAX as usize) as u16);
                if let Some(c) = control
                    && !form.stale
                {
                    self.targets.hits.push((hit, Target::User(c)));
                }
                frame.render_widget(value, hit);
                rest = next;
            }
        }
        if let Some(y) =
            (scroll.offset * scroll.page.saturating_sub(1)).checked_div(scroll.max_offset)
        {
            line(
                frame,
                split_columns(row(body, y as u16), body.width.saturating_sub(1)).1,
                "┃",
                ACCENT,
            );
        }
    }

    pub(super) fn draw_user_popup(&mut self, frame: &mut Frame, area: Rect) {
        let Some(popup) = self.editor.user.as_mut().and_then(|u| u.popup.as_mut()) else {
            return;
        };
        let t = self.texts;
        let (jwt, source, action) = match &popup.view {
            View::Jwt { payload, .. } => (
                true,
                payload.as_ref().unwrap_or(&popup.lines),
                Some(if payload.is_some() {
                    "user-jwt-hide-payload"
                } else {
                    "user-jwt-show-payload"
                }),
            ),
            View::Preset(_) => (false, &popup.lines, Some("cluster-confirm")),
            View::Note => (false, &popup.lines, None),
        };
        let expanded = matches!(
            popup.view,
            View::Jwt {
                payload: Some(_),
                ..
            }
        );
        let width = area.width.min(74);
        let mut lines = Vec::new();
        for value in source {
            lines.extend(wrap(&literal(value), width.saturating_sub(6)));
        }
        let height = if expanded {
            area.height.saturating_sub(2).max(10)
        } else if jwt {
            11
        } else {
            lines.len().saturating_add(5).min(area.height as usize) as u16
        };
        let mut window = overlay(area, width, height);
        if jwt && !expanded && area.height >= 20 {
            window.y = window.y.saturating_sub(1);
        }
        if area.right().saturating_sub(window.right()) >= 2 && window.bottom() < area.bottom() {
            let shadow = Rect::new(window.x + 2, window.y + 1, width, height);
            frame.render_widget(Clear, shadow);
            frame
                .buffer_mut()
                .set_style(shadow, NORMAL.bg(rgb(0x07070a)));
        }
        frame.render_widget(Clear, window);
        frame.buffer_mut().set_style(window, POPUP);
        let inside = panel(frame, window, t.label(popup.title), true);
        self.targets = Targets::default();
        let body = if jwt {
            line(
                frame,
                inside,
                format!("  ⚠ {}", t.label("user-jwt-unverified")),
                WARNING,
            );
            split_rows(inside, 1).1
        } else {
            inside
        };
        let (body, buttons) = split_rows(body, body.height.saturating_sub(1));
        let scroll = &mut popup.scroll;
        scroll.page = body.height as usize;
        scroll.max_offset = lines.len().saturating_sub(scroll.page);
        scroll.offset = scroll.offset.min(scroll.max_offset);
        for (i, value) in lines
            .into_iter()
            .skip(scroll.offset)
            .take(scroll.page)
            .enumerate()
        {
            line(
                frame,
                split_columns(row(body, i as u16), 2).1,
                value,
                NORMAL,
            );
        }
        if let Some(y) =
            (scroll.offset * scroll.page.saturating_sub(1)).checked_div(scroll.max_offset)
        {
            line(
                frame,
                split_columns(row(body, y as u16), body.width.saturating_sub(1)).1,
                "┃",
                ACCENT,
            );
        }
        let back = if popup.title == "user-reveal" {
            "user-hide"
        } else {
            "user-back"
        };
        let close = format!(" Esc {} ", t.label(back));
        let (rest, hit) = split_columns(
            buttons,
            buttons
                .width
                .saturating_sub(Span::raw(&close).width() as u16),
        );
        self.targets.hits.push((hit, Target::User(C::Close)));
        line(frame, hit, close, MUTED);
        if let Some(key) = action {
            let caption = format!(" Enter {} ", t.label(key));
            let (hit, rest) = split_columns(rest, Span::raw(&caption).width() as u16);
            self.targets.hits.push((hit, Target::User(C::Proceed)));
            line(frame, hit, caption, ACCENT);
            if scroll.max_offset > 0 {
                line(frame, rest, " ↑↓ PgUp/PgDn", MUTED);
            }
        }
    }
}

type Row = Vec<(Option<C>, Line<'static>)>;
fn note(rows: &mut Vec<Row>, width: u16, value: &str, style: Style) {
    rows.extend(
        wrap(value, width.saturating_sub(2))
            .into_iter()
            .map(|line| vec![(None, Line::styled(format!("  {line}"), style))]),
    );
}
fn form_rows(form: &UserForm, t: Texts, width: u16, patterns: &Patterns, wide: bool) -> Vec<Row> {
    let mut rows = Vec::new();
    if wide {
        rows.push(vec![]);
    }
    for group in form.controls() {
        let mut used = 0;
        let first = group[0];
        let mut current = vec![];
        if matches!(first, C::Choose(_)) && wide {
            let method = t.label("user-auth-method");
            let cells = group
                .iter()
                .map(|c| 6 + Span::raw(t.label(c.key(form))).width())
                .sum::<usize>();
            let title_width = Span::raw(method).width() + 2;
            if title_width + cells <= width as usize {
                used = title_width;
                current.push((None, Line::styled(format!("  {method}"), MUTED)));
            }
        }
        if first == C::Add(ExecEnvironment, None)
            && (patterns.invalid_environment
                || form
                    .detail
                    .as_ref()
                    .is_some_and(|d| d.environment_patterns_invalid))
        {
            note(
                &mut rows,
                width,
                t.help("user-exec-env-pattern-problem"),
                WARNING,
            );
        }
        for c in group {
            let field = control_line(form, t, c, width, patterns);
            if used > 0 && used + field.width() > width as usize {
                rows.push(std::mem::take(&mut current));
                used = 0;
            }
            used += field.width();
            current.push((Some(c), field));
        }
        rows.push(current);
        if first == C::ExtensionList {
            metadata(&mut rows, form, t, width, wide);
        }
        if wide && !matches!(first, C::Impersonation | C::Cell(..)) {
            rows.push(vec![]);
        }
    }
    rows
}
fn metadata(rows: &mut Vec<Row>, form: &UserForm, t: Texts, width: u16, wide: bool) {
    let Some(detail) = &form.detail else { return };
    let names = |items: &Option<Vec<Option<String>>>, empty: &str| match items {
        None => t.label("unavailable").into(),
        Some(items) if items.is_empty() => t.label(empty).into(),
        Some(items) => items
            .iter()
            .map(|v| {
                v.as_deref()
                    .map(literal)
                    .unwrap_or_else(|| t.label("entry-name-missing").into())
            })
            .collect::<Vec<_>>()
            .join(", "),
    };
    if form.extensions {
        note(
            rows,
            width,
            &names(&detail.extensions, "entries-empty"),
            MUTED,
        );
        if !detail.extra_keys.is_empty() {
            note(
                rows,
                width,
                &format!(
                    "{}  {}",
                    t.label("cluster-extra"),
                    literal(&detail.extra_keys.join(", "))
                ),
                MUTED,
            );
        }
    }
    if wide {
        rows.push(vec![]);
    }
    note(
        rows,
        width,
        &format!(
            "{}{}{}",
            t.label("user-usage"),
            " ".repeat(1 + 13usize.saturating_sub(Span::raw(t.label("user-usage")).width())),
            names(&detail.contexts, "user-unused")
        ),
        NORMAL.fg(rgb(0x60a5fa)),
    );
    if detail.ambiguous {
        note(rows, width, t.label("user-ambiguous"), WARNING);
    }
    for finding in &detail.diagnostics {
        let style = match finding.severity {
            ClusterSeverityDto::Error => ERROR,
            ClusterSeverityDto::Warning => WARNING,
            ClusterSeverityDto::Info => MUTED,
        };
        note(
            rows,
            width,
            &format!(
                "{} · {}",
                label(t, key(finding.field)),
                literal(&finding.message)
            ),
            style,
        );
    }
}
fn control_line(form: &UserForm, t: Texts, c: C, width: u16, patterns: &Patterns) -> Line<'static> {
    let active = form.focus == c;
    let title = label(t, c.key(form));
    let marker = form.marker(c, t, patterns);
    let style = if active { ACCENT } else { MUTED };
    let mut spans = vec![Span::styled(format!("{} ", pointer(active)), style)];
    if c.text() || matches!(c, C::Preset | C::Info) {
        let caption = match c {
            C::Cell(i, cell)
                if cell == Cell::Value && matches!(i.field, ExecEnvironment | ProviderConfig) =>
            {
                "= ".into()
            }
            C::Cell(i, _) => format!(
                "{}{} ",
                if i.parent.is_some() { "  " } else { "" },
                i.row + 1
            ),
            _ => format!(
                "{title}{}",
                " ".repeat(1 + 12usize.saturating_sub(Span::raw(title).width()))
            ),
        };
        let available = width.saturating_sub(2 + Span::raw(&caption).width() as u16);
        let size = available.min(match c {
            C::Cell(i, Cell::Name) if i.field != ImpersonateExtra => 18,
            C::Cell(..) => 28,
            _ => 42,
        });
        spans.push(Span::styled(caption, style));
        let value = if form.value(c).is_some_and(|v| v.overflow) {
            t.label("reason-too-large").into()
        } else if let Some(value) = marker {
            literal(&value)
        } else if let Some(input) = form.value(c) {
            if active {
                prompt::cursor_text(input, size.saturating_sub(4) as usize)
            } else {
                literal(&input.value)
            }
        } else {
            String::new()
        };
        let value = cluster::clip(&value, size.saturating_sub(2));
        let padding = (size as usize).saturating_sub(1 + Span::raw(&value).width());
        let background = if active {
            NORMAL.fg(rgb(0xe0e7ff)).bg(rgb(0x1e1b4b))
        } else {
            NORMAL.bg(rgb(0x18181b))
        };
        spans.push(Span::styled(
            format!(" {value}{}", " ".repeat(padding)),
            background,
        ));
    } else {
        let caption = match c {
            C::Choose(s) => format!(
                "({}) {title}{}",
                if form.section == s { "•" } else { " " },
                if form.section != s && form.populated(s) {
                    " *"
                } else {
                    ""
                }
            ),
            C::Reveal(..) => format!("[ ^R {title} ]"),
            C::Jwt(_) => format!("[ ^D {title} ]"),
            C::Type(_) => format!("[ {} ]", marker.unwrap_or_default()),
            C::Up(_) => "[↑]".into(),
            C::Down(_) => "[↓]".into(),
            C::Delete(_) => "[×]".into(),
            C::Clear(field) => format!(
                "[ {} ]",
                t.named("user-clear-conflict", "field", label(t, key(field)))
            ),
            C::Impersonation | C::ExtensionList => {
                let expanded = if c == C::Impersonation {
                    form.impersonation
                } else {
                    form.extensions
                };
                format!("{} {title}", if expanded { "▾" } else { "▸" })
            }
            C::ReviewModes => format!("[{}] {title}", if form.review_modes { "x" } else { " " }),
            _ => format!("[ {title} ]"),
        };
        let style = if active {
            SELECTED
        } else if matches!(c,C::Choose(s) if s!=form.section) {
            MUTED
        } else {
            ACCENT
        };
        spans.push(Span::styled(caption, style));
    }
    Line::from(spans)
}
