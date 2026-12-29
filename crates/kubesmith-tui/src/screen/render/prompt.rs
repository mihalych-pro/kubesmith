use super::*;
use crate::screen::actions::Field;

impl Screen {
    pub(super) fn draw_prompt(&mut self, frame: &mut Frame, area: Rect) {
        let Some(p) = &mut self.actions.prompt else {
            return;
        };
        let t = self.texts;
        let width = area.width.min(84).saturating_sub(4);
        let mut lines: Vec<(String, Option<usize>, Style)> = Vec::new();
        for detail in &p.details {
            for text in wrap(detail, width) {
                let style = if text.starts_with('⚠') {
                    WARNING
                } else {
                    NORMAL
                };
                lines.push((text, None, style));
            }
        }
        if !lines.is_empty() {
            lines.push((String::new(), None, MUTED));
        }
        let start = lines.len();
        for (i, f) in p.fields.iter().enumerate() {
            let value = if f.overflow {
                t.label("reason-too-large").to_owned()
            } else if f.private() {
                t.count("file-review-bytes", Some(f.value.len()))
            } else {
                input(f, width, p.focus == i, t.label(f.key))
            };
            lines.push((value, Some(i), if f.overflow { ERROR } else { NORMAL }));
        }
        for (i, (key, _)) in p.buttons.iter().enumerate() {
            let index = i + p.fields.len();
            let marker = if key.starts_with("file-storage-") {
                if index == p.focus { "(●)" } else { "( )" }
            } else if index == p.focus {
                "›"
            } else {
                " "
            };
            let label = t.label(key);
            lines.push((format!("{marker} {label}"), Some(index), NORMAL));
        }
        let window = overlay(area, 84, (lines.len() + 6).min(32) as u16);
        frame.render_widget(Clear, window);
        frame.buffer_mut().set_style(window, POPUP);
        let inside = panel(frame, window, &p.title, true);
        self.targets = Targets {
            prompt: inside,
            ..Targets::default()
        };
        if inside.is_empty() {
            return;
        }
        let help = if p.focused() == "file-action-add-path" && p.path_limit_reached() {
            let key = "file-error-batch-limit";
            let mut rows = vec![(t.label(key).to_owned(), ERROR)];
            rows.extend(
                wrap(t.help(key), width)
                    .into_iter()
                    .map(|text| (text, NORMAL)),
            );
            rows
        } else {
            vec![(t.help(p.focused()).to_owned(), MUTED)]
        };
        let footer_height = help.len() as u16 + 1;
        let (body, footer) = split_rows(inside, inside.height.saturating_sub(footer_height).max(1));
        p.page = usize::from(body.height);
        p.max_scroll = lines.len().saturating_sub(p.page);
        if p.reveal {
            let target = start + p.focus;
            p.scroll = p
                .scroll
                .min(target)
                .max((target + 1).saturating_sub(p.page));
            p.reveal = false;
        }
        p.scroll = p.scroll.min(p.max_scroll);
        p.hidden = !(p.scroll..p.scroll + p.page).contains(&(start + p.focus));
        for (y, (text, control, style)) in lines.into_iter().skip(p.scroll).take(p.page).enumerate()
        {
            let hit = row(body, y as u16);
            let active = control == Some(p.focus);
            let style = if active { selection(true, true) } else { style };
            if let Some(i) = control {
                frame.buffer_mut().set_style(hit, style);
                self.targets.hits.push((hit, Target::Control(i)));
            }
            line(frame, split_columns(hit, 1).1, text, style);
        }
        let action = if p.fields.get(p.focus).is_some_and(Field::private) {
            "Ctrl+D"
        } else {
            "Enter"
        };
        let arrows = if p.max_scroll > 0 { "PgUp/PgDn  " } else { "" };
        let hints = format!(
            " {arrows}Tab ↕  {action} {}  Esc {}  F1 {}",
            t.native("shortcut-confirm"),
            t.native("shortcut-cancel"),
            t.native("shortcut-help")
        );
        for (i, (text, style)) in help.into_iter().enumerate() {
            line(frame, row(footer, i as u16), format!(" {text}"), style);
        }
        line(frame, row(footer, footer_height - 1), hints, ACCENT);
    }
}

fn input(field: &Field, width: u16, active: bool, label: &str) -> String {
    let value = &field.value;
    if !active {
        return format!("{label}  {}", literal(value));
    }
    let available = usize::from(width).saturating_sub(Span::raw(label).width() + 4);
    format!("{label}  {}", cursor_text(field, available))
}

pub(super) fn cursor_text(field: &Field, remaining: usize) -> String {
    let value = &field.value;
    let mut before = literal(&value[..field.cursor]);
    let mut width = 0;
    for (i, c) in before.char_indices().rev() {
        width += Span::raw(c.to_string()).width();
        if width > remaining {
            before = before[i + c.len_utf8()..].to_string();
            break;
        }
    }
    format!("{before}▏{}", literal(&value[field.cursor..]))
}
