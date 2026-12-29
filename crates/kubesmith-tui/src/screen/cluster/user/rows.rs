//! Original positions follow their rows through insertion, removal and moves.

use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::screen) struct Index {
    pub field: Field,
    pub parent: Option<usize>,
    pub row: usize,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::screen) enum Cell {
    Name,
    Value,
}

pub(super) struct Table {
    pub field: Field,
    pub items: Vec<Row>,
    pub changed: bool,
    pub invalid: bool,
}

pub(super) struct Row {
    pub original: Option<u32>,
    pub name: Slot,
    pub value: Slot,
    pub mode: Mode,
    pub mode_changed: bool,
    pub prefix: String,
    pub jwt: bool,
    pub extra: Option<Table>,
}

masked_debug!(Table, Row);

impl Row {
    fn new(index: usize, name: Value, value: Value) -> Self {
        Self {
            original: Some(index as u32),
            name: Slot::new(name),
            value: Slot::new(value),
            mode: Mode::Automatic,
            mode_changed: false,
            prefix: String::new(),
            jwt: false,
            extra: None,
        }
    }

    fn mode_change(&self) -> ClusterChange<Mode> {
        if self.mode_changed || self.original.is_none() {
            Set { value: self.mode }
        } else {
            Keep {}
        }
    }
    pub fn slot(&self, cell: Cell) -> &Slot {
        match cell {
            Cell::Name => &self.name,
            Cell::Value => &self.value,
        }
    }
    pub fn slot_mut(&mut self, cell: Cell) -> &mut Slot {
        match cell {
            Cell::Name => &mut self.name,
            Cell::Value => &mut self.value,
        }
    }
    fn group(&self) -> UserGroupEditDto {
        UserGroupEditDto {
            original: self.original,
            value: self.value.change(false),
        }
    }
}

fn table<T>(
    field: Field,
    source: Option<&ClusterValue<Vec<T>>>,
    map: impl Fn(usize, &T) -> Row,
) -> Table {
    let values = match source {
        Some(Present { value }) => value.as_slice(),
        _ => &[],
    };
    Table {
        field,
        items: values.iter().enumerate().map(|(i, v)| map(i, v)).collect(),
        changed: false,
        invalid: matches!(source, Some(Invalid | Protected)),
    }
}
fn args(i: usize, a: &UserArgumentDto) -> Row {
    let mut row = Row::new(i, Absent, a.value.clone());
    row.mode = a.mode;
    if let Present { value } = &a.prefix {
        row.prefix = value.clone();
    }
    row
}
fn env(i: usize, e: &UserEnvironmentDto) -> Row {
    let mut row = Row::new(i, e.name.clone(), e.value.clone());
    row.mode = e.mode;
    row
}
pub(super) fn exec_tables(
    arguments: &[UserArgumentDto],
    environment: &[UserEnvironmentDto],
) -> [Table; 2] {
    [
        Table {
            field: ExecArguments,
            items: arguments
                .iter()
                .enumerate()
                .map(|(i, a)| args(i, a))
                .collect(),
            changed: false,
            invalid: false,
        },
        Table {
            field: ExecEnvironment,
            items: environment
                .iter()
                .enumerate()
                .map(|(i, e)| env(i, e))
                .collect(),
            changed: false,
            invalid: false,
        },
    ]
}
pub(super) fn tables(d: Option<&UserDetailDto>) -> Vec<Table> {
    let group = |i, value: &Value| Row::new(i, Absent, value.clone());
    vec![
        table(ExecArguments, d.map(|d| &d.arguments), args),
        table(ExecEnvironment, d.map(|d| &d.environment), env),
        table(ProviderConfig, d.map(|d| &d.provider_config), |i, p| {
            let mut row = Row::new(i, p.name.clone(), p.value.clone());
            row.jwt = p.jwt;
            row
        }),
        table(ImpersonateGroups, d.map(|d| &d.groups), group),
        table(ImpersonateExtra, d.map(|d| &d.user_extra), |i, e| {
            let mut row = Row::new(i, e.name.clone(), Absent);
            row.extra = Some(table(ImpersonateExtra, Some(&e.values), group));
            row
        }),
    ]
}
impl Table {
    pub fn modified(&self) -> bool {
        self.changed
            || self.items.iter().any(|r| {
                r.name.input.changed
                    || r.value.input.changed
                    || r.mode_changed
                    || r.name.input.overflow
                    || r.value.input.overflow
                    || r.extra.as_ref().is_some_and(Table::modified)
            })
    }
    pub fn exec(&self) -> bool {
        matches!(self.field, ExecArguments | ExecEnvironment)
    }
    fn rows<T>(&self, map: impl Fn(&Row) -> T) -> ClusterChange<Vec<T>> {
        if !self.modified() {
            Keep {}
        } else if self.items.is_empty() {
            Remove {}
        } else {
            Set {
                value: self.items.iter().map(map).collect(),
            }
        }
    }
    pub fn append_to(&self, draft: &mut UserDraftDto) -> Result<(), Control> {
        if !self.modified() {
            return Ok(());
        }
        for (i, r) in self.items.iter().enumerate() {
            let index = Index {
                field: self.field,
                row: i,
                parent: None,
            };
            if r.name.input.overflow {
                return Err(Control::Cell(index, Cell::Name));
            }
            if r.value.input.overflow {
                return Err(Control::Cell(index, Cell::Value));
            }
            if let Some(extra) = &r.extra
                && let Some(row) = extra.items.iter().position(|v| v.value.input.overflow)
            {
                return Err(Control::Cell(
                    Index {
                        parent: Some(i),
                        row,
                        ..index
                    },
                    Cell::Value,
                ));
            }
        }
        match self.field {
            ExecArguments => {
                draft.arguments = self.rows(|r| UserArgumentEditDto {
                    original: r.original,
                    value: r.value.change(false),
                    mode: r.mode_change(),
                })
            }
            ExecEnvironment => {
                draft.environment = self.rows(|r| UserEnvironmentEditDto {
                    original: r.original,
                    name: r.name.change(false),
                    value: r.value.change(false),
                    mode: r.mode_change(),
                })
            }
            ProviderConfig => {
                draft.provider_config = self.rows(|r| UserProviderEditDto {
                    original: r.original,
                    name: r.name.change(false),
                    value: r.value.change(false),
                })
            }
            ImpersonateGroups => draft.groups = self.rows(Row::group),
            ImpersonateExtra => {
                draft.user_extra = self.rows(|r| UserExtraEditDto {
                    original: r.original,
                    name: r.name.change(false),
                    values: r
                        .extra
                        .as_ref()
                        .map_or(Keep {}, |extra| extra.rows(Row::group)),
                })
            }
            _ => {}
        }
        Ok(())
    }
    pub fn add(&mut self, parent: Option<usize>) -> Control {
        let field = self.field;
        let mut row = Row::new(0, Absent, Absent);
        row.original = None;
        let name = matches!(field, ProviderConfig | ExecEnvironment)
            || field == ImpersonateExtra && parent.is_none();
        if field == ImpersonateExtra && parent.is_none() {
            let mut values = Table {
                field,
                items: vec![],
                changed: false,
                invalid: false,
            };
            values.add(Some(self.items.len()));
            row.extra = Some(values);
        }
        let index = Index {
            field,
            parent,
            row: self.items.len(),
        };
        self.items.push(row);
        self.changed = true;
        Control::Cell(index, if name { Cell::Name } else { Cell::Value })
    }
}

impl UserForm {
    pub(super) fn table(&self, field: Field, parent: Option<usize>) -> Option<&Table> {
        let table = self.tables.iter().find(|t| t.field == field)?;
        match parent {
            Some(p) => table.items.get(p)?.extra.as_ref(),
            None => Some(table),
        }
    }
    pub(super) fn table_mut(&mut self, field: Field, parent: Option<usize>) -> Option<&mut Table> {
        let table = self.tables.iter_mut().find(|t| t.field == field)?;
        match parent {
            Some(p) => table.items.get_mut(p)?.extra.as_mut(),
            None => Some(table),
        }
    }
    pub(super) fn row(&self, i: Index) -> Option<&Row> {
        self.table(i.field, i.parent)?.items.get(i.row)
    }
    pub(super) fn row_mut(&mut self, i: Index) -> Option<&mut Row> {
        self.table_mut(i.field, i.parent)?.items.get_mut(i.row)
    }

    pub(super) fn masked(&self, i: Index, patterns: &Patterns, preview: bool) -> Option<String> {
        let row = self.row(i)?;
        let value = &row.value;
        let stored = matches!(value.original, Protected) && !value.input.changed;
        let mask = || Some(MASK.to_owned());
        if stored {
            return Some(format!("{}{MASK}", row.prefix));
        }
        if row.mode == Mode::Secret
            || i.field == ProviderConfig
            || (self.preset.is_some() && matches!(value.original, Protected))
            || (matches!(value.original, Protected)
                && row.mode == Mode::Automatic
                && i.field == ExecArguments)
        {
            return mask();
        }
        if i.field == ExecEnvironment
            && (preview
                || row.mode == Mode::Automatic
                    && patterns.environment.is_secret(&row.name.input.value))
        {
            return mask();
        }
        if i.field != ExecArguments {
            return None;
        }
        let Some(patterns) = &patterns.arguments else {
            return mask();
        };
        let previous = i
            .row
            .checked_sub(1)
            .and_then(|row| self.row(Index { row, ..i }));
        let arg = &value.input.value;
        let before = previous.map_or("", |r| r.value.input.value.as_str());
        if let Some(previous) = previous
            && matches!(previous.value.original, Protected)
            && !previous.value.input.changed
            && previous.prefix.is_empty()
            && !arg.starts_with('-')
        {
            // The owner classified this value with its original predecessor.
            // A hidden argument can be a flag that protects a new neighbor.
            let classified = matches!(value.original, Present { .. })
                && !value.input.changed
                && row.original.is_some_and(|index| index as usize == i.row)
                && previous
                    .original
                    .is_some_and(|index| index as usize == i.row - 1);
            if !classified {
                return mask();
            }
        }
        let parts = secrets::secret_args(&[before, arg], patterns);
        let part = parts.iter().find(|part| part.index == 1)?;
        match &part.part {
            SecretPart::Whole => mask(),
            SecretPart::Range(range) => Some(format!("{}{MASK}", &arg[..range.start])),
        }
    }

    pub fn preview(&self, patterns: &Patterns) -> String {
        let quote = |s: &str| format!("'{}'", text::literal(s).replace("'", "''"));
        let mut lines = vec!["exec:".to_owned()];
        for (field, key) in [
            (ExecCommand, "command"),
            (ExecApiVersion, "apiVersion"),
            (ExecInteractiveMode, "interactiveMode"),
            (ExecInstallHint, "installHint"),
        ] {
            if let Some(s) = self.slot(field).filter(|s| s.assigned()) {
                let visible = if matches!(s.original, Protected) && !s.input.changed {
                    MASK
                } else {
                    &s.input.value
                };
                lines.push(format!("  {key}: {}", quote(visible)));
            }
        }
        if let Some(info) = self.info_value() {
            lines.push(format!("  provideClusterInfo: {info}"));
        }
        for (field, key) in [(ExecArguments, "args"), (ExecEnvironment, "env")] {
            let Some(t) = self.table(field, None).filter(|t| !t.items.is_empty()) else {
                continue;
            };
            lines.push(format!("  {key}:"));
            for (row, r) in t.items.iter().enumerate() {
                let i = Index {
                    field,
                    parent: None,
                    row,
                };
                if field == ExecEnvironment {
                    lines.push(format!("    - name: {}", quote(&r.name.input.value)));
                    lines.push(format!("      value: \"{MASK}\""));
                } else {
                    let mask = self.masked(i, patterns, true);
                    lines.push(format!(
                        "    - {}",
                        quote(mask.as_deref().unwrap_or(&r.value.input.value))
                    ));
                }
            }
        }
        lines.join("\n")
    }
}
