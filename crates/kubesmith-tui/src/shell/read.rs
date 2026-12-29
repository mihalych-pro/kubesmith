//! Synchronous reads of the cache and acceptance of whole publications.

use std::collections::HashSet;
use std::sync::Arc;

use kubesmith_app::workspace::{
    Cursor, WorkspaceCache, WorkspaceChanges, WorkspaceId, WorkspaceSnapshot,
};

use super::{ExitState, Shell};

#[derive(Default)]
pub(super) struct Reads {
    generation: u64,
    pending: Option<ReadRequest>,
    minimum: Option<Position>,
    superseded: HashSet<WorkspaceId>,
    pub(super) stale: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Position {
    workspace: WorkspaceId,
    cursor: Cursor,
}

impl From<&WorkspaceSnapshot> for Position {
    fn from(snapshot: &WorkspaceSnapshot) -> Self {
        Self {
            workspace: snapshot.workspace_id(),
            cursor: snapshot.cursor,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Read {
    Changes(Position),
    Snapshot,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ReadRequest {
    generation: u64,
    read: Read,
}

#[derive(Debug)]
struct ReadFailed;

impl Reads {
    fn start(&mut self, read: Read) -> Option<ReadRequest> {
        self.generation = self.generation.checked_add(1)?;
        let request = ReadRequest {
            generation: self.generation,
            read,
        };
        self.pending = Some(request);
        Some(request)
    }

    pub(super) fn invalidate(&mut self) {
        self.pending = None;
    }

    fn finish(&mut self, request: ReadRequest) -> bool {
        if self.pending != Some(request) {
            return false;
        }
        self.invalidate();
        true
    }
}

impl Shell {
    /// Read the journal and fetch a full snapshot when the publication changes.
    pub fn poll(&mut self, cache: &WorkspaceCache) -> bool {
        let Some(request) = self.begin_poll() else {
            return false;
        };
        let request = match request.read {
            Read::Snapshot => request,
            Read::Changes(position) => {
                let changes = cache.changes(position.workspace, position.cursor);
                let Some(replacement) = self.finish_changes(request, Ok(changes)) else {
                    return false;
                };
                replacement
            }
        };
        self.finish_snapshot(request, Ok(cache.snapshot()))
    }

    /// Replace the snapshot after an explicit retry.
    pub fn retry(&mut self, cache: &WorkspaceCache) -> bool {
        let Some(request) = self.begin_retry() else {
            return false;
        };
        self.finish_snapshot(request, Ok(cache.snapshot()))
    }

    fn position(&self) -> Option<Position> {
        self.snapshot().map(Position::from)
    }

    fn begin_poll(&mut self) -> Option<ReadRequest> {
        if self.exit_state() == ExitState::Exiting
            || self.reads.stale
            || self.reads.pending.is_some()
        {
            return None;
        }
        let read = if self.reads.minimum.is_some() {
            Read::Snapshot
        } else {
            self.position().map_or(Read::Snapshot, Read::Changes)
        };
        self.reads.start(read)
    }

    fn begin_retry(&mut self) -> Option<ReadRequest> {
        if self.exit_state() == ExitState::Exiting {
            return None;
        }
        self.reads.start(Read::Snapshot)
    }

    fn finish_changes(
        &mut self,
        request: ReadRequest,
        result: Result<WorkspaceChanges, ReadFailed>,
    ) -> Option<ReadRequest> {
        let Read::Changes(since) = request.read else {
            return None;
        };
        if !self.reads.finish(request) {
            return None;
        }
        let Ok(changes) = result else {
            self.reads.stale = true;
            return None;
        };
        if self.reads.superseded.contains(&changes.workspace_id) {
            return None;
        }
        let position = Position {
            workspace: changes.workspace_id,
            cursor: changes.cursor,
        };
        if !changes.resync_required
            && position.workspace == since.workspace
            && (position.cursor < since.cursor
                || (position.cursor == since.cursor && changes.batches.is_empty()))
        {
            return None;
        }
        self.reads.minimum = Some(position);
        self.reads.start(Read::Snapshot)
    }

    fn finish_snapshot(
        &mut self,
        request: ReadRequest,
        result: Result<Arc<WorkspaceSnapshot>, ReadFailed>,
    ) -> bool {
        if request.read != Read::Snapshot {
            return false;
        }
        if !self.reads.finish(request) {
            return false;
        }
        let Ok(snapshot) = result else {
            self.reads.stale = true;
            return true;
        };

        let next = Position::from(snapshot.as_ref());
        let current = self.position();
        let minimum = self.reads.minimum;
        if self.reads.superseded.contains(&next.workspace)
            || current
                .is_some_and(|old| old.workspace == next.workspace && old.cursor > next.cursor)
            || minimum.is_some_and(|position| {
                if position.workspace == next.workspace {
                    position.cursor > next.cursor
                } else {
                    current.is_some_and(|old| old.workspace == next.workspace)
                }
            })
        {
            return false;
        }

        self.reads.minimum = None;
        let was_stale = std::mem::take(&mut self.reads.stale);
        if current == Some(next) {
            return was_stale;
        }
        for previous in [current, minimum].into_iter().flatten() {
            if previous.workspace != next.workspace {
                self.reads.superseded.insert(previous.workspace);
            }
        }
        self.install(snapshot);
        true
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
impl Shell {
    pub(crate) fn accept_test_snapshot(&mut self, snapshot: Arc<WorkspaceSnapshot>) {
        let request = self.begin_retry().unwrap();
        assert!(self.finish_snapshot(request, Ok(snapshot)));
    }

    pub(crate) fn fail_test_read(&mut self) {
        let request = self.begin_poll().unwrap();
        match request.read {
            Read::Snapshot => assert!(self.finish_snapshot(request, Err(ReadFailed))),
            Read::Changes(_) => assert!(self.finish_changes(request, Err(ReadFailed)).is_none()),
        }
        assert!(self.stale());
    }
}
