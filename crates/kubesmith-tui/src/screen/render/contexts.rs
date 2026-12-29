use super::*;
use crate::screen::{
    Texts,
    cluster::Command,
    contexts::{Control, Lane, reference_text, resolved},
};
use kubesmith_app::commands::{
    ContextLinksDto, ContextReferenceDto, ContextReferenceStateDto, EntryIdDto, EntrySummaryDto,
    NameStateDto,
};

impl Screen {
    pub(super) fn context_help(&self, sections: &mut Vec<String>) {
        let t = self.texts;
        if let Some(form) = &self.editor.context {
            *sections = vec![form.focus.title(t).into(), form.focus.help(t).into()];
            sections.push(t.help("context-terminal-help").into());
            sections.push(format!("←/→ · {}", t.label("linker-select-pair")));
        } else if self.tab == Tab::Linker {
            *sections = vec![t.help("linker-terminal-help").into()];
            sections.push(format!("←/→ · {}", t.native("help-tabs")));
            sections.push(format!("Space · {}", t.label("linker-select-pair")));
            sections.push(format!("F3 · {}", t.help("linker-link")));
            sections.push(t.help("linker-reference-missing").into());
            sections.push(t.help("linker-reference-ambiguous").into());
        } else {
            sections.push(t.help("context-terminal-help").into());
            sections.push(format!("F3 · {}", t.help("context-add")));
        }
    }

    pub(super) fn draw_context(&mut self, frame: &mut Frame, area: Rect) {
        let Some(form) = &mut self.editor.context else {
            return;
        };
        let t = self.texts;
        let mut title = if form.linked {
            t.label("linker-new-link").into()
        } else if let Some(detail) = &form.detail {
            detail
                .relation
                .entry
                .name
                .as_deref()
                .map_or_else(|| t.label("context-edit").into(), literal)
        } else {
            t.label("context-add").into()
        };
        if form.stale {
            title = format!("{} · {title}", t.label("cluster-stale"));
        } else if form.modified() {
            title = format!("* {title}");
        }
        if form.current {
            title = format!("★ {} · {title}", t.label("context-current"));
        }
        let inside = panel(frame, area, &title, true);
        let (fields, status) = split_rows(inside, inside.height.saturating_sub(1));
        self.targets.form = fields;
        let controls = form.controls();
        let stride = if fields.height >= 20 { 2 } else { 1 };
        let page = usize::from(fields.height.div_ceil(stride));
        form.scroll.page = page;
        form.scroll.max_offset = controls.len().saturating_sub(page);
        form.scroll.offset = form.scroll.offset.min(form.scroll.max_offset);
        if std::mem::take(&mut form.reveal)
            && let Some(index) = controls.iter().position(|&control| control == form.focus)
        {
            if index < form.scroll.offset {
                form.scroll.offset = index;
            } else if page > 0 && index - form.scroll.offset >= page {
                form.scroll.offset = index + 1 - page;
            }
        }
        let label_width = [
            Control::Name,
            Control::Server,
            Control::User,
            Control::Namespace,
        ]
        .iter()
        .map(|control| Span::raw(control.title(t)).width() as u16)
        .max()
        .unwrap_or_default()
        .saturating_add(5)
        .min(fields.width / 2);
        for (index, &control) in controls
            .iter()
            .skip(form.scroll.offset)
            .take(page)
            .enumerate()
        {
            let at = row(fields, index as u16 * stride);
            let focused = form.focus == control;
            let style = if focused { SELECTED } else { NORMAL };
            self.targets.hits.push((at, Target::Context(control)));
            let label = format!("{} {}", pointer(focused), control.title(t));
            if let Some(input) = form.input(control) {
                let (left, right) = split_columns(at, label_width);
                line(frame, left, label, style);
                let unset = if control == Control::Namespace {
                    if form
                        .detail
                        .as_ref()
                        .is_some_and(|item| !item.namespace_available)
                    {
                        t.label("unavailable")
                    } else {
                        t.label("context-namespace-unset")
                    }
                } else {
                    t.label("cluster-unset")
                };
                if input.overflow {
                    line(frame, right, t.label("reason-too-large"), ERROR);
                } else if focused
                    && form.can_edit()
                    && (control != Control::Namespace
                        || form
                            .detail
                            .as_ref()
                            .is_none_or(|item| item.namespace_available))
                {
                    line(
                        frame,
                        right,
                        super::prompt::cursor_text(
                            input,
                            usize::from(right.width.saturating_sub(1)),
                        ),
                        style,
                    );
                } else if input.value.is_empty() {
                    line(frame, right, unset, MUTED);
                } else {
                    line(frame, right, literal(&input.value), style);
                }
            } else if matches!(control, Control::Server | Control::User) {
                let (left, right) = split_columns(at, label_width);
                let (value, unresolved) = form.reference(t, control);
                line(frame, left, label, style);
                line(
                    frame,
                    right,
                    format!("‹ {value} ›"),
                    if unresolved { WARNING } else { style },
                );
            } else {
                line(frame, at, label, style);
            }
        }
        if let Some(error) = &form.error {
            line(frame, status, error.as_str(), ERROR);
        } else if self.editor.pending.is_some() {
            line(frame, status, t.label("context-loading"), MUTED);
        } else if form
            .detail
            .as_ref()
            .is_some_and(|item| !item.relation.findings.is_empty())
        {
            let fields: Vec<_> = form
                .detail
                .as_ref()
                .into_iter()
                .flat_map(|item| item.relation.findings.iter())
                .map(|finding| Control::from_field(finding.field).title(t))
                .collect();
            line(frame, status, format!("! {}", fields.join(" · ")), WARNING);
        }
    }

    pub(in crate::screen::render) fn draw_links(
        &mut self,
        frame: &mut Frame,
        area: Rect,
        shell: &Shell,
    ) {
        let t = self.texts;
        let focused = self.focus == Focus::Entries && !self.editor.active();
        let body = panel(frame, area, t.label("tab-linker"), focused);
        self.targets.entries = body;
        let (body, toolbar) = split_rows(body, body.height.saturating_sub(1));
        if self.links.pair(shell).is_some() && !self.editor.active() {
            self.command_bar(frame, toolbar, &[Command::Link]);
        } else {
            line(frame, toolbar, t.label("linker-select-pair"), MUTED);
        }
        let three_columns = body.width >= 96;
        let (lists, facts) = split_rows(body, body.height.saturating_sub(3));
        let page = usize::from(lists.height.saturating_sub(1));
        self.links.pages = [page; 3];
        let Some(graph) = self.links.visible(shell) else {
            let message = if self.links.waiting() {
                t.label("linker-loading")
            } else if self.links.error.is_some() {
                t.label("linker-failed")
            } else {
                t.label("placeholder-linker")
            };
            line(frame, lists, message, MUTED);
            if let Some(error) = &self.links.error {
                line(frame, facts, error.as_str(), ERROR);
            }
            return;
        };
        let selected = self.links.lane.entry(graph, self.links.focused());
        let positions = self.links.positions;
        let left = self.links.pair[0].and_then(|index| Lane::Servers.entry(graph, index));
        let right = self.links.pair[1].and_then(|index| Lane::Users.entry(graph, index));
        let picked = [left.map(|r| &r.id), right.map(|r| &r.id)];
        let view = LinkView {
            texts: t,
            shell,
            graph,
            selected,
            focused,
            picked,
        };
        if three_columns {
            let gap = 5;
            let column_width = lists.width.saturating_sub(gap * 2) / 3;
            let columns = [
                Rect {
                    width: column_width,
                    ..lists
                },
                Rect {
                    x: lists.x + column_width + gap,
                    width: column_width,
                    ..lists
                },
                Rect {
                    x: lists.x + 2 * (column_width + gap),
                    width: lists.width - 2 * (column_width + gap),
                    ..lists
                },
            ];
            let windows = std::array::from_fn(|index| {
                let lane = Lane::ALL[index];
                view.column(
                    frame,
                    &mut self.targets.hits,
                    columns[index],
                    lane,
                    positions[index],
                )
            });
            view.edges(frame, windows);
        } else {
            view.column(
                frame,
                &mut self.targets.hits,
                lists,
                self.links.lane,
                self.links.focused(),
            );
        }
        view.facts(frame, facts);
    }
}

struct LinkView<'a> {
    texts: Texts,
    shell: &'a Shell,
    graph: &'a ContextLinksDto,
    selected: Option<&'a EntrySummaryDto>,
    picked: [Option<&'a EntryIdDto>; 2],
    focused: bool,
}

#[derive(Clone, Copy)]
struct Window {
    rows: Rect,
    offset: usize,
}

impl Window {
    fn visible(self, index: usize) -> Option<u16> {
        (index.checked_sub(self.offset)? < usize::from(self.rows.height))
            .then(|| self.rows.y + (index - self.offset) as u16)
    }
}

impl LinkView<'_> {
    fn column(
        &self,
        frame: &mut Frame,
        targets: &mut Vec<(Rect, Target)>,
        area: Rect,
        lane: Lane,
        cursor: usize,
    ) -> Window {
        let (header, rows) = split_rows(area, 1);
        let count = lane.len(self.graph);
        let heading = self.texts.label(lane.tab().key());
        let title = if lane.available(self.graph) {
            format!("{heading} ({count})")
        } else {
            heading.into()
        };
        line(frame, header, title, ACCENT);
        let height = usize::from(rows.height);
        let offset = cursor
            .saturating_sub(height / 2)
            .min(count.saturating_sub(height));
        if !lane.available(self.graph) {
            line(frame, rows, self.texts.label("linker-unavailable"), MUTED);
        } else if count == 0 {
            let key = if lane == Lane::Contexts {
                "linker-empty"
            } else {
                "entries-empty"
            };
            line(frame, rows, self.texts.label(key), MUTED);
        }
        for index in offset..count.min(offset.saturating_add(height)) {
            let Some(entry) = lane.entry(self.graph, index) else {
                continue;
            };
            let at = row(rows, (index - offset) as u16);
            let selected = self.selected == Some(entry);
            let style = if selected {
                selection(true, self.focused)
            } else if self.highlighted(&entry.id) {
                ACCENT
            } else {
                NORMAL
            };
            let marker = if resolved(&self.graph.current) == Some(&entry.id) {
                '★'
            } else if self.picked.contains(&Some(&entry.id)) {
                '✓'
            } else if lane == Lane::Contexts
                && let Some(relation) = self
                    .graph
                    .contexts
                    .as_ref()
                    .and_then(|list| list.get(index))
                && (resolved(&relation.server).is_none()
                    || resolved(&relation.user).is_none()
                    || !relation.findings.is_empty())
            {
                '!'
            } else {
                pointer(selected)
            };
            line(
                frame,
                at,
                format!("{marker} {}", link_name(self.texts, entry)),
                style,
            );
            if let Some(id) = crate::screen::contexts::native_entry(self.shell, &entry.id) {
                targets.push((at, Target::LinkNode(id)));
            }
        }
        Window { rows, offset }
    }

    fn highlighted(&self, id: &EntryIdDto) -> bool {
        let selected = self.selected.map(|entry| &entry.id);
        self.picked.contains(&Some(id))
            || self.graph.contexts.iter().flatten().any(|relation| {
                let ends = [
                    Some(&relation.entry.id),
                    resolved(&relation.server),
                    resolved(&relation.user),
                ];
                ends.contains(&Some(id))
                    && (selected.is_some_and(|selected| ends.contains(&Some(selected)))
                        || self
                            .picked
                            .iter()
                            .flatten()
                            .any(|picked| ends.contains(&Some(*picked))))
            })
    }

    fn edges(&self, frame: &mut Frame, [servers, contexts, users]: [Window; 3]) {
        let Some(relationships) = &self.graph.contexts else {
            return;
        };
        let visible = relationships
            .iter()
            .enumerate()
            .skip(contexts.offset)
            .take(usize::from(contexts.rows.height));
        for emphasized in [false, true] {
            for (index, relation) in visible.clone() {
                let active = self.highlighted(&relation.entry.id);
                if active != emphasized {
                    continue;
                }
                let Some(center) = contexts.visible(index) else {
                    continue;
                };
                for (other, reference, left) in [
                    (servers, &relation.server, true),
                    (users, &relation.user, false),
                ] {
                    let (start, end) = if left {
                        (other.rows.right(), contexts.rows.left())
                    } else {
                        (contexts.rows.right(), other.rows.left())
                    };
                    if let Some(target) = resolved(reference) {
                        if let Some(y) = other.visible(target.index) {
                            let (from, to) = if left { (y, center) } else { (center, y) };
                            edge(
                                frame,
                                start,
                                end,
                                from,
                                to,
                                if active { ACCENT } else { BORDER },
                            );
                        } else {
                            line(
                                frame,
                                Rect::new(start, center, end.saturating_sub(start), 1),
                                " ⋯ ",
                                MUTED,
                            );
                        }
                    } else {
                        let glyphs = if left { "! ╌╌" } else { "╌╌ !" };
                        line(
                            frame,
                            Rect::new(start, center, end.saturating_sub(start), 1),
                            glyphs,
                            ERROR,
                        );
                    }
                }
            }
        }
    }

    fn facts(&self, frame: &mut Frame, area: Rect) {
        let Some(entry) = self.selected else { return };
        let relationships = self.graph.contexts.as_deref().unwrap_or_default();
        if let Some(relation) = relationships.iter().find(|item| item.entry.id == entry.id) {
            self.reference(
                frame,
                row(area, 0),
                self.texts.label("tab-servers"),
                &relation.server,
            );
            self.reference(
                frame,
                row(area, 1),
                self.texts.label("tab-users"),
                &relation.user,
            );
            let namespace = relation.namespace.as_deref().map_or_else(
                || self.texts.label("context-namespace-unset").into(),
                literal,
            );
            let title = Control::Namespace.title(self.texts);
            line(frame, row(area, 2), format!("{title} · {namespace}"), MUTED);
        } else {
            let uses: Vec<_> = relationships
                .iter()
                .filter(|item| {
                    [resolved(&item.server), resolved(&item.user)].contains(&Some(&entry.id))
                })
                .map(|item| link_name(self.texts, &item.entry))
                .collect();
            let text = if uses.is_empty() {
                self.texts.label("linker-empty").into()
            } else {
                format!(
                    "{} · {}",
                    self.texts.label("tab-contexts"),
                    uses.join(" · ")
                )
            };
            paragraph(frame, area, &text, MUTED, area.height);
        }
    }

    fn reference(&self, frame: &mut Frame, area: Rect, heading: &str, value: &ContextReferenceDto) {
        let (text, unresolved) = reference_text(self.texts, value);
        line(
            frame,
            area,
            format!("{heading} · {text}"),
            if unresolved {
                if value.state == ContextReferenceStateDto::Ambiguous {
                    WARNING
                } else {
                    ERROR
                }
            } else {
                NORMAL
            },
        );
    }
}

fn link_name(texts: Texts, entry: &EntrySummaryDto) -> String {
    let key = match entry.name_state {
        NameStateDto::Present | NameStateDto::Missing => "entry-name-missing",
        NameStateDto::InvalidType => "entry-name-invalid",
        NameStateDto::InvalidEntry => "entry-invalid",
    };
    entry
        .name
        .as_deref()
        .map_or_else(|| texts.label(key).into(), literal)
}

fn edge(frame: &mut Frame, start: u16, end: u16, from: u16, to: u16, style: Style) {
    let bend = start + (end - start) / 2;
    if from == to {
        line(
            frame,
            Rect::new(start, from, end - start, 1),
            "─".repeat(usize::from(end - start)),
            style,
        );
        return;
    }
    let (begin, finish) = if from < to {
        ("┐", "└")
    } else {
        ("┘", "┌")
    };
    line(
        frame,
        Rect::new(start, from, bend - start + 1, 1),
        format!("{}{begin}", "─".repeat(usize::from(bend - start))),
        style,
    );
    for y in from.min(to) + 1..from.max(to) {
        line(frame, Rect::new(bend, y, 1, 1), "│", style);
    }
    line(
        frame,
        Rect::new(bend, to, end - bend, 1),
        format!("{finish}{}", "─".repeat(usize::from(end - bend - 1))),
        style,
    );
}
