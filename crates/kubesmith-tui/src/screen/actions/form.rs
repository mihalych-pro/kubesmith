//! Input values stay in the prompt. Only byte counts leave the private field.

use super::*;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

pub(in crate::screen) struct Field {
    pub key: &'static str,
    pub value: String,
    pub cursor: usize,
    pub changed: bool,
    pub overflow: bool,
}

impl Field {
    pub fn new(key: &'static str, value: String) -> Self {
        Self {
            key,
            cursor: value.len(),
            value,
            changed: false,
            overflow: false,
        }
    }

    pub fn private(&self) -> bool {
        self.key == "file-review-yaml"
    }

    pub(in crate::screen) fn insert(&mut self, text: &str, limit: u64) {
        if self.overflow || (!self.private() && text.chars().any(char::is_control)) {
            return;
        }
        if self.value.len().saturating_add(text.len()) as u64 > limit {
            self.value = String::new();
            self.cursor = 0;
            self.overflow = true;
            return;
        }
        self.value.insert_str(self.cursor, text);
        self.cursor += text.len();
        self.changed = true;
    }

    pub(in crate::screen) fn edit(&mut self, key: KeyEvent, limit: u64) -> bool {
        if key.modifiers == KeyModifiers::CONTROL && key.code == KeyCode::Char('u') {
            self.value.clear();
            self.overflow = false;
            self.cursor = 0;
            self.changed = true;
            return true;
        }
        let previous = || {
            self.value[..self.cursor]
                .char_indices()
                .next_back()
                .map_or(0, |(i, _)| i)
        };
        let next = || {
            self.cursor
                + self.value[self.cursor..]
                    .chars()
                    .next()
                    .map_or(0, char::len_utf8)
        };
        match key.code {
            KeyCode::Char(c)
                if !c.is_control()
                    && matches!(key.modifiers, KeyModifiers::NONE | KeyModifiers::SHIFT) =>
            {
                self.insert(c.encode_utf8(&mut [0; 4]), limit)
            }
            KeyCode::Enter if self.private() => self.insert("\n", limit),
            KeyCode::Left => self.cursor = previous(),
            KeyCode::Right => self.cursor = next(),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = self.value.len(),
            KeyCode::Backspace => {
                let position = previous();
                self.value.drain(position..self.cursor);
                self.cursor = position;
                self.changed = true;
            }
            KeyCode::Delete => {
                self.value.drain(self.cursor..next());
                self.changed = true;
            }
            _ => return false,
        }
        true
    }
}

pub(in crate::screen) struct Prompt {
    pub title: String,
    pub details: Vec<String>,
    pub fields: Vec<Field>,
    pub buttons: Vec<(&'static str, Press)>,
    pub focus: usize,
    pub scroll: usize,
    pub max_scroll: usize,
    pub page: usize,
    pub reveal: bool,
    pub hidden: bool,
}

pub(in crate::screen) enum Press {
    Dismiss,
    Cancel,
    Open,
    AddPath,
    RemovePath,
    Folder,
    Paste,
    New,
    Save(FileSubjectDto),
    Destination {
        subject: FileSubjectDto,
        export: bool,
        previous: Option<String>,
    },
    Command(FileCommand),
    Plan,
    Copy(String),
}

impl Prompt {
    pub fn new(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            details: vec![],
            fields: vec![],
            buttons: vec![],
            focus: 0,
            scroll: 0,
            max_scroll: 0,
            page: 1,
            reveal: false,
            hidden: false,
        }
    }

    pub fn field(&mut self, key: &'static str, value: String) {
        self.fields.push(Field::new(key, value));
    }
    pub fn button(&mut self, key: &'static str, press: Press) {
        self.buttons.push((key, press));
    }
    pub fn cancel(&mut self) {
        self.button("file-action-cancel", Press::Cancel);
    }
    pub fn path_limit_reached(&self) -> bool {
        self.fields.len() >= 32
    }
    pub fn focused(&self) -> &'static str {
        self.fields.get(self.focus).map_or_else(
            || {
                self.buttons
                    .get(self.focus.saturating_sub(self.fields.len()))
                    .map_or("file-action-menu", |b| b.0)
            },
            |field| field.key,
        )
    }
    pub fn shift(&mut self, down: bool, amount: usize) {
        self.scroll = if down {
            self.scroll.saturating_add(amount).min(self.max_scroll)
        } else {
            self.scroll.saturating_sub(amount)
        };
        self.reveal = false;
    }

    fn navigate(&mut self, forward: bool) {
        let count = self.buttons.len() + self.fields.len();
        self.focus = if forward {
            (self.focus + 1) % count
        } else {
            (self.focus + count - 1) % count
        };
        self.reveal = true;
    }
}

impl Actions {
    pub fn entering(&self) -> bool {
        self.prompt
            .as_ref()
            .is_some_and(|p| p.focus < p.fields.len())
    }

    pub fn paste(&mut self, text: &str) -> bool {
        if let Some(p) = &mut self.prompt
            && let Some(field) = p.fields.get_mut(p.focus)
        {
            field.insert(text, self.limit);
            p.reveal = true;
            return true;
        }
        false
    }

    pub fn key(&mut self, key: KeyEvent, shell: &Shell) -> bool {
        let Some(p) = &mut self.prompt else {
            return false;
        };
        let private = p.fields.get(p.focus).is_some_and(Field::private);
        if key.code == KeyCode::Esc {
            let press = p.buttons.iter().position(|b| b.0 == "file-action-cancel");
            if let Some(index) = press {
                let control = p.fields.len() + index;
                self.activate(control, shell);
            } else {
                self.prompt = self.underneath.take();
            }
            return true;
        }
        if key.code == KeyCode::Char('d') && key.modifiers == KeyModifiers::CONTROL && private {
            let submit = p.fields.len();
            self.activate(submit, shell);
            return true;
        }
        if let Some(field) = p.fields.get_mut(p.focus)
            && field.edit(key, self.limit)
        {
            p.reveal = true;
            return true;
        }
        match key.code {
            KeyCode::Tab | KeyCode::BackTab => {
                p.navigate(key.code == KeyCode::Tab && key.modifiers != KeyModifiers::SHIFT)
            }
            KeyCode::Down | KeyCode::Right => p.navigate(true),
            KeyCode::Up | KeyCode::Left => p.navigate(false),
            KeyCode::Home => {
                p.focus = 0;
                p.scroll = 0;
                p.reveal = false;
            }
            KeyCode::End => {
                p.focus = p.buttons.len() + p.fields.len() - 1;
                p.reveal = true;
            }
            KeyCode::PageUp | KeyCode::PageDown => p.shift(
                key.code == KeyCode::PageDown,
                p.page.saturating_sub(1).max(1),
            ),
            KeyCode::Enter | KeyCode::Char(' ')
                if key.kind == crossterm::event::KeyEventKind::Press =>
            {
                if p.hidden {
                    p.reveal = true;
                    return true;
                }
                let target = p.focus.max(p.fields.len());
                if p.focus + 1 < p.fields.len() {
                    p.navigate(true);
                } else {
                    self.activate(target, shell);
                }
            }
            _ => return false,
        }
        true
    }

    pub fn activate(&mut self, index: usize, shell: &Shell) {
        let Some(mut p) = self.prompt.take() else {
            return;
        };
        let Some(i) = index.checked_sub(p.fields.len()) else {
            p.focus = index;
            p.reveal = true;
            self.prompt = Some(p);
            return;
        };
        if i >= p.buttons.len() {
            self.prompt = Some(p);
            return;
        }
        let key = p.buttons[i].0;
        if p.fields.iter().any(|f| f.overflow) && key != "file-action-cancel" {
            self.prompt = Some(p);
            return;
        }
        if matches!(p.buttons[i].1, Press::AddPath | Press::RemovePath) {
            let add = matches!(p.buttons[i].1, Press::AddPath);
            if add && p.path_limit_reached() {
                p.focus = index;
            } else {
                if add {
                    p.field("file-path", String::new());
                } else if p.fields.len() > 1 {
                    p.fields.pop();
                }
                p.focus = p.fields.len() - 1;
            }
            p.reveal = true;
            self.prompt = Some(p);
            return;
        }
        let (_, press) = p.buttons.remove(i);
        let result = match press {
            Press::Copy(plan) => self.finish_copies(plan, p.fields, shell),
            _ => self.press(press, p.fields.into_iter().map(|field| field.value), shell),
        };
        if let Err(error) = result {
            self.fail(error);
        }
    }
}
