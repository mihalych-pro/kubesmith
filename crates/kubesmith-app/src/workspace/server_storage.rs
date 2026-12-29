//! Private browser destinations and short-lived decisions on the workspace owner.

use super::*;
use files::server_storage::{Destination, Review, ServerFile, ServerStorage};
use kubesmith_core::settings::Key;
use std::collections::{HashMap, VecDeque};

const MAX_REVIEWS: usize = 32;
const REVIEW_SECONDS: i64 = 300;

#[derive(Default)]
pub(super) struct ServerState {
    storage: ServerStorage,
    listing: HashMap<ServerFile, String>,
    reviews: VecDeque<Pending>,
}

struct Pending {
    id: String,
    subject: FileSubject,
    created: UnixTime,
    errors: usize,
    review: Review,
}

pub(super) struct Binding {
    folder: usize,
    name: String,
    destination: Destination,
}

/// Only labels, basenames and scoped handles can leave the owner.
pub struct Catalog {
    pub workspace: WorkspaceId,
    pub writable: bool,
    pub folders: Vec<(String, String)>,
    pub files: Vec<CatalogFile>,
    pub bindings: Vec<(DocumentId, String, String)>,
}

pub struct CatalogFile {
    pub id: String,
    pub folder_id: String,
    pub name: String,
    pub backup: bool,
}

impl ServerState {
    pub(super) fn forget(&mut self, id: DocumentId) {
        self.reviews.retain(|pending| pending.subject.id != id);
    }

    fn expire(&mut self, now: UnixTime) {
        self.reviews.retain(|pending| {
            (0..REVIEW_SECONDS).contains(&now.0.saturating_sub(pending.created.0))
        });
    }
}

impl Workspace {
    pub(super) fn browser_server(prepared: PreparedLocal, limit: usize) -> Self {
        let mut workspace = Self::browser_empty(prepared.settings, limit);
        workspace.server.storage = ServerStorage::new(&prepared.groups, prepared.options);
        workspace
    }

    fn folder_id(&self, index: usize) -> String {
        format!("{}-folder-{index}", self.id.token())
    }

    pub(super) fn server_catalog(&mut self) -> Result<Catalog, OwnerError> {
        let folders: Vec<_> = self
            .server
            .storage
            .folders()
            .into_iter()
            .map(|(index, label)| (self.folder_id(index), label))
            .collect();
        let mut files = Vec::new();
        let mut destinations = HashMap::new();
        let mut occurrences = HashMap::new();
        let mut next_name = |folder, name: &str| {
            let count = occurrences.entry((folder, name.to_owned())).or_insert(0);
            *count += 1;
            // A server basename cannot contain the label separator.
            if *count > 1 {
                format!("{name} | {count}")
            } else {
                name.to_owned()
            }
        };
        // Preserve the handles of unchanged files across clients' refreshes.
        let mut listing = HashMap::new();
        for file in self
            .server
            .storage
            .files()
            .map_err(OwnerError::ServerStorage)?
        {
            let id = match self.server.listing.remove(&file) {
                Some(id) => id,
                None => format!(
                    "{}-file-{}",
                    self.id.token(),
                    self.next_identity().map_err(OwnerError::Workspace)?
                ),
            };
            destinations.insert(file.destination().clone(), files.len());
            files.push(CatalogFile {
                id: id.clone(),
                folder_id: self.folder_id(file.folder()),
                name: next_name(file.folder(), file.name()),
                backup: file.backup(),
            });
            listing.insert(file, id);
        }
        self.server.listing = listing;
        let bindings = self
            .documents
            .iter()
            .filter_map(|doc| {
                let binding = doc.server_binding.as_ref()?;
                // Reuse a listed location. Reserve another name for a missing file.
                let (folder, name) = match destinations.get(&binding.destination) {
                    Some(&index) => {
                        let file = &files[index];
                        (file.folder_id.clone(), file.name.clone())
                    }
                    None => (
                        self.folder_id(binding.folder),
                        next_name(binding.folder, &binding.name),
                    ),
                };
                Some((doc.id, folder, name))
            })
            .collect();
        Ok(Catalog {
            workspace: self.id,
            writable: !folders.is_empty() && !self.settings.flag(Key::ReadOnly).value,
            folders,
            files,
            bindings,
        })
    }

    fn unbound(&self, destination: &Destination) -> Result<(), OwnerError> {
        if let Some(other) = self.documents.iter().find(|doc| {
            doc.server_binding
                .as_ref()
                .is_some_and(|binding| &binding.destination == destination)
        }) {
            return Err(OwnerError::Storage(StorageError::TargetInUse {
                document: other.id,
            }));
        }
        Ok(())
    }

    pub(super) fn open_server(
        &mut self,
        file_id: &str,
        now: UnixTime,
    ) -> Result<DocumentId, OwnerError> {
        let file = self
            .server
            .listing
            .iter()
            .find_map(|(file, id)| (id == file_id).then_some(file))
            .ok_or(OwnerError::InvalidTransfer)?;
        self.unbound(file.destination())?;
        let text = self
            .server
            .storage
            .read(file)
            .map_err(OwnerError::ServerStorage)?;
        let binding = Binding {
            folder: file.folder(),
            name: file.name().to_owned(),
            destination: file.destination().clone(),
        };
        let id = self.upload(&binding.name, text.into_bytes(), now)?;
        self.server
            .reviews
            .retain(|pending| pending.review.destination() != &binding.destination);
        self.documents
            .iter_mut()
            .find(|doc| doc.id == id)
            .ok_or(OwnerError::Unavailable)?
            .server_binding = Some(binding);
        Ok(id)
    }

    fn writable_upload(&self, subject: FileSubject) -> Result<&Document, OwnerError> {
        let document = self.check_upload(subject)?;
        if self.settings.flag(Key::ReadOnly).value {
            return Err(OwnerError::Storage(StorageError::ReadOnly));
        }
        if document.server_binding.is_some() {
            return Err(OwnerError::InvalidTransfer);
        }
        Ok(document)
    }

    pub(super) fn review_server(
        &mut self,
        subject: FileSubject,
        folder_id: &str,
        name: &str,
        now: UnixTime,
    ) -> Result<OwnerResponse, OwnerError> {
        let document = self.writable_upload(subject)?;
        let folder = self
            .server
            .storage
            .folders()
            .into_iter()
            .find_map(|(index, _)| (self.folder_id(index) == folder_id).then_some(index))
            .ok_or(OwnerError::InvalidTransfer)?;
        let document::Content::Parsed { history, .. } = &document.content else {
            return Err(OwnerError::NotServerConfig);
        };
        if document.class != Class::Kubeconfig {
            return Err(OwnerError::NotServerConfig);
        }
        let diagnostics = kubesmith_core::validation::validate(
            history.model(),
            &kubesmith_core::validation::Options::new(now),
        );
        let errors = DiagnosticCounts::from_slice(&diagnostics).errors;
        let review = self
            .server
            .storage
            .review(folder, name)
            .map_err(OwnerError::ServerStorage)?;
        self.unbound(review.destination())?;
        let suggestion = review.suggestion().map(str::to_owned);
        let id = format!(
            "{}-review-{}",
            self.id.token(),
            self.next_identity().map_err(OwnerError::Workspace)?
        );
        self.server.expire(now);
        if self.server.reviews.len() == MAX_REVIEWS {
            self.server.reviews.pop_front();
        }
        self.server.reviews.push_back(Pending {
            id: id.clone(),
            subject,
            created: now,
            errors,
            review,
        });
        Ok(OwnerResponse::ServerReview {
            id,
            suggestion,
            errors,
        })
    }

    pub(super) fn save_server(
        &mut self,
        subject: FileSubject,
        review_id: &str,
        replace: bool,
        acknowledged_errors: Option<usize>,
        now: UnixTime,
    ) -> Result<DocumentId, OwnerError> {
        self.writable_upload(subject)?;
        self.server.expire(now);
        let reviews = &mut self.server.reviews;
        let pending = reviews
            .iter()
            .position(|p| p.id == review_id && p.subject == subject)
            .and_then(|index| reviews.remove(index))
            .ok_or(OwnerError::Storage(StorageError::InvalidComparison))?;
        let review = pending.review;
        if replace != review.suggestion().is_some() {
            return Err(OwnerError::Storage(StorageError::ComparisonRequired));
        }
        self.unbound(review.destination())?;
        let copy = self
            .export_text(subject.id, subject.revision, false, true, now)
            .map_err(OwnerError::Disclosure)?;
        let errors = DiagnosticCounts::from_slice(&copy.diagnostics).errors;
        if errors != pending.errors || acknowledged_errors != (errors != 0).then_some(errors) {
            return Err(OwnerError::Storage(StorageError::ValidationRequired(
                copy.diagnostics,
            )));
        }
        let revision = subject
            .revision
            .0
            .checked_add(1)
            .ok_or(OwnerError::Workspace(WorkspaceError::IdentityLimit))?;
        let doc = self
            .documents
            .iter_mut()
            .find(|doc| doc.id == subject.id)
            .ok_or(OwnerError::InvalidTransfer)?;
        self.server
            .storage
            .save(&review, copy.text(), replace, owner::local_time(now)?)
            .map_err(OwnerError::ServerStorage)?;
        doc.revision = DocumentRevision(revision);
        if let document::Content::Parsed {
            history,
            diagnostics,
        } = &mut doc.content
        {
            history.mark_saved();
            *diagnostics = copy.diagnostics;
        }
        doc.server_binding = Some(Binding {
            folder: review.folder(),
            name: review.name().to_owned(),
            destination: review.destination().clone(),
        });
        self.server.reviews.retain(|p| {
            p.subject.id != subject.id && p.review.destination() != review.destination()
        });
        self.cluster_reviews.forget(subject.id);
        self.user_edits.forget(subject.id);
        Ok(subject.id)
    }
}
