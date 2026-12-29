//! A manual file review belongs to one workspace. Only metadata leaves the owner.

use super::*;
use kubesmith_core::settings::Key;
use kubesmith_core::yaml::YamlError;
use std::collections::HashSet;
use std::ffi::{OsStr, OsString};
use std::fs;

const MAX_FILES: usize = 32;
const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ReviewId(pub(super) WorkspaceId, pub(super) u64);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct CopyId(pub(super) WorkspaceId, pub(super) u64);

#[derive(Debug)]
pub enum AdmissionRequest {
    Preview(Vec<PathBuf>),
    Reopen(SourceId),
    PlanCopies {
        review: ReviewId,
        folder: PathBuf,
        /// One optional override per input. None preserves the native basename.
        names: Vec<Option<OsString>>,
    },
    Commit {
        review: ReviewId,
        choice: AdmissionChoice,
    },
    Cancel(ReviewId),
}

#[derive(Clone, Copy, Debug)]
pub enum AdmissionChoice {
    Original,
    Memory,
    Copy(CopyId),
    CopyWithErrors(CopyId),
}

#[derive(Debug)]
pub enum AdmissionResponse {
    Preview(AdmissionPreview),
    Copies(CopyPlan),
    Committed(Vec<Result<DocumentId, AdmissionError>>),
    Cancelled,
}

#[derive(Debug)]
pub struct AdmissionPreview {
    pub id: ReviewId,
    pub files: Vec<FilePreview>,
    pub default_folder: Option<PathBuf>,
}

#[derive(Debug)]
pub struct FilePreview {
    pub path: PathBuf,
    pub class: Class,
    pub counts: Option<EntityCounts>,
    pub diagnostics: Option<DiagnosticCounts>,
    pub syntax_error: Option<YamlError>,
}

#[derive(Debug)]
pub struct CopyPlan {
    pub id: CopyId,
    pub destinations: Vec<Result<CopySuggestion, AdmissionError>>,
}

#[derive(Debug)]
pub struct CopySuggestion {
    pub path: PathBuf,
    pub renamed: bool,
    pub errors: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AdmissionError {
    Workspace(WorkspaceError),
    BatchLimit,
    InvalidSelection,
    ReviewExpired,
    Changed,
    Unsupported(Class),
    InvalidFolder,
    InvalidName,
    ReadOnly,
    InvalidSyntax,
    ValidationRequired,
    TargetInUse,
    Locked,
    WriteFailed,
}

impl From<WorkspaceError> for AdmissionError {
    fn from(error: WorkspaceError) -> Self {
        Self::Workspace(error)
    }
}

pub(super) struct Review {
    id: ReviewId,
    items: Vec<Result<Input, AdmissionError>>,
    copies: Option<(CopyId, Vec<Result<Destination, AdmissionError>>)>,
}

struct Input {
    path: PathBuf,
    source: Option<SourceId>,
    class: Class,
    baseline: Baseline,
    errors: usize,
    invalid: bool,
}

struct Destination {
    path: PathBuf,
    target: PathBuf,
}

impl Workspace {
    pub fn admission(
        &mut self,
        request: AdmissionRequest,
        now: UnixTime,
    ) -> Result<AdmissionResponse, AdmissionError> {
        self.require_local()?;
        use AdmissionRequest::*;
        match request {
            Preview(paths) => self.preview(paths, None, now),
            Reopen(source) => {
                let path = self
                    .source(source)
                    .ok_or(WorkspaceError::UnknownSource)?
                    .observation
                    .path
                    .clone();
                self.preview(vec![path], Some(source), now)
            }
            PlanCopies {
                review,
                folder,
                names,
            } => self.plan_copies(review, folder, names),
            Commit { review, choice } => self.commit_review(review, choice, now),
            Cancel(id) => {
                self.take_review(id)?;
                Ok(AdmissionResponse::Cancelled)
            }
        }
    }

    fn take_review(&mut self, id: ReviewId) -> Result<Review, AdmissionError> {
        self.review
            .take_if(|review| review.id == id)
            .ok_or(AdmissionError::ReviewExpired)
    }

    fn preview(
        &mut self,
        paths: Vec<PathBuf>,
        source: Option<SourceId>,
        now: UnixTime,
    ) -> Result<AdmissionResponse, AdmissionError> {
        self.clear_decision();
        self.review = None;
        if paths.is_empty() {
            return Err(AdmissionError::InvalidSelection);
        }
        if paths.len() > MAX_FILES {
            return Err(AdmissionError::BatchLimit);
        }
        let id = ReviewId(self.id, self.next_identity()?);
        let mut files = Vec::with_capacity(paths.len());
        let mut items = Vec::with_capacity(paths.len());
        let mut remaining = MAX_BYTES;
        for path in paths {
            let limit = self.options.size_limit.min(remaining as u64);
            let read = files::read(&path, ReadLimit::new(limit));
            let (class, baseline) = match read {
                Ok((text, snapshot)) => {
                    remaining -= text.len();
                    (
                        discovery::classify_bytes(text.as_bytes()),
                        Some(Baseline { snapshot, text }),
                    )
                }
                Err(ReadError::TooLarge { .. }) if limit < self.options.size_limit => {
                    return Err(AdmissionError::BatchLimit);
                }
                Err(error) => (class_for_read_error(error), None),
            };
            let mut file = FilePreview {
                path: path.clone(),
                class: class.clone(),
                counts: None,
                diagnostics: None,
                syntax_error: None,
            };
            if let Some(baseline) = baseline.filter(|_| eligible(&class)) {
                let document = self.disk_document(
                    path.clone(),
                    baseline,
                    class.clone(),
                    StorageChoice::Original,
                    now,
                )?;
                let summary = document.summary();
                let baseline = document.baseline.ok_or(AdmissionError::InvalidSelection)?;
                items.push(Ok(Input {
                    path,
                    source,
                    class,
                    baseline,
                    errors: summary.diagnostics.errors,
                    invalid: summary.syntax_error.is_some(),
                }));
                file.counts = Some(summary.counts);
                file.diagnostics = Some(summary.diagnostics);
                file.syntax_error = summary.syntax_error;
            } else {
                items.push(Err(AdmissionError::Unsupported(class)));
            }
            files.push(file);
        }
        let default_folder = self
            .groups
            .iter()
            .find_map(|group| group.home.as_ref())
            .map(|home| home.join(".kube"))
            .filter(|folder| folder.is_dir());
        self.review = Some(Review {
            id,
            items,
            copies: None,
        });
        Ok(AdmissionResponse::Preview(AdmissionPreview {
            id,
            files,
            default_folder,
        }))
    }

    fn plan_copies(
        &mut self,
        id: ReviewId,
        folder: PathBuf,
        names: Vec<Option<OsString>>,
    ) -> Result<AdmissionResponse, AdmissionError> {
        let review = self
            .review
            .as_mut()
            .filter(|review| review.id == id)
            .ok_or(AdmissionError::ReviewExpired)?;
        review.copies = None;
        if self.settings.flag(Key::ReadOnly).value {
            return Err(AdmissionError::ReadOnly);
        }
        if names.len() != review.items.len() {
            return Err(AdmissionError::InvalidSelection);
        }
        if !folder.is_dir() {
            return Err(AdmissionError::InvalidFolder);
        }
        let mut reserved = HashSet::new();
        let mut destinations = Vec::new();
        let mut plans = Vec::new();
        for (item, name) in review.items.iter().zip(names) {
            let result = item.as_ref().map_err(Clone::clone).and_then(|input| {
                if input.invalid {
                    return Err(AdmissionError::InvalidSyntax);
                }
                let name = name
                    .as_deref()
                    .or_else(|| input.path.file_name())
                    .ok_or(AdmissionError::InvalidName)?;
                let (destination, renamed) = suggest(&folder, name, &mut reserved)?;
                let suggestion = CopySuggestion {
                    path: destination.path.clone(),
                    renamed,
                    errors: input.errors,
                };
                Ok((destination, suggestion))
            });
            match result {
                Ok((destination, suggestion)) => {
                    plans.push(Ok(destination));
                    destinations.push(Ok(suggestion));
                }
                Err(error) => {
                    plans.push(Err(error.clone()));
                    destinations.push(Err(error));
                }
            }
        }
        let copy = CopyId(self.id, self.next_identity()?);
        let review = self.review.as_mut().ok_or(AdmissionError::ReviewExpired)?;
        review.copies = Some((copy, plans));
        Ok(AdmissionResponse::Copies(CopyPlan {
            id: copy,
            destinations,
        }))
    }

    fn commit_review(
        &mut self,
        id: ReviewId,
        choice: AdmissionChoice,
        now: UnixTime,
    ) -> Result<AdmissionResponse, AdmissionError> {
        let review = self.take_review(id)?;
        let results = match choice {
            AdmissionChoice::Original | AdmissionChoice::Memory => review
                .items
                .into_iter()
                .map(|item| {
                    let input = item?;
                    input.verify(self)?;
                    if matches!(choice, AdmissionChoice::Memory) {
                        self.admit_disk(
                            input.path,
                            input.baseline,
                            input.class,
                            StorageChoice::Memory,
                            now,
                        )
                        .map_err(Into::into)
                    } else {
                        self.admit_original(input, now)
                    }
                })
                .collect(),
            AdmissionChoice::Copy(copy) | AdmissionChoice::CopyWithErrors(copy) => {
                let (_, plans) = review
                    .copies
                    .as_ref()
                    .filter(|(token, _)| *token == copy)
                    .ok_or(AdmissionError::ReviewExpired)?;
                let acknowledge = matches!(choice, AdmissionChoice::CopyWithErrors(_));
                if !acknowledge
                    && review.items.iter().zip(plans).any(|(item, plan)| {
                        plan.is_ok() && item.as_ref().is_ok_and(|input| input.errors > 0)
                    })
                {
                    self.review = Some(review);
                    return Err(AdmissionError::ValidationRequired);
                }
                review
                    .items
                    .into_iter()
                    .zip(plans)
                    .map(|(item, destination)| {
                        self.admit_copy(
                            item?,
                            destination.as_ref().map_err(Clone::clone)?,
                            acknowledge,
                            now,
                        )
                    })
                    .collect()
            }
        };
        Ok(AdmissionResponse::Committed(results))
    }

    fn admit_original(
        &mut self,
        input: Input,
        now: UnixTime,
    ) -> Result<DocumentId, AdmissionError> {
        let key = discovery::source_key(&input.path);
        let found = self.sources.iter().position(|source| {
            source.present && (source.observation.path == input.path || source.key == key)
        });
        let existing = found.or_else(|| self.withdrawn_source(&input.path, &key));
        if let Some(index) = existing
            && let Some(id) = self.sources[index].document
            && let Some(bound) = self.document(id).and_then(Document::baseline_snapshot)
            && bound.real_path() != input.baseline.snapshot.real_path()
        {
            return Err(AdmissionError::TargetInUse);
        }
        let source_id = match existing {
            Some(index) => self.sources[index].id,
            None => SourceId {
                workspace: self.id,
                sequence: self.next_identity()?,
            },
        };
        let Input {
            path,
            baseline,
            class,
            ..
        } = input;
        let id = self.admit_disk(
            path.clone(),
            baseline,
            class.clone(),
            StorageChoice::Original,
            now,
        )?;
        if let Some(index) = found {
            let source = &mut self.sources[index];
            source.document = Some(id);
            source.load = LoadState::Loaded;
            source.observation.class = class;
        } else {
            self.groups.push(Sources {
                files: vec![path.clone()],
                ..Sources::default()
            });
            let source = SourceEntry {
                id: source_id,
                key,
                observation: Found {
                    is_backup: self.options.backup_patterns.matches(&path),
                    path,
                    origin: discovery::Origin::File,
                    class,
                },
                document: Some(id),
                present: true,
                load: LoadState::Loaded,
            };
            if let Some(index) = existing {
                self.sources[index] = source;
            } else {
                self.sources.push(source);
            }
            self.source_order.push(source_id);
        }
        Ok(id)
    }

    fn admit_copy(
        &mut self,
        input: Input,
        destination: &Destination,
        acknowledge: bool,
        now: UnixTime,
    ) -> Result<DocumentId, AdmissionError> {
        if self.settings.flag(Key::ReadOnly).value {
            return Err(AdmissionError::ReadOnly);
        }
        input.verify(self)?;
        if self
            .documents
            .iter()
            .any(|doc| doc.owns_target(&destination.target))
        {
            return Err(AdmissionError::TargetInUse);
        }
        let path = &destination.path;
        let mut document = self.disk_document(
            path.clone(),
            input.baseline,
            input.class,
            StorageChoice::Original,
            now,
        )?;
        let diagnostics = document
            .diagnostics()
            .ok_or(AdmissionError::InvalidSyntax)?;
        let errors = diagnostics
            .iter()
            .filter(|d| d.severity == kubesmith_core::validation::Severity::Error)
            .count();
        if errors != 0 && (!acknowledge || errors != input.errors) {
            return Err(AdmissionError::ValidationRequired);
        }
        let baseline = document
            .baseline
            .as_mut()
            .ok_or(AdmissionError::InvalidSyntax)?;
        baseline.snapshot =
            files::write_checked(path, &baseline.text, &destination.target, None, None)
                .map_err(|error| match error {
                    files::CheckedWriteError::Write { source, .. } => match *source {
                        files::WriteError::Locked { .. } => AdmissionError::Locked,
                        files::WriteError::Conflict { .. } => AdmissionError::Changed,
                        _ => AdmissionError::WriteFailed,
                    },
                    _ => AdmissionError::WriteFailed,
                })?
                .snapshot;
        document.external = ExternalState::Unchanged;
        let id = document.id;
        self.documents.push(document);
        self.reconcile_adopted_sources(id, path, &destination.target);
        Ok(id)
    }
}

impl Input {
    fn verify(&self, workspace: &Workspace) -> Result<(), AdmissionError> {
        if let Some(source) = self.source
            && !workspace
                .source(source)
                .is_some_and(|s| s.observation.path == self.path)
        {
            return Err(AdmissionError::Changed);
        }
        let (text, snapshot) =
            files::read(&self.path, ReadLimit::new(workspace.options.size_limit))
                .map_err(|_| AdmissionError::Changed)?;
        if snapshot.real_path() != self.baseline.snapshot.real_path() || text != self.baseline.text
        {
            return Err(AdmissionError::Changed);
        }
        Ok(())
    }
}

// Reserve possible aliases in one folder. Keep the native path for IO.
// A case-sensitive volume can receive an extra suffix.
pub(super) fn reservation_key(name: OsString) -> OsString {
    #[cfg(target_os = "macos")]
    if let Some(text) = name.to_str() {
        use unicode_normalization::UnicodeNormalization;
        return text
            .nfd()
            .flat_map(char::to_uppercase)
            .nfd()
            .collect::<String>()
            .into();
    }
    #[cfg(windows)]
    if let Some(text) = name.to_str() {
        return text.to_uppercase().into();
    }
    name
}

fn suggest(
    folder: &Path,
    name: &OsStr,
    reserved: &mut HashSet<OsString>,
) -> Result<(Destination, bool), AdmissionError> {
    let base = Path::new(name);
    if base.file_name() != Some(name)
        || name
            .as_encoded_bytes()
            .iter()
            .any(|b| matches!(b, b'/' | b'\\' | 0))
    {
        return Err(AdmissionError::InvalidName);
    }
    let stem = base.file_stem().ok_or(AdmissionError::InvalidName)?;
    let parent = fs::canonicalize(folder).map_err(|_| AdmissionError::InvalidFolder)?;
    for number in 1..=usize::MAX {
        let candidate = if number == 1 {
            name.to_owned()
        } else {
            let mut candidate = stem.to_owned();
            candidate.push(format!(" ({number})"));
            if let Some(ext) = base.extension() {
                candidate.push(".");
                candidate.push(ext);
            }
            candidate
        };
        let path = folder.join(&candidate);
        match fs::symlink_metadata(&path) {
            Ok(_) => continue,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(_) => return Err(AdmissionError::InvalidName),
        }
        let target = parent.join(&candidate);
        if reserved.insert(reservation_key(candidate)) {
            return Ok((Destination { path, target }, number != 1));
        }
    }
    Err(AdmissionError::InvalidName)
}
