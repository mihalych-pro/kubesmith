//! Selection and exit state for the accepted workspace publication.

mod read;

use std::sync::Arc;

use kubesmith_app::workspace::{
    DocumentSummary, EntryCollection, EntryId, FileRow, RowId, WorkspaceProjection,
    WorkspaceSnapshot,
};
use kubesmith_core::model::EntryKind;

use read::Reads;

#[cfg(test)]
pub(crate) mod tests;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExitState {
    #[default]
    Running,
    Exiting,
}

#[derive(Default)]
pub struct Shell {
    snapshot: Option<Arc<WorkspaceSnapshot>>,
    row: Option<RowId>,
    pub intent: u64,
    entry: Option<EntryId>,
    initialized_selection: bool,
    backups_expanded: bool,
    exit: ExitState,
    reads: Reads,
}

impl Shell {
    pub fn snapshot(&self) -> Option<&WorkspaceSnapshot> {
        self.snapshot.as_deref()
    }

    pub fn stale(&self) -> bool {
        self.reads.stale
    }

    pub fn rows(&self) -> impl Iterator<Item = &FileRow> {
        self.snapshot()
            .into_iter()
            .flat_map(|snapshot| &snapshot.projection.rows)
            .filter(|row| self.backups_expanded || !row.is_backup)
    }

    pub fn backups_expanded(&self) -> bool {
        self.backups_expanded
    }

    pub fn set_backups_expanded(&mut self, expanded: bool) {
        self.backups_expanded = expanded;
    }

    pub fn selected_row(&self) -> Option<RowId> {
        self.row
    }

    pub fn selected_entry(&self) -> Option<EntryId> {
        self.entry
    }

    pub fn clear_entry(&mut self) {
        self.entry = None;
    }

    pub fn selected_document(&self) -> Option<&DocumentSummary> {
        let RowId::Document(id) = self.row? else {
            return None;
        };
        self.snapshot()?.projection.document(id)
    }

    pub fn entries(&self, kind: EntryKind) -> Option<&EntryCollection> {
        let entries = &self.selected_document()?.entries;
        Some(match kind {
            EntryKind::Cluster => &entries.clusters,
            EntryKind::User => &entries.users,
            EntryKind::Context => &entries.contexts,
        })
    }

    pub fn select_entry(&mut self, id: EntryId) -> bool {
        if self.has_entry(id) {
            self.entry = Some(id);
            true
        } else {
            false
        }
    }

    pub fn select_row(&mut self, id: RowId) -> bool {
        if !self.rows().any(|row| row.id == id) {
            return false;
        }
        self.intent = self.intent.wrapping_add(1);
        self.select_result(id);
        true
    }

    pub fn select_result(&mut self, id: RowId) {
        self.set_row(Some(id));
        self.initialized_selection = true;
    }

    pub fn initialize_selection(&mut self) -> bool {
        if self.initialized_selection {
            return false;
        }
        let first = self.rows().next().map(|row| row.id);
        if let Some(id) = first {
            self.select_result(id);
            true
        } else {
            false
        }
    }

    pub fn exit_state(&self) -> ExitState {
        self.exit
    }

    pub(super) fn stop(&mut self) {
        self.exit = ExitState::Exiting;
        self.reads.invalidate();
    }

    fn set_row(&mut self, row: Option<RowId>) {
        if self.row != row {
            self.row = row;
            self.entry = None;
        }
    }

    fn has_entry(&self, id: EntryId) -> bool {
        matches!(
            self.entries(id.kind),
            Some(EntryCollection::Available { rows })
                if rows.get(id.index).is_some_and(|row| row.id == id)
        )
    }

    fn install(&mut self, next: Arc<WorkspaceSnapshot>) {
        if let Some(previous) = &self.snapshot {
            if previous.workspace_id() == next.workspace_id() {
                let row = self.row.and_then(|selected| {
                    next.projection.resolve_row(selected).or_else(|| {
                        neighbor(
                            selected,
                            &previous.projection,
                            &next.projection,
                            self.backups_expanded,
                        )
                    })
                });
                self.set_row(row);
            } else {
                self.set_row(None);
                self.initialized_selection = false;
                self.intent = self.intent.wrapping_add(1);
            }
        }
        self.snapshot = Some(next);
        if self.entry.is_some_and(|id| !self.has_entry(id)) {
            self.entry = None;
        }
    }
}

fn neighbor(
    selected: RowId,
    previous: &WorkspaceProjection,
    next: &WorkspaceProjection,
    backups_expanded: bool,
) -> Option<RowId> {
    let index = previous.rows.iter().position(|row| row.id == selected)?;
    previous.rows[index + 1..]
        .iter()
        .chain(previous.rows[..index].iter().rev())
        .filter_map(|row| next.resolve_row(row.id))
        .find(|id| {
            next.rows
                .iter()
                .any(|row| row.id == *id && (backups_expanded || !row.is_backup))
        })
}
