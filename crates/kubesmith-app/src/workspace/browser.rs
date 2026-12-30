//! The owner checks each transfer against the current in-memory documents.

use super::*;

const MAX_UPLOADS: usize = 32;
const MAX_INPUT_BYTES: usize = 32 * 1024 * 1024;
const MAX_NAME_BYTES: usize = 255;

pub enum BrowserOperation {
    #[cfg(not(target_arch = "wasm32"))]
    Catalog,
    #[cfg(not(target_arch = "wasm32"))]
    Open {
        workspace: WorkspaceId,
        file_id: String,
        acknowledge_shared: bool,
    },
    #[cfg(not(target_arch = "wasm32"))]
    Review {
        subject: FileSubject,
        folder_id: String,
        name: String,
    },
    #[cfg(not(target_arch = "wasm32"))]
    Save {
        subject: FileSubject,
        review_id: String,
        replace: bool,
        acknowledged_errors: Option<usize>,
    },
    Upload {
        workspace: WorkspaceId,
        name: String,
        bytes: Vec<u8>,
        acknowledge_shared: bool,
    },
    Download {
        subject: FileSubject,
        redacted: bool,
        acknowledged_errors: Option<usize>,
    },
    Remove {
        subject: FileSubject,
        confirm_for_everyone: bool,
    },
}

impl fmt::Debug for BrowserOperation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("BrowserOperation(<masked>)")
    }
}

impl Workspace {
    pub(super) fn browser_transfer(
        &mut self,
        operation: BrowserOperation,
        now: UnixTime,
    ) -> Result<OwnerResponse, OwnerError> {
        if self.mode != WorkspaceMode::Browser {
            return Err(OwnerError::InvalidTransfer);
        }
        match operation {
            #[cfg(not(target_arch = "wasm32"))]
            BrowserOperation::Catalog => self.server_catalog().map(OwnerResponse::ServerCatalog),
            #[cfg(not(target_arch = "wasm32"))]
            BrowserOperation::Open {
                workspace,
                file_id,
                acknowledge_shared: true,
            } if workspace == self.id => {
                self.open_server(&file_id, now).map(OwnerResponse::Document)
            }
            #[cfg(not(target_arch = "wasm32"))]
            BrowserOperation::Review {
                subject,
                folder_id,
                name,
            } => self.review_server(subject, &folder_id, &name, now),
            #[cfg(not(target_arch = "wasm32"))]
            BrowserOperation::Save {
                subject,
                review_id,
                replace,
                acknowledged_errors,
            } => self
                .save_server(subject, &review_id, replace, acknowledged_errors, now)
                .map(OwnerResponse::Document),
            BrowserOperation::Upload {
                workspace,
                name,
                bytes,
                acknowledge_shared: true,
            } if workspace == self.id => {
                self.upload(&name, bytes, now).map(OwnerResponse::Document)
            }
            BrowserOperation::Remove {
                subject,
                confirm_for_everyone: true,
            } => {
                self.check_upload(subject)?;
                self.close(subject.id, subject.revision, true)
                    .map_err(OwnerError::Workspace)?;
                Ok(OwnerResponse::Document(subject.id))
            }
            BrowserOperation::Download {
                subject,
                redacted,
                acknowledged_errors,
            } => self.download(subject, redacted, acknowledged_errors, now),
            _ => Err(OwnerError::InvalidTransfer),
        }
    }

    fn download(
        &self,
        subject: FileSubject,
        redacted: bool,
        acknowledged_errors: Option<usize>,
        now: UnixTime,
    ) -> Result<OwnerResponse, OwnerError> {
        self.check_upload(subject)?;
        let result = self.export_text(
            subject.id,
            subject.revision,
            redacted,
            acknowledged_errors.is_some(),
            now,
        );
        match result {
            Err(DisclosureError::ValidationRequired(diagnostics)) => Ok(
                OwnerResponse::BrowserReview(DiagnosticCounts::from_slice(&diagnostics).errors),
            ),
            Err(error) => Err(OwnerError::Disclosure(error)),
            Ok(copy) => {
                if let Some(count) = acknowledged_errors
                    && (count == 0
                        || count != DiagnosticCounts::from_slice(&copy.diagnostics).errors)
                {
                    return Err(OwnerError::InvalidTransfer);
                }
                Ok(OwnerResponse::Export(copy))
            }
        }
    }

    pub(super) fn check_upload(&self, subject: FileSubject) -> Result<&Document, OwnerError> {
        let doc = self
            .document(subject.id)
            .filter(|doc| {
                matches!(doc.origin, DocumentOrigin::Uploaded { .. }) && doc.target.is_none()
            })
            .ok_or(OwnerError::Workspace(WorkspaceError::UnknownDocument))?;
        check_revision(doc, subject.revision).map_err(OwnerError::Workspace)?;
        Ok(doc)
    }

    // Reserve room for the candidate. Keep the original input charge separate.
    pub(super) fn upload_room(&self, replacing: Option<DocumentId>) -> usize {
        let used = self
            .documents
            .iter()
            .filter(|doc| {
                Some(doc.id) != replacing && matches!(doc.origin, DocumentOrigin::Uploaded { .. })
            })
            .map(|doc| match &doc.content {
                document::Content::Parsed { history, .. } => {
                    history.model().document().render().len()
                }
                document::Content::Invalid { text, .. } => text.len(),
            })
            .sum::<usize>();
        MAX_INPUT_BYTES
            .saturating_sub(used)
            .min(discovery::DEFAULT_SIZE_LIMIT as usize)
    }

    pub(super) fn upload(
        &mut self,
        name: &str,
        bytes: Vec<u8>,
        now: UnixTime,
    ) -> Result<DocumentId, OwnerError> {
        let mut count = 0;
        let mut total = bytes.len();
        for doc in &self.documents {
            if let DocumentOrigin::Uploaded { input_bytes } = doc.origin {
                count += 1;
                total += input_bytes;
            }
        }
        if count >= MAX_UPLOADS || total > MAX_INPUT_BYTES || bytes.len() > self.upload_room(None) {
            return Err(OwnerError::UploadLimit);
        }
        let origin = DocumentOrigin::Uploaded {
            input_bytes: bytes.len(),
        };
        let text = String::from_utf8(bytes).map_err(|_| OwnerError::InvalidTransfer)?;
        self.open_memory(self.upload_name(name), text, origin, now)
            .map_err(OwnerError::Workspace)
    }

    fn upload_name(&self, input: &str) -> String {
        let name = browser_filename(input);
        let occupied = |candidate: &str| {
            self.documents
                .iter()
                .any(|doc| doc.display_name == candidate)
        };
        if !occupied(&name) {
            return name;
        }

        let mut index = 2;
        loop {
            let suffix = format!(" ({index})");
            let room = MAX_NAME_BYTES - suffix.len();
            let split = name
                .rfind('.')
                .filter(|&i| i > 0 && name.len() - i < room)
                .unwrap_or(name.len());
            let (stem, extension) = name.split_at(split);
            let stem = &stem[..stem.floor_char_boundary(room - extension.len())];
            let candidate = format!("{stem}{suffix}{extension}");
            if !occupied(&candidate) {
                return candidate;
            }
            index += 1;
        }
    }
}

/// Keep only an inert basename. Do not use the host's path rules.
pub(crate) fn browser_filename(input: &str) -> String {
    let mut name = input
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_owned();
    name.retain(|c| {
        let directional = matches!(
            c,
            '\u{061c}' | '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}'
        );
        let invalid = matches!(
            c,
            '<' | '>' | ':' | '"' | '|' | '?' | '*' | '\u{2028}' | '\u{2029}'
        );
        !c.is_control() && !directional && !invalid
    });
    let name = name.trim();
    let name = name[..name.floor_char_boundary(MAX_NAME_BYTES)].trim_end_matches([' ', '.']);
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_ascii_uppercase();
    let reserved = matches!(
        stem.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || stem
        .strip_prefix("COM")
        .or_else(|| stem.strip_prefix("LPT"))
        .is_some_and(|s| {
            matches!(
                s,
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
            )
        });
    if name.is_empty() || reserved {
        "config.yaml".to_owned()
    } else {
        name.to_owned()
    }
}
