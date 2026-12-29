use super::*;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(in crate::screen) enum Lane {
    Servers,
    Contexts,
    Users,
}

impl Lane {
    pub const ALL: [Self; 3] = [Self::Servers, Self::Contexts, Self::Users];

    pub fn index(self) -> usize {
        match self {
            Self::Servers => 0,
            Self::Contexts => 1,
            Self::Users => 2,
        }
    }

    pub fn tab(self) -> Tab {
        match self {
            Self::Servers => Tab::Servers,
            Self::Contexts => Tab::Contexts,
            Self::Users => Tab::Users,
        }
    }

    fn from_kind(kind: EntryKind) -> Self {
        match kind {
            EntryKind::Cluster => Self::Servers,
            EntryKind::Context => Self::Contexts,
            EntryKind::User => Self::Users,
        }
    }

    fn collection(self, graph: &ContextLinksDto) -> Option<&EntryCollectionDto> {
        match self {
            Self::Servers => Some(&graph.servers),
            Self::Users => Some(&graph.users),
            Self::Contexts => None,
        }
    }

    fn entries(self, graph: &ContextLinksDto) -> &[EntrySummaryDto] {
        match self.collection(graph) {
            Some(EntryCollectionDto::Available { rows }) => rows,
            _ => &[],
        }
    }

    pub fn len(self, graph: &ContextLinksDto) -> usize {
        if self == Self::Contexts {
            graph.contexts.as_ref().map_or(0, Vec::len)
        } else {
            self.entries(graph).len()
        }
    }

    pub fn entry(self, graph: &ContextLinksDto, index: usize) -> Option<&EntrySummaryDto> {
        if self == Self::Contexts {
            Some(&graph.contexts.as_ref()?.get(index)?.entry)
        } else {
            self.entries(graph).get(index)
        }
    }

    pub fn available(self, graph: &ContextLinksDto) -> bool {
        if self == Self::Contexts {
            graph.contexts.is_some()
        } else {
            matches!(
                self.collection(graph),
                Some(EntryCollectionDto::Available { .. })
            )
        }
    }
}

pub(in crate::screen) struct Graph {
    subject: Option<FileSubjectDto>,
    pending: Option<ContextPending<ContextLinksDto>>,
    result: Option<ContextLinksDto>,
    pub error: Option<String>,
    pub lane: Lane,
    pub positions: [usize; 3],
    pub pages: [usize; 3],
    pub pair: [Option<usize>; 2],
}

impl Default for Graph {
    fn default() -> Self {
        Self {
            subject: None,
            pending: None,
            result: None,
            error: None,
            lane: Lane::Contexts,
            positions: [0; 3],
            pages: [1; 3],
            pair: [None, None],
        }
    }
}

impl Graph {
    pub fn visible(&self, shell: &Shell) -> Option<&ContextLinksDto> {
        let graph = self.result.as_ref()?;
        (!shell.stale() && subject(shell).as_ref() == Some(&graph.subject)).then_some(graph)
    }

    pub fn pair(&self, shell: &Shell) -> Option<[EntryIdDto; 2]> {
        let graph = self.visible(shell)?;
        Some([
            Lane::Servers.entry(graph, self.pair[0]?)?.id.clone(),
            Lane::Users.entry(graph, self.pair[1]?)?.id.clone(),
        ])
    }

    pub fn waiting(&self) -> bool {
        self.pending.is_some()
    }

    pub fn focused(&self) -> usize {
        self.positions[self.lane.index()]
    }

    fn move_row(&mut self, shell: &Shell, key: KeyCode) -> Action {
        let Some(graph) = self.visible(shell) else {
            return Action::None;
        };
        let lane = self.lane.index();
        let prior = self.positions[lane];
        let Some(next) = list_index(key, Some(prior), self.lane.len(graph), self.pages[lane])
        else {
            return Action::None;
        };
        self.positions[lane] = next;
        redraw(prior != next)
    }

    fn select_pair(&mut self, shell: &Shell) {
        let Some(graph) = self.visible(shell) else {
            return;
        };
        if self.lane == Lane::Contexts {
            return;
        }
        let index = self.focused();
        let entries = self.lane.entries(graph);
        let Some(name) = entries
            .get(index)
            .and_then(|entry| entry.name.as_ref())
            .filter(|name| !name.is_empty())
        else {
            return;
        };
        if entries
            .iter()
            .filter(|entry| entry.name.as_ref() == Some(name))
            .take(2)
            .count()
            != 1
        {
            return;
        }
        self.pair[usize::from(self.lane == Lane::Users)] = Some(index);
    }
}

impl Screen {
    pub(crate) fn poll_links(&mut self, shell: &Shell) -> bool {
        let scope = if self.tab == Tab::Linker && !shell.stale() && self.actions.context().is_ok() {
            shell
                .selected_document()
                .filter(|doc| doc.syntax_error.is_none())
                .and_then(|_| subject(shell))
        } else {
            None
        };
        if scope != self.links.subject {
            self.links = Graph::default();
            self.links.subject = scope.clone();
            if let Some(subject) = scope
                && let Ok(files) = self.actions.context()
            {
                let context = ContextEditorContext::local(files);
                match context_links(&context, ContextSubjectArgs { subject }) {
                    Ok(pending) => self.links.pending = Some(pending),
                    Err(error) => self.links.error = Some(text::literal(error.message())),
                }
            }
            return true;
        }
        let Some(pending) = &mut self.links.pending else {
            return false;
        };
        match pending.poll() {
            Ok(None) => false,
            Ok(Some(graph)) => {
                if self.links.subject.as_ref() == Some(&graph.subject) {
                    self.links.result = Some(graph);
                }
                self.links.pending = None;
                true
            }
            Err(error) => {
                self.links.pending = None;
                self.links.error = Some(text::literal(error.message()));
                true
            }
        }
    }

    pub(in crate::screen) fn link_key(
        &mut self,
        key: KeyEvent,
        shell: &mut Shell,
    ) -> Option<Action> {
        if !key.modifiers.is_empty() {
            return None;
        }
        let lane = self.links.lane;
        let action = match key.code {
            KeyCode::Left | KeyCode::Right => {
                let delta = if key.code == KeyCode::Right { 1 } else { 2 };
                self.links.lane = Lane::ALL[(lane.index() + delta) % 3];
                Action::Redraw
            }
            KeyCode::Up
            | KeyCode::Down
            | KeyCode::Home
            | KeyCode::End
            | KeyCode::PageUp
            | KeyCode::PageDown => self.links.move_row(shell, key.code),
            KeyCode::Char(' ') if key.kind == KeyEventKind::Press => {
                self.links.select_pair(shell);
                Action::Redraw
            }
            KeyCode::Enter if key.kind == KeyEventKind::Press => {
                let id = self.links.visible(shell).and_then(|graph| {
                    let entry = lane.entry(graph, self.links.focused())?;
                    native_entry(shell, &entry.id)
                });
                if let Some(id) = id {
                    self.tab_to(lane.tab(), shell);
                    self.open_entry(shell, id);
                    Action::Redraw
                } else {
                    Action::None
                }
            }
            _ => return None,
        };
        Some(action)
    }

    pub(in crate::screen) fn click_link(&mut self, shell: &Shell, id: EntryId) -> Action {
        let lane = Lane::from_kind(id.kind);
        let in_scope = self.links.visible(shell).is_some_and(|graph| {
            lane.entry(graph, id.index)
                .is_some_and(|entry| entry.id == entry_dto(id))
        });
        if !in_scope {
            return Action::None;
        }
        self.focus = Focus::Entries;
        self.links.lane = lane;
        self.links.positions[lane.index()] = id.index;
        self.links.select_pair(shell);
        Action::Redraw
    }

    pub(in crate::screen) fn scroll_links(
        &mut self,
        shell: &Shell,
        target: Option<Target>,
        key: KeyCode,
    ) -> Option<Action> {
        if let Some(Target::LinkNode(id)) = target
            && let Some(graph) = self.links.visible(shell)
        {
            let lane = Lane::from_kind(id.kind);
            if lane
                .entry(graph, id.index)
                .is_some_and(|entry| entry.id == entry_dto(id))
            {
                self.links.lane = lane;
            }
        }
        self.focus = Focus::Entries;
        Some(self.links.move_row(shell, key))
    }

    pub(in crate::screen) fn create_link(&mut self, shell: &Shell) -> Action {
        let (Some(subject), Some([server, user])) = (subject(shell), self.links.pair(shell)) else {
            return Action::None;
        };
        self.submit_context(|context| {
            let args = ContextSuggestArgs {
                subject,
                server: server.clone(),
                user: user.clone(),
            };
            context_suggest_name(context, args)
                .map(|pending| Pending::Suggest(pending, Box::new([server, user])))
        });
        Action::Redraw
    }
}
