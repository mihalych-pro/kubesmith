use kubesmith_app::workspace::{
    CurrentContext, DocumentSummary, ExternalState, FileRow, LoadState, MonitorState, RowId,
    StartupState, WorkspaceProjection,
};
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::shell::Shell;

use super::super::text::{Texts, literal, monitor, startup};
use super::super::{FileItem, Focus, Screen, file_items};
use super::{
    ACCENT, BRAND, ERROR, FILE_SELECTED, MUTED, NORMAL, PASS, WARNING, focus_style, line, pack,
    panel, paragraph, pointer, row, selection, split_columns, split_rows,
};

impl Screen {
    pub(super) fn selected_file<'a>(&self, shell: &'a Shell) -> Option<&'a FileRow> {
        let id = shell.selected_row()?;
        shell
            .snapshot()?
            .projection
            .rows
            .iter()
            .find(|row| row.id == id)
    }

    pub(super) fn header(
        &self,
        frame: &mut Frame,
        area: Rect,
        shell: &Shell,
        selected: Option<&FileRow>,
        wide: bool,
    ) {
        let (brand, rest) = split_columns(area, 11);
        line(frame, brand, " kubesmith ", BRAND);
        let (_, rest) = split_columns(rest, 2);
        let mut status = Vec::new();
        if let Some(snapshot) = shell.snapshot() {
            if shell.stale() {
                status.push(self.texts.label("workspace-stale"));
            } else {
                let (startup_key, startup_reason) = startup(snapshot.startup);
                let (monitor_key, monitor_reason) = monitor(snapshot.monitor);
                let monitoring = matches!(snapshot.monitor, MonitorState::Ready { .. });
                let totals = snapshot.projection.totals;
                let incomplete_data = totals.pending_source_count > 0
                    || totals.unavailable_source_count > 0
                    || totals.unavailable_document_count > 0;
                if startup_key != monitor_key
                    && (snapshot.startup != StartupState::Ready
                        || (monitoring
                            && !snapshot.progress.reconciliation_pending
                            && !incomplete_data))
                {
                    status.push(self.texts.label(startup_key));
                }
                if let Some(reason) = startup_reason {
                    status.push(self.texts.label(reason));
                }
                status.push(self.texts.label(monitor_key));
                if let Some(reason) = monitor_reason
                    && Some(reason) != startup_reason
                {
                    status.push(self.texts.label(reason));
                }
            }
        } else {
            status.push(self.texts.label(if shell.stale() {
                "workspace-read-failed"
            } else {
                "startup-initializing"
            }));
        }
        let status_style = if shell.stale()
            || shell
                .snapshot()
                .is_some_and(|snapshot| matches!(snapshot.startup, StartupState::Incomplete(_)))
        {
            WARNING
        } else {
            MUTED
        };
        let mut status = vec![Span::styled(status.join(" · "), status_style)];
        if wide
            && let Some(changed) = shell
                .snapshot()
                .map(|snapshot| snapshot.projection.totals.changed_document_count)
            && changed > 0
        {
            status.push(Span::styled("   ● ", WARNING));
            status.push(Span::styled(
                self.texts.count("count-changed-files", Some(changed)),
                MUTED,
            ));
        }
        let status = Line::from(status);
        if wide && status.width() < usize::from(rest.width) {
            let (path_area, status_area) = split_columns(rest, rest.width - status.width() as u16);
            if let Some(path) = selected.and_then(|file| file.display_path.as_deref()) {
                let (path_area, _) = split_columns(path_area, path_area.width.saturating_sub(2));
                line(frame, path_area, literal(&path.to_string_lossy()), MUTED);
            }
            frame.render_widget(status, status_area);
        } else {
            frame.render_widget(status, rest);
        }
    }

    fn progress(&self, shell: &Shell) -> Vec<Span<'static>> {
        let Some(snapshot) = shell.snapshot() else {
            return Vec::new();
        };
        [
            ("progress-attempted", snapshot.progress.attempted),
            ("progress-remaining", snapshot.progress.remaining),
        ]
        .map(|(key, value)| Span::styled(self.texts.count(key, value), MUTED))
        .into()
    }

    fn totals(&self, shell: &Shell) -> Vec<Span<'static>> {
        let Some(snapshot) = shell.snapshot() else {
            return Vec::new();
        };
        let totals = snapshot.projection.totals;
        [
            ("count-files", totals.file_row_count),
            ("count-open-documents", totals.open_document_count),
            ("group-backups", totals.backup_row_count),
            ("count-changed-files", totals.changed_document_count),
            ("count-pending-sources", totals.pending_source_count),
            ("count-unavailable-sources", totals.unavailable_source_count),
            (
                "count-unavailable-documents",
                totals.unavailable_document_count,
            ),
        ]
        .map(|(key, count)| Span::styled(self.texts.count(key, Some(count)), MUTED))
        .into()
    }

    pub(super) fn workspace_lines(&self, shell: &Shell, width: u16) -> Vec<Line<'static>> {
        let mut lines = pack(self.progress(shell), width);
        lines.extend(pack(self.totals(shell), width));
        lines
    }

    pub(super) fn draw_files(&mut self, frame: &mut Frame, area: Rect, shell: &Shell) {
        let focused = self.focus == Focus::Files;
        let inside = panel(frame, area, self.texts.label("files"), focused);
        self.targets.files = inside;
        let items = file_items(shell);
        let cursor = self.file_cursor(&items, shell);
        let Some(snapshot) = shell.snapshot() else {
            return;
        };
        if items.is_empty() {
            let complete = matches!(
                snapshot.startup,
                StartupState::Ready | StartupState::BrowserEmpty
            ) && !snapshot.progress.reconciliation_pending
                && !shell.stale()
                && snapshot.progress.remaining == Some(0);
            let key = if shell.stale() {
                "workspace-stale"
            } else if complete {
                "workspace-empty"
            } else if snapshot.startup == StartupState::Ready {
                "monitor-reconciling"
            } else {
                startup(snapshot.startup).0
            };
            line(frame, inside, self.texts.label(key), NORMAL);
            return;
        }

        let selected_row = shell.selected_row();
        let (_, inside) = split_rows(inside, 1);
        self.files.offset = self.files.offset.min(items.len() - 1);
        if std::mem::take(&mut self.files.reveal)
            && let Some(index) = items.iter().position(|item| Some(item.target()) == cursor)
        {
            if index < self.files.offset {
                self.files.offset = index;
            } else {
                let mut available = inside.height;
                let start = items[self.files.offset..=index]
                    .iter()
                    .rev()
                    .take_while(|item| {
                        if item.height(selected_row) > available {
                            return false;
                        }
                        available -= item.height(selected_row);
                        true
                    })
                    .count();
                self.files.offset = (index + 1).saturating_sub(start.max(1));
            }
        }
        self.files.page = 0;
        let mut rest = inside;
        for item in &items[self.files.offset..] {
            if rest.height < item.height(selected_row) {
                break;
            }
            let selected = Some(item.target()) == cursor;
            let (item_area, next) = split_rows(rest, item.height(selected_row));
            let hit = match item {
                FileItem::Row(_) => split_rows(item_area, item_area.height - 1).0,
                FileItem::Backups => item_area,
            };
            self.targets.hits.push((hit, item.target()));
            self.files.page += 1;
            rest = next;
            match item {
                FileItem::Backups => {
                    let expanded = if shell.backups_expanded() {
                        '▾'
                    } else {
                        '▸'
                    };
                    let title = self.texts.count(
                        "group-backups",
                        Some(snapshot.projection.totals.backup_row_count),
                    );
                    line(
                        frame,
                        item_area,
                        format!("{expanded} {title}"),
                        if selected {
                            selection(true, focused)
                        } else {
                            MUTED
                        },
                    );
                }
                FileItem::Row(file) => draw_file(
                    frame,
                    item_area,
                    self.texts,
                    &snapshot.projection,
                    file,
                    Some(file.id) == selected_row,
                    selected && focused,
                ),
            }
        }
    }

    pub(super) fn draw_file_notices(
        &self,
        frame: &mut Frame,
        mut area: Rect,
        shell: &Shell,
        file: &FileRow,
        include_status: bool,
    ) -> Rect {
        let Some(snapshot) = shell.snapshot() else {
            return area;
        };
        if file.is_backup && !shell.backups_expanded() {
            area = paragraph(
                frame,
                area,
                self.texts.label("file-selection-hidden"),
                WARNING,
                2,
            );
        }
        if include_status || matches!(file.id, RowId::Source(_)) {
            let status = self.texts.file_status(file, &snapshot.projection);
            area = paragraph(frame, area, &status, MUTED, 2);
        }
        if let Some(document) = shell.selected_document()
            && let Some(message) = self.texts.external(document.external_state)
        {
            let style = match document.external_state {
                ExternalState::Changed | ExternalState::Missing | ExternalState::Unknown(_) => {
                    WARNING
                }
                _ => MUTED,
            };
            area = paragraph(frame, area, &message, style, 2);
        }
        area
    }

    pub(super) fn draw_details(
        &self,
        frame: &mut Frame,
        area: Rect,
        shell: &Shell,
        selected: Option<&FileRow>,
        wide: bool,
    ) {
        let entry = shell
            .selected_entry()
            .and_then(|id| self.entry_rows(shell).iter().find(|entry| entry.id == id));
        let title = entry
            .map(|entry| self.entry_name(entry))
            .or_else(|| selected.map(|file| literal(&file.display_name)))
            .unwrap_or_default();
        let inside = panel(
            frame,
            area,
            &title,
            self.focus == Focus::Entries && entry.is_some() && !self.editable(shell),
        );
        let inside = if wide {
            let (_, inside) = split_columns(inside, 2);
            split_columns(inside, inside.width.saturating_sub(2)).0
        } else {
            inside
        };
        let summary_lines = if wide {
            self.workspace_lines(shell, inside.width)
        } else {
            Vec::new()
        };
        let (file_area, workspace_area) = split_rows(
            inside,
            inside.height.saturating_sub(summary_lines.len() as u16),
        );
        let mut rest = split_rows(file_area, 1).1;
        if entry.is_some() {
            rest = paragraph(
                frame,
                rest,
                if self.editable(shell) {
                    self.texts.help(if self.tab == super::Tab::Users {
                        "user-terminal-help"
                    } else {
                        "cluster-terminal-help"
                    })
                } else {
                    self.texts.native("entry-details-unavailable")
                },
                MUTED,
                2,
            );
        }
        if let Some(file) = selected
            && let Some(snapshot) = shell.snapshot()
        {
            rest = self.draw_file_notices(frame, rest, shell, file, true);
            for (fact, style) in file_facts(self.texts, &snapshot.projection, file) {
                rest = paragraph(frame, rest, &fact, style, 2);
            }
        }
        for (index, line) in summary_lines.into_iter().enumerate() {
            frame.render_widget(line, row(workspace_area, index as u16));
        }
    }
}

pub(super) fn document_for<'a>(
    projection: &'a WorkspaceProjection,
    file: &FileRow,
) -> Option<&'a DocumentSummary> {
    match file.id {
        RowId::Document(id) => projection.document(id),
        RowId::Source(_) => None,
    }
}

fn draw_file(
    frame: &mut Frame,
    area: Rect,
    texts: Texts,
    projection: &WorkspaceProjection,
    file: &FileRow,
    selected: bool,
    focused: bool,
) {
    let document = document_for(projection, file);
    let dirty = if document.is_some_and(|document| document.dirty) {
        "* "
    } else {
        ""
    };
    let style = if selected {
        focus_style(FILE_SELECTED, focused)
    } else {
        NORMAL
    };
    let mark = Span::styled(pointer(selected).to_string(), ACCENT);
    let name = Span::raw(format!(" {dirty}{}", literal(&file.display_name)));
    let name = Line::from(vec![mark, name]).style(style);

    let mut indicators = Vec::new();
    if let Some(document) = document {
        let diagnostics = document.diagnostics;
        if diagnostics.errors > 0 {
            indicators.push(Span::styled(format!("✗{}", diagnostics.errors), ERROR));
        }
        if diagnostics.warnings > 0 {
            indicators.push(Span::styled(format!(" ⚠{}", diagnostics.warnings), WARNING));
        }
        match document.external_state {
            ExternalState::Unchanged | ExternalState::NotTracked
                if indicators.is_empty()
                    && document.syntax_error.is_none()
                    && document.counts.clusters.is_some()
                    && document.counts.users.is_some()
                    && document.counts.contexts.is_some()
                    && !matches!(document.current_context, CurrentContext::Unavailable) =>
            {
                indicators.push(Span::styled("✓", PASS))
            }
            ExternalState::Unchanged | ExternalState::NotTracked => {}
            _ => indicators.push(Span::styled(" ●", WARNING)),
        }
    } else {
        let pending = file.primary_source.is_some_and(|id| {
            projection
                .sources
                .iter()
                .any(|source| source.id == id && source.load_state == LoadState::Pending)
        });
        indicators.push(Span::styled(if pending { "…" } else { "!" }, WARNING));
    }
    let indicator = Line::from(indicators).style(style);
    let name_row = row(area, 0);
    frame.buffer_mut().set_style(name_row, style);
    let reserved = (indicator.width() as u16 + 1).min(name_row.width / 2);
    let (left, right) = split_columns(name_row, name_row.width - reserved);
    frame.render_widget(name, left);
    let (right, _) = split_columns(right, reserved.saturating_sub(1));
    frame.render_widget(indicator.right_aligned(), right);

    if selected {
        let (_, detail) = split_columns(row(area, 1), 2);
        let status = if document.is_some() {
            file.display_path
                .as_deref()
                .map(|path| literal(&path.to_string_lossy()))
        } else {
            None
        };
        if let Some(path) = status {
            let path = Line::styled(path, MUTED);
            if path.width() > usize::from(detail.width) {
                let (marker, tail) = split_columns(detail, 1);
                line(frame, marker, "…", MUTED);
                frame.render_widget(path.right_aligned(), tail);
            } else {
                frame.render_widget(path, detail);
            }
        } else {
            line(frame, detail, texts.file_status(file, projection), MUTED);
        }
    }
}

pub(super) fn file_facts(
    texts: Texts,
    projection: &WorkspaceProjection,
    file: &FileRow,
) -> Vec<(String, Style)> {
    let document = document_for(projection, file);
    let mut facts = vec![
        (
            texts.count(
                "count-servers",
                document.and_then(|document| document.counts.clusters),
            ),
            NORMAL,
        ),
        (
            texts.count(
                "count-users",
                document.and_then(|document| document.counts.users),
            ),
            NORMAL,
        ),
        (
            texts.count(
                "count-contexts",
                document.and_then(|document| document.counts.contexts),
            ),
            NORMAL,
        ),
    ];
    let current = match document.map(|document| &document.current_context) {
        Some(CurrentContext::Set { name }) => {
            texts.named("current-context", "name", &literal(name))
        }
        Some(CurrentContext::Unset) => texts.label("current-context-unset").into(),
        _ => texts.label("current-context-unavailable").into(),
    };
    facts.push((current, NORMAL));
    if let Some(document) = document {
        for span in severity(
            texts,
            document.diagnostics.errors,
            document.diagnostics.warnings,
        ) {
            if !span.content.trim().is_empty() {
                facts.push((span.content.into_owned(), span.style));
            }
        }
    } else {
        facts.push((texts.label("validation-unavailable").into(), MUTED));
    }
    facts
}

pub(super) fn severity(texts: Texts, errors: usize, warnings: usize) -> Vec<Span<'static>> {
    vec![
        Span::styled(
            format!("✗ {}", texts.count("count-errors", Some(errors))),
            if errors > 0 { ERROR } else { MUTED },
        ),
        Span::raw("  "),
        Span::styled(
            format!("⚠ {}", texts.count("count-warnings", Some(warnings))),
            if warnings > 0 { WARNING } else { MUTED },
        ),
    ]
}
