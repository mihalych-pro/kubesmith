//! MCP transports for the terminal binary.

use std::borrow::Cow;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use kubesmith_app::commands::{
    ClusterApplyArgs, ClusterDetailArgs, ClusterTargetDto, ContextApplyArgs, ContextEntryArgs,
    ContextNamespaceDto, ContextSubjectArgs, ContextTargetDto, DocumentIdDto, EntryIdDto,
    EntryKindDto, FileSubjectDto, UserApplyArgs, UserDetailArgs, UserTargetDto,
    project_cluster_apply, project_cluster_detail, project_context_apply, project_context_detail,
    project_context_history, project_user_apply, project_user_detail,
};
use kubesmith_app::workspace::{
    ClusterOperation, ClusterRequest, ContextDraft, ContextNamespace, ContextOperation,
    ContextRequest, DocumentId, DocumentRevision, FileSubject, OwnerRequest, OwnerResponse,
    SaveOptions, UserOperation, UserRequest, WorkspaceMode, WorkspaceSubmission, YamlOperation,
    YamlRequest, YamlResponse,
};
use kubesmith_core::inspect::time::UnixTime;
use kubesmith_core::validation::Severity;
use rmcp::model::{
    CallToolRequestParams, CallToolResult, Implementation, JsonObject, ListToolsResult,
    PaginatedRequestParams, ProtocolVersion, ServerCapabilities, ServerConfig, Tool,
};
use rmcp::service::RequestContext;
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService, session::local::LocalSessionManager,
};
use rmcp::{RoleServer, ServerHandler, ServiceExt};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;

const MCP_READ_LIMIT: usize = 32 * 1024 * 1024;
const MCP_WRITE_LIMIT: usize = 32 * 1024 * 1024;
const MCP_INDEX_LIMIT: usize = 1_000_000;
const MCP_ARGUMENT_STRING_LIMIT: usize = MCP_WRITE_LIMIT;
const MCP_ARGUMENT_DEPTH_LIMIT: usize = 16;
const MCP_ARGUMENT_KEYS_LIMIT: usize = 128;
const MCP_ARGUMENT_ITEMS_LIMIT: usize = 4096;
const MCP_OWNER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// The MCP server identity and initial tool capability.
#[derive(Clone, Default)]
pub struct McpServer {
    submission: Option<WorkspaceSubmission>,
    folders: Arc<Mutex<Vec<ReviewedFolder>>>,
}

pub type FolderRegistry = Arc<Mutex<Vec<ReviewedFolder>>>;

#[derive(Clone)]
pub struct ReviewedFolder {
    id: String,
    path: PathBuf,
}

impl McpServer {
    fn with_registry(submission: Option<WorkspaceSubmission>, folders: FolderRegistry) -> Self {
        Self {
            submission,
            folders,
        }
    }
}

impl ServerHandler for McpServer {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("kubesmith", env!("CARGO_PKG_VERSION")))
            .with_instructions("Use scoped kubeconfig workspace tools.")
    }

    fn supported_protocol_versions(&self) -> Cow<'static, [ProtocolVersion]> {
        Cow::Borrowed(&[ProtocolVersion::V_2025_11_25])
    }

    fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> impl Future<Output = Result<ListToolsResult, rmcp::ErrorData>> + Send + '_ {
        std::future::ready(Ok(ListToolsResult::with_all_items(
            [
                (
                    "workspace_list_files",
                    "List scoped workspace documents.",
                    list_schema(),
                ),
                (
                    "workspace_read_file",
                    "Read a masked workspace document.",
                    read_schema(),
                ),
                (
                    "workspace_reveal_file",
                    "Reveal one explicitly selected value.",
                    reveal_schema(),
                ),
                (
                    "workspace_create_file",
                    "Create a checked workspace document.",
                    create_schema(),
                ),
                (
                    "workspace_replace_file",
                    "Replace a checked workspace document.",
                    replace_schema(),
                ),
                (
                    "workspace_server_detail",
                    "Read one Server entry.",
                    server_detail_schema(),
                ),
                (
                    "workspace_server_apply",
                    "Apply one Server edit.",
                    server_apply_schema(),
                ),
                (
                    "workspace_user_detail",
                    "Read one User entry.",
                    user_detail_schema(),
                ),
                (
                    "workspace_user_apply",
                    "Apply one User edit.",
                    user_apply_schema(),
                ),
                (
                    "workspace_context_detail",
                    "Read one Context entry.",
                    context_detail_schema(),
                ),
                (
                    "workspace_context_apply",
                    "Apply one Context edit.",
                    context_apply_schema(),
                ),
                (
                    "workspace_undo",
                    "Undo one scoped edit.",
                    subject_tool_schema(),
                ),
                (
                    "workspace_redo",
                    "Redo one scoped edit.",
                    subject_tool_schema(),
                ),
            ]
            .into_iter()
            .map(|(name, description, schema)| Tool::new(name, description, Arc::new(schema)))
            .collect(),
        )))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _context: RequestContext<RoleServer>,
    ) -> Result<rmcp::model::CallToolResponse, rmcp::ErrorData> {
        self.call_tool_impl(request).await.map(Into::into)
    }
}

impl McpServer {
    async fn call_tool_impl(
        &self,
        request: CallToolRequestParams,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        match request.name.as_ref() {
            "workspace_list_files" => self.list_files().await,
            "workspace_read_file" => self.read_file(request.arguments).await,
            "workspace_reveal_file" => self.reveal_file(request.arguments).await,
            "workspace_create_file" => self.create_file(request.arguments).await,
            "workspace_replace_file" => self.replace_file(request.arguments).await,
            "workspace_server_detail" => self.server_detail(request.arguments).await,
            "workspace_server_apply" => self.server_apply(request.arguments).await,
            "workspace_user_detail" => self.user_detail(request.arguments).await,
            "workspace_user_apply" => self.user_apply(request.arguments).await,
            "workspace_context_detail" => self.context_detail(request.arguments).await,
            "workspace_context_apply" => self.context_apply(request.arguments).await,
            "workspace_undo" => self.context_history(request.arguments, false).await,
            "workspace_redo" => self.context_history(request.arguments, true).await,
            _ => Err(rmcp::ErrorData::invalid_params(
                "unsupported MCP tool",
                None,
            )),
        }
    }

    async fn list_files(&self) -> Result<CallToolResult, rmcp::ErrorData> {
        let submission = self.submission.as_ref().ok_or_else(internal_error)?;
        let snapshot = submission.cache().snapshot();
        let files = snapshot
            .projection
            .documents
            .iter()
            .map(|document| ListedFile {
                id: DocumentIdDto::from(document.id),
                revision: document.revision.value().to_string(),
                display_name: document.display_name.clone(),
                origin: match document.origin {
                    kubesmith_app::workspace::DocumentOrigin::Disk { .. } => "disk",
                    kubesmith_app::workspace::DocumentOrigin::Uploaded { .. } => "uploaded",
                    kubesmith_app::workspace::DocumentOrigin::Pasted => "pasted",
                    kubesmith_app::workspace::DocumentOrigin::New => "new",
                },
                errors: document.diagnostics.errors,
                warnings: document.diagnostics.warnings,
                folder_id: document
                    .target
                    .as_deref()
                    .and_then(|path| self.register_folder(path)),
            })
            .collect::<Vec<_>>();
        Ok(CallToolResult::structured(json!({
            "workspaceId": snapshot.projection.workspace_id.token(),
            "status": startup_status(&snapshot.startup),
            "files": files,
        })))
    }

    fn register_folder(&self, target: &Path) -> Option<String> {
        let parent = target.parent()?.to_path_buf();
        let mut folders = self.folders.lock().ok()?;
        if let Some(folder) = folders.iter().find(|folder| folder.path == parent) {
            return Some(folder.id.clone());
        }
        let id = format!("folder-{}", folders.len() + 1);
        folders.push(ReviewedFolder {
            id: id.clone(),
            path: parent,
        });
        Some(id)
    }

    async fn read_file(
        &self,
        arguments: Option<JsonObject>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let args: ReadFileArgs = parse_args(arguments)?;
        if args.max_bytes == Some(0) {
            return Err(rmcp::ErrorData::invalid_params(
                "invalid MCP byte limit",
                None,
            ));
        }
        let limit = args.max_bytes.unwrap_or(MCP_READ_LIMIT).min(MCP_READ_LIMIT);
        let (id, revision) = self.resolve_document(&args.document_id, &args.revision)?;
        let response = self
            .submit(OwnerRequest::Export {
                id,
                revision,
                redacted: true,
                allow_errors: true,
                now: UnixTime::from(SystemTime::now()),
            })
            .await?;
        let OwnerResponse::Export(exported) = response else {
            return Err(internal_error());
        };
        if exported.text().len() > limit {
            return Ok(CallToolResult::structured_error(json!({
                "kind": "size-limit",
                "message": "workspace read exceeds the MCP byte limit",
            })));
        }
        Ok(CallToolResult::structured(json!({
            "documentId": args.document_id,
            "revision": revision.value().to_string(),
            "text": exported.text(),
            "diagnostics": diagnostic_counts(&exported.diagnostics),
        })))
    }

    async fn reveal_file(
        &self,
        arguments: Option<JsonObject>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let args: RevealFileArgs = parse_args(arguments)?;
        let location_index = bounded_index(args.location_index)?;
        let (id, revision) = self.resolve_document(&args.document_id, &args.revision)?;
        let locations = self
            .submit(OwnerRequest::Locations { id, revision })
            .await?;
        let OwnerResponse::Locations(locations) = locations else {
            return Err(internal_error());
        };
        let Some(location) = locations.into_iter().nth(location_index) else {
            return Ok(CallToolResult::structured_error(json!({
                "kind": "invalid-secret-location",
                "message": "the selected secret address is unavailable",
            })));
        };
        let response = self
            .submit(OwnerRequest::Reveal {
                id,
                revision,
                location,
            })
            .await?;
        let OwnerResponse::Revealed(value) = response else {
            return Err(internal_error());
        };
        Ok(CallToolResult::structured(json!({
            "documentId": args.document_id,
            "revision": revision.value().to_string(),
            "value": value.value(),
        })))
    }

    async fn create_file(
        &self,
        arguments: Option<JsonObject>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let args: CreateFileArgs = parse_args(arguments)?;
        validate_content(&args.text)?;
        kubesmith_core::model::Kubeconfig::parse(&args.text)
            .map_err(|_| rmcp::ErrorData::invalid_params("invalid kubeconfig content", None))?;
        let name = safe_basename(&args.name)?;
        let now = UnixTime::from(SystemTime::now());
        let (storage, target) = match args.storage.as_str() {
            "memory" => ("memory", None),
            "disk" => {
                let folder_id = args.folder_id.as_deref().ok_or_else(|| {
                    rmcp::ErrorData::invalid_params("reviewed folder is required", None)
                })?;
                let folder = self
                    .folders
                    .lock()
                    .map_err(|_| internal_error())?
                    .iter()
                    .find(|folder| folder.id == folder_id)
                    .map(|folder| folder.path.clone())
                    .ok_or_else(|| {
                        rmcp::ErrorData::invalid_params("unknown reviewed folder", None)
                    })?;
                if !folder.is_dir()
                    || std::fs::symlink_metadata(&folder).is_ok_and(|m| m.file_type().is_symlink())
                {
                    return Err(rmcp::ErrorData::invalid_params(
                        "reviewed folder is unavailable",
                        None,
                    ));
                }
                let target = folder.join(name);
                if target.exists() || std::fs::symlink_metadata(&target).is_ok() {
                    return Err(rmcp::ErrorData::invalid_params(
                        "destination is already in use",
                        None,
                    ));
                }
                ("disk", Some(target))
            }
            _ => {
                return Err(rmcp::ErrorData::invalid_params(
                    "invalid storage choice",
                    None,
                ));
            }
        };
        let response = self
            .submit(OwnerRequest::Paste {
                name: name.to_owned(),
                text: args.text,
                now,
            })
            .await?;
        let OwnerResponse::Document(id) = response else {
            return Err(internal_error());
        };
        if let Some(target) = target {
            let revision = self.current_revision(id)?;
            let options = SaveOptions {
                allow_errors: false,
                now,
                backup_time: kubesmith_app::workspace::local_time(now)
                    .map_err(|_| internal_error())?,
            };
            if let Err(error) = self
                .submit(OwnerRequest::SaveAs {
                    id,
                    revision,
                    path: target,
                    options,
                })
                .await
            {
                let _ = self
                    .submit(OwnerRequest::Close {
                        id,
                        revision,
                        discard: true,
                    })
                    .await;
                return Err(error);
            }
        }
        Ok(CallToolResult::structured(
            self.document_result(id, storage)?,
        ))
    }

    async fn replace_file(
        &self,
        arguments: Option<JsonObject>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let args: ReplaceFileArgs = parse_args(arguments)?;
        validate_content(&args.text)?;
        let (id, revision) = self.resolve_document(&args.document_id, &args.revision)?;
        if kubesmith_core::model::Kubeconfig::parse(&args.text).is_err() {
            return Ok(CallToolResult::structured_error(json!({
                "kind": "invalid-yaml",
                "message": "replacement content is not valid YAML",
                "diagnostics": {"errors": 1, "warnings": 0},
            })));
        }
        let subject = FileSubject { id, revision };
        let review = match self
            .submit(OwnerRequest::Yaml(YamlRequest {
                subject,
                operation: YamlOperation::Review {
                    text: args.text.clone(),
                    language: kubesmith_core::schema::Language::En,
                },
            }))
            .await
        {
            Ok(response) => response,
            Err(_) => {
                return Ok(CallToolResult::structured_error(json!({
                    "kind": "validation",
                    "message": "replacement content was rejected",
                    "diagnostics": {"errors": 1, "warnings": 0},
                })));
            }
        };
        let OwnerResponse::Yaml(YamlResponse::Review(review)) = review else {
            return Err(internal_error());
        };
        if review.error_count > 0 {
            return Ok(CallToolResult::structured_error(json!({
                "kind": "validation",
                "message": "replacement content failed validation",
                "diagnostics": {
                    "errors": review.error_count.min(1000),
                    "warnings": review.problems.len().saturating_sub(review.error_count).min(1000),
                },
            })));
        }
        let applied = match self
            .submit(OwnerRequest::Yaml(YamlRequest {
                subject,
                operation: YamlOperation::Apply {
                    text: args.text,
                    digest: Some(review.digest),
                },
            }))
            .await
        {
            Ok(response) => response,
            Err(_) => {
                return Ok(CallToolResult::structured_error(json!({
                    "kind": "validation",
                    "message": "replacement content was not accepted",
                    "diagnostics": {"errors": 1, "warnings": 0},
                })));
            }
        };
        let OwnerResponse::Yaml(YamlResponse::Applied(applied)) = applied else {
            return Err(internal_error());
        };
        Ok(CallToolResult::structured(json!({
            "documentId": args.document_id,
            "revision": applied.revision.value().to_string(),
            "changed": applied.changed,
        })))
    }

    async fn server_detail(
        &self,
        arguments: Option<JsonObject>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let args: ClusterDetailArgs = parse_args(arguments)?;
        let (id, revision) = self.resolve_document(&args.subject.id, &args.subject.revision)?;
        let index = valid_cluster_entry(&args.subject, &args.entry)?;
        let response = match self
            .submit(OwnerRequest::Cluster(ClusterRequest {
                subject: FileSubject { id, revision },
                mode: self.workspace_mode(),
                operation: ClusterOperation::Detail(index),
            }))
            .await
        {
            Ok(response) => response,
            Err(_) => {
                return Ok(CallToolResult::structured_error(json!({
                    "kind": "invalid-entry",
                    "message": "server entry is unavailable",
                })));
            }
        };
        let OwnerResponse::Cluster(response) = response else {
            return Err(internal_error());
        };
        let detail = project_cluster_detail(response, kubesmith_core::schema::Language::En)
            .ok_or_else(internal_error)?;
        let mut detail = serde_json::to_value(detail).map_err(|_| internal_error())?;
        if let Some(fields) = detail.as_object_mut()
            && fields
                .get("certificateAuthority")
                .and_then(Value::as_object)
                .and_then(|value| value.get("kind"))
                .is_some_and(|kind| kind == "present")
        {
            fields.insert(
                "certificateAuthority".to_owned(),
                json!({"kind": "protected"}),
            );
        }
        Ok(CallToolResult::structured(detail))
    }

    async fn server_apply(
        &self,
        arguments: Option<JsonObject>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let args: ClusterApplyArgs = parse_args(arguments)?;
        let (id, revision) = self.resolve_document(&args.subject.id, &args.subject.revision)?;
        let target = match &args.target {
            ClusterTargetDto::New {} => kubesmith_core::cluster_editor::Target::New,
            ClusterTargetDto::Existing { entry } => {
                kubesmith_core::cluster_editor::Target::Existing(valid_cluster_entry(
                    &args.subject,
                    entry,
                )?)
            }
        };
        let response = match self
            .submit(OwnerRequest::Cluster(ClusterRequest {
                subject: FileSubject { id, revision },
                mode: self.workspace_mode(),
                operation: ClusterOperation::Apply {
                    target,
                    draft: Box::new(args.draft.into()),
                    confirmation: args.confirmation.map(Into::into),
                },
            }))
            .await
        {
            Ok(response) => response,
            Err(_) => {
                return Ok(CallToolResult::structured_error(json!({
                    "kind": "validation",
                    "message": "server change was not accepted",
                })));
            }
        };
        let OwnerResponse::Cluster(response) = response else {
            return Err(internal_error());
        };
        let applied = project_cluster_apply(response, kubesmith_core::schema::Language::En)
            .ok_or_else(internal_error)?;
        Ok(CallToolResult::structured(
            serde_json::to_value(applied).map_err(|_| internal_error())?,
        ))
    }

    async fn user_detail(
        &self,
        arguments: Option<JsonObject>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let args: UserDetailArgs = parse_args(arguments)?;
        let (id, revision) = self.resolve_document(&args.subject.id, &args.subject.revision)?;
        let index = valid_user_entry(&args.subject, &args.entry)?;
        let response = match self
            .submit(OwnerRequest::User(UserRequest {
                subject: FileSubject { id, revision },
                mode: self.workspace_mode(),
                operation: UserOperation::Detail(index),
            }))
            .await
        {
            Ok(response) => response,
            Err(_) => {
                return Ok(CallToolResult::structured_error(json!({
                    "kind": "invalid-entry",
                    "message": "user entry is unavailable",
                })));
            }
        };
        let OwnerResponse::User(response) = response else {
            return Err(internal_error());
        };
        let detail = project_user_detail(response, kubesmith_core::schema::Language::En)
            .ok_or_else(internal_error)?;
        Ok(CallToolResult::structured(
            serde_json::to_value(detail).map_err(|_| internal_error())?,
        ))
    }

    async fn user_apply(
        &self,
        arguments: Option<JsonObject>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let args: UserApplyArgs = parse_args(arguments)?;
        let (id, revision) = self.resolve_document(&args.subject.id, &args.subject.revision)?;
        let target = match &args.target {
            UserTargetDto::New {} => kubesmith_core::user_editor::Target::New,
            UserTargetDto::Existing { entry } => kubesmith_core::user_editor::Target::Existing(
                valid_user_entry(&args.subject, entry)?,
            ),
        };
        let response = match self
            .submit(OwnerRequest::User(UserRequest {
                subject: FileSubject { id, revision },
                mode: self.workspace_mode(),
                operation: UserOperation::Apply {
                    target,
                    draft: Box::new(args.draft.into()),
                    confirmation: args.confirmation.map(Into::into),
                },
            }))
            .await
        {
            Ok(response) => response,
            Err(_) => {
                return Ok(CallToolResult::structured_error(json!({
                    "kind": "validation",
                    "message": "user change was not accepted",
                })));
            }
        };
        let OwnerResponse::User(response) = response else {
            return Err(internal_error());
        };
        let applied = project_user_apply(response, kubesmith_core::schema::Language::En)
            .ok_or_else(internal_error)?;
        Ok(CallToolResult::structured(
            serde_json::to_value(applied).map_err(|_| internal_error())?,
        ))
    }

    async fn context_detail(
        &self,
        arguments: Option<JsonObject>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let args: ContextEntryArgs = parse_args(arguments)?;
        let (id, revision) = self.resolve_document(&args.subject.id, &args.subject.revision)?;
        let index = valid_context_entry(&args.subject, &args.entry)?;
        let response = self
            .submit(OwnerRequest::ContextEdit(Box::new(ContextRequest {
                subject: FileSubject { id, revision },
                mode: self.workspace_mode(),
                operation: ContextOperation::Detail(index_to_entry(
                    id,
                    revision,
                    kubesmith_core::model::EntryKind::Context,
                    index,
                )),
            })))
            .await
            .map_err(|_| rmcp::ErrorData::invalid_params("context entry is unavailable", None))?;
        let OwnerResponse::ContextEdit(response) = response else {
            return Err(internal_error());
        };
        let detail = project_context_detail(response, kubesmith_core::schema::Language::En)
            .ok_or_else(internal_error)?;
        Ok(CallToolResult::structured(
            serde_json::to_value(detail).map_err(|_| internal_error())?,
        ))
    }

    async fn context_apply(
        &self,
        arguments: Option<JsonObject>,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let args: ContextApplyArgs = parse_args(arguments)?;
        let (id, revision) = self.resolve_document(&args.subject.id, &args.subject.revision)?;
        let target = match args.target {
            ContextTargetDto::New {} => None,
            ContextTargetDto::Existing { entry } => Some(index_to_entry(
                id,
                revision,
                kubesmith_core::model::EntryKind::Context,
                valid_context_entry(&args.subject, &entry)?,
            )),
        };
        let resolve_reference = |entry: EntryIdDto, kind| -> Result<_, rmcp::ErrorData> {
            Ok(index_to_entry(
                id,
                revision,
                kind,
                valid_entry_kind(&args.subject, &entry, kind)?,
            ))
        };
        let draft = args.draft;
        let context_draft = ContextDraft {
            name: draft.name,
            server: draft
                .server
                .map(|entry| resolve_reference(entry, kubesmith_core::model::EntryKind::Cluster))
                .transpose()?,
            user: draft
                .user
                .map(|entry| resolve_reference(entry, kubesmith_core::model::EntryKind::User))
                .transpose()?,
            namespace: match draft.namespace {
                ContextNamespaceDto::Keep {} => ContextNamespace::Keep,
                ContextNamespaceDto::Set { value } => ContextNamespace::Set(value),
                ContextNamespaceDto::Remove {} => ContextNamespace::Remove,
            },
        };
        let response = self
            .submit(OwnerRequest::ContextEdit(Box::new(ContextRequest {
                subject: FileSubject { id, revision },
                mode: self.workspace_mode(),
                operation: ContextOperation::Apply {
                    target,
                    draft: context_draft,
                },
            })))
            .await
            .map_err(|_| {
                rmcp::ErrorData::invalid_params("context change was not accepted", None)
            })?;
        let OwnerResponse::ContextEdit(response) = response else {
            return Err(internal_error());
        };
        let applied = project_context_apply(response, kubesmith_core::schema::Language::En)
            .ok_or_else(internal_error)?;
        Ok(CallToolResult::structured(
            serde_json::to_value(applied).map_err(|_| internal_error())?,
        ))
    }

    async fn context_history(
        &self,
        arguments: Option<JsonObject>,
        redo: bool,
    ) -> Result<CallToolResult, rmcp::ErrorData> {
        let args: ContextSubjectArgs = parse_args(arguments)?;
        let (id, revision) = self.resolve_document(&args.subject.id, &args.subject.revision)?;
        let response = self
            .submit(OwnerRequest::ContextEdit(Box::new(ContextRequest {
                subject: FileSubject { id, revision },
                mode: self.workspace_mode(),
                operation: if redo {
                    ContextOperation::Redo
                } else {
                    ContextOperation::Undo
                },
            })))
            .await
            .map_err(|_| {
                rmcp::ErrorData::invalid_params("context history request was refused", None)
            })?;
        let OwnerResponse::ContextEdit(response) = response else {
            return Err(internal_error());
        };
        let history = project_context_history(response, kubesmith_core::schema::Language::En)
            .ok_or_else(internal_error)?;
        Ok(CallToolResult::structured(
            serde_json::to_value(history).map_err(|_| internal_error())?,
        ))
    }

    fn workspace_mode(&self) -> WorkspaceMode {
        self.submission
            .as_ref()
            .map(|submission| submission.cache().snapshot().projection.mode)
            .unwrap_or(WorkspaceMode::Local)
    }

    fn current_revision(&self, id: DocumentId) -> Result<DocumentRevision, rmcp::ErrorData> {
        let snapshot = self
            .submission
            .as_ref()
            .ok_or_else(internal_error)?
            .cache()
            .snapshot();
        snapshot
            .projection
            .documents
            .iter()
            .find(|document| document.id == id)
            .map(|document| document.revision)
            .ok_or_else(|| rmcp::ErrorData::invalid_params("unknown document identity", None))
    }

    fn document_result(&self, id: DocumentId, storage: &str) -> Result<Value, rmcp::ErrorData> {
        let snapshot = self
            .submission
            .as_ref()
            .ok_or_else(internal_error)?
            .cache()
            .snapshot();
        let document = snapshot
            .projection
            .documents
            .iter()
            .find(|document| document.id == id)
            .ok_or_else(|| rmcp::ErrorData::invalid_params("unknown document identity", None))?;
        Ok(json!({
            "documentId": DocumentIdDto::from(id),
            "revision": document.revision.value().to_string(),
            "displayName": document.display_name,
            "storage": storage,
        }))
    }

    fn resolve_document(
        &self,
        requested: &DocumentIdDto,
        revision: &str,
    ) -> Result<(DocumentId, DocumentRevision), rmcp::ErrorData> {
        let sequence = requested
            .sequence
            .parse::<u64>()
            .map_err(|_| rmcp::ErrorData::invalid_params("invalid document identity", None))?;
        let revision = revision
            .parse::<u64>()
            .map_err(|_| rmcp::ErrorData::invalid_params("invalid document revision", None))?;
        let submission = self.submission.as_ref().ok_or_else(internal_error)?;
        let snapshot = submission.cache().snapshot();
        let document = snapshot.projection.documents.iter().find(|document| {
            document.id.workspace().token() == requested.workspace_id
                && document.id.sequence() == sequence
        });
        let Some(document) = document else {
            return Err(rmcp::ErrorData::invalid_params(
                "unknown document identity",
                None,
            ));
        };
        if document.revision.value() != revision {
            return Err(rmcp::ErrorData::invalid_params(
                "stale document revision",
                None,
            ));
        }
        Ok((document.id, DocumentRevision::from_value(revision)))
    }

    async fn submit(&self, request: OwnerRequest) -> Result<OwnerResponse, rmcp::ErrorData> {
        let submission = self.submission.as_ref().ok_or_else(internal_error)?;
        let receiver = submission
            .submit(request)
            .map_err(|_| rmcp::ErrorData::internal_error("workspace request was refused", None))?;
        tokio::task::spawn_blocking(move || receiver.recv_timeout(MCP_OWNER_TIMEOUT))
            .await
            .map_err(|_| internal_error())?
            .map_err(|error| match error {
                std::sync::mpsc::RecvTimeoutError::Timeout => rmcp::ErrorData::internal_error(
                    "workspace request is still pending",
                    Some(json!({"kind": "pending"})),
                ),
                std::sync::mpsc::RecvTimeoutError::Disconnected => {
                    rmcp::ErrorData::internal_error("workspace request was cancelled", None)
                }
            })?
            .map_err(|_| rmcp::ErrorData::internal_error("workspace request failed", None))
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReadFileArgs {
    document_id: DocumentIdDto,
    revision: String,
    max_bytes: Option<usize>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RevealFileArgs {
    document_id: DocumentIdDto,
    revision: String,
    location_index: usize,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct CreateFileArgs {
    name: String,
    text: String,
    storage: String,
    folder_id: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ReplaceFileArgs {
    document_id: DocumentIdDto,
    revision: String,
    text: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ListedFile {
    id: DocumentIdDto,
    revision: String,
    display_name: String,
    origin: &'static str,
    errors: usize,
    warnings: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    folder_id: Option<String>,
}

fn empty_schema() -> JsonObject {
    schema(&[], &[])
}

fn list_schema() -> JsonObject {
    empty_schema()
}

fn read_schema() -> JsonObject {
    schema(
        &[
            ("documentId", document_id_schema()),
            ("revision", json!({"type": "string"})),
            ("maxBytes", json!({"type": "integer", "minimum": 1})),
        ],
        &["documentId", "revision"],
    )
}

fn reveal_schema() -> JsonObject {
    schema(
        &[
            ("documentId", document_id_schema()),
            ("revision", json!({"type": "string"})),
            ("locationIndex", json!({"type": "integer", "minimum": 0})),
        ],
        &["documentId", "revision", "locationIndex"],
    )
}

fn create_schema() -> JsonObject {
    schema(
        &[
            (
                "name",
                json!({"type": "string", "minLength": 1, "maxLength": 255}),
            ),
            (
                "text",
                json!({"type": "string", "minLength": 1, "maxLength": MCP_WRITE_LIMIT}),
            ),
            (
                "storage",
                json!({"type": "string", "enum": ["memory", "disk"]}),
            ),
            ("folderId", json!({"type": "string", "minLength": 1})),
        ],
        &["name", "text", "storage"],
    )
}

fn replace_schema() -> JsonObject {
    schema(
        &[
            ("documentId", document_id_schema()),
            ("revision", json!({"type": "string"})),
            (
                "text",
                json!({"type": "string", "minLength": 1, "maxLength": MCP_WRITE_LIMIT}),
            ),
        ],
        &["documentId", "revision", "text"],
    )
}

fn subject_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "id": document_id_schema(),
            "revision": {"type": "string"}
        },
        "required": ["id", "revision"],
        "additionalProperties": false
    })
}

fn entry_schema() -> Value {
    entry_schema_for("cluster")
}

fn entry_schema_for(kind: &str) -> Value {
    json!({
        "type": "object",
        "properties": {
            "workspaceId": {"type": "string"},
            "documentId": document_id_schema(),
            "revision": {"type": "string"},
            "kind": {"const": kind},
            "index": {"type": "integer", "minimum": 0}
        },
        "required": ["workspaceId", "documentId", "revision", "kind", "index"],
        "additionalProperties": false
    })
}

fn server_detail_schema() -> JsonObject {
    schema(
        &[("subject", subject_schema()), ("entry", entry_schema())],
        &["subject", "entry"],
    )
}

fn user_entry_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "workspaceId": {"type": "string"},
            "documentId": document_id_schema(),
            "revision": {"type": "string"},
            "kind": {"const": "user"},
            "index": {"type": "integer", "minimum": 0}
        },
        "required": ["workspaceId", "documentId", "revision", "kind", "index"],
        "additionalProperties": false
    })
}

fn user_detail_schema() -> JsonObject {
    schema(
        &[
            ("subject", subject_schema()),
            ("entry", user_entry_schema()),
        ],
        &["subject", "entry"],
    )
}

fn user_apply_schema() -> JsonObject {
    let change = json!({
        "type": "object",
        "properties": {"kind": {"type": "string", "enum": ["keep", "set", "remove"]}, "value": {}},
        "required": ["kind"],
        "additionalProperties": false
    });
    let draft = json!({
        "type": "object",
        "properties": {
            "text": {"type": "array", "items": {"type": "object"}},
            "certificateData": change,
            "keyData": change,
            "provideClusterInfo": change,
            "arguments": change,
            "environment": change,
            "providerConfig": change,
            "groups": change,
            "userExtra": change,
            "clearExec": {"type": "boolean"},
            "clearProvider": {"type": "boolean"},
            "reviewModes": {"type": "boolean"},
            "preset": {"type": "object"}
        },
        "additionalProperties": false
    });
    schema(
        &[
            ("subject", subject_schema()),
            (
                "target",
                json!({
                    "type": "object",
                    "properties": {
                        "kind": {"type": "string", "enum": ["new", "existing"]},
                        "entry": user_entry_schema()
                    },
                    "required": ["kind"],
                    "additionalProperties": false
                }),
            ),
            ("draft", draft),
            ("confirmation", json!({"type": "object"})),
        ],
        &["subject", "target", "draft"],
    )
}

fn subject_tool_schema() -> JsonObject {
    schema(&[("subject", subject_schema())], &["subject"])
}

fn context_detail_schema() -> JsonObject {
    schema(
        &[
            ("subject", subject_schema()),
            ("entry", entry_schema_for("context")),
        ],
        &["subject", "entry"],
    )
}

fn context_apply_schema() -> JsonObject {
    schema(
        &[
            ("subject", subject_schema()),
            (
                "target",
                json!({
                    "type": "object",
                    "properties": {
                        "kind": {"type": "string", "enum": ["new", "existing"]},
                        "entry": entry_schema_for("context")
                    },
                    "required": ["kind"],
                    "additionalProperties": false
                }),
            ),
            (
                "draft",
                json!({
                    "type": "object",
                    "properties": {
                        "name": {"type": "string"},
                        "server": entry_schema_for("cluster"),
                        "user": entry_schema_for("user"),
                        "namespace": {
                            "type": "object",
                            "properties": {
                                "kind": {"type": "string", "enum": ["keep", "set", "remove"]},
                                "value": {"type": "string"}
                            },
                            "required": ["kind"],
                            "additionalProperties": false
                        }
                    },
                    "additionalProperties": false
                }),
            ),
        ],
        &["subject", "target", "draft"],
    )
}

fn server_apply_schema() -> JsonObject {
    let change = json!({
        "type": "object",
        "properties": {"kind": {"type": "string", "enum": ["keep", "set", "remove"]}, "value": {}},
        "required": ["kind"],
        "additionalProperties": false
    });
    let draft = json!({
        "type": "object",
        "properties": {
            "name": change,
            "server": change,
            "tlsServerName": change,
            "insecureSkipTlsVerify": change,
            "certificateAuthority": change,
            "certificateAuthorityData": change,
            "proxyUrl": change,
            "disableCompression": change
        },
        "additionalProperties": false
    });
    schema(
        &[
            ("subject", subject_schema()),
            (
                "target",
                json!({
                    "type": "object",
                    "properties": {
                        "kind": {"type": "string", "enum": ["new", "existing"]},
                        "entry": entry_schema()
                    },
                    "required": ["kind"],
                    "additionalProperties": false
                }),
            ),
            ("draft", draft),
            ("confirmation", json!({"type": "object"})),
        ],
        &["subject", "target", "draft"],
    )
}

fn document_id_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "workspaceId": {"type": "string"},
            "sequence": {"type": "string"}
        },
        "required": ["workspaceId", "sequence"],
        "additionalProperties": false
    })
}

fn valid_cluster_entry(
    subject: &FileSubjectDto,
    entry: &EntryIdDto,
) -> Result<usize, rmcp::ErrorData> {
    if entry.kind != EntryKindDto::Cluster
        || entry.workspace_id != subject.id.workspace_id
        || entry.document_id != subject.id
        || entry.revision != subject.revision
    {
        return Err(rmcp::ErrorData::invalid_params(
            "invalid server entry",
            None,
        ));
    }
    bounded_index(entry.index)
}

fn valid_user_entry(
    subject: &FileSubjectDto,
    entry: &EntryIdDto,
) -> Result<usize, rmcp::ErrorData> {
    if entry.kind != EntryKindDto::User
        || entry.workspace_id != subject.id.workspace_id
        || entry.document_id != subject.id
        || entry.revision != subject.revision
    {
        return Err(rmcp::ErrorData::invalid_params("invalid user entry", None));
    }
    bounded_index(entry.index)
}

fn valid_context_entry(
    subject: &FileSubjectDto,
    entry: &EntryIdDto,
) -> Result<usize, rmcp::ErrorData> {
    valid_entry_kind(subject, entry, kubesmith_core::model::EntryKind::Context)
}

fn valid_entry_kind(
    subject: &FileSubjectDto,
    entry: &EntryIdDto,
    kind: kubesmith_core::model::EntryKind,
) -> Result<usize, rmcp::ErrorData> {
    if entry.kind != EntryKindDto::from(kind)
        || entry.workspace_id != subject.id.workspace_id
        || entry.document_id != subject.id
        || entry.revision != subject.revision
    {
        return Err(rmcp::ErrorData::invalid_params(
            "invalid context reference",
            None,
        ));
    }
    bounded_index(entry.index)
}

fn bounded_index(index: usize) -> Result<usize, rmcp::ErrorData> {
    if index > MCP_INDEX_LIMIT {
        return Err(rmcp::ErrorData::invalid_params(
            "MCP entry index is out of range",
            None,
        ));
    }
    Ok(index)
}

fn index_to_entry(
    id: DocumentId,
    revision: DocumentRevision,
    kind: kubesmith_core::model::EntryKind,
    index: usize,
) -> kubesmith_app::workspace::EntryId {
    kubesmith_app::workspace::EntryId {
        workspace: id.workspace(),
        document: id,
        revision,
        kind,
        index,
    }
}

fn schema(properties: &[(&str, Value)], required: &[&str]) -> JsonObject {
    let mut object = JsonObject::new();
    object.insert("type".to_owned(), json!("object"));
    object.insert(
        "properties".to_owned(),
        Value::Object(
            properties
                .iter()
                .map(|(key, value)| ((*key).to_owned(), value.clone()))
                .collect(),
        ),
    );
    object.insert("additionalProperties".to_owned(), json!(false));
    if !required.is_empty() {
        object.insert("required".to_owned(), json!(required));
    }
    object
}

fn parse_args<T: for<'de> Deserialize<'de>>(
    arguments: Option<JsonObject>,
) -> Result<T, rmcp::ErrorData> {
    let value = Value::Object(arguments.unwrap_or_default());
    validate_argument_tree(&value, 0)?;
    serde_json::from_value(value)
        .map_err(|_| rmcp::ErrorData::invalid_params("invalid MCP tool arguments", None))
}

fn validate_argument_tree(value: &Value, depth: usize) -> Result<(), rmcp::ErrorData> {
    if depth > MCP_ARGUMENT_DEPTH_LIMIT {
        return Err(rmcp::ErrorData::invalid_params(
            "MCP arguments are too deeply nested",
            None,
        ));
    }
    match value {
        Value::String(value) if value.len() > MCP_ARGUMENT_STRING_LIMIT => Err(
            rmcp::ErrorData::invalid_params("MCP argument string is too large", None),
        ),
        Value::Array(values) if values.len() > MCP_ARGUMENT_ITEMS_LIMIT => Err(
            rmcp::ErrorData::invalid_params("MCP argument list is too large", None),
        ),
        Value::Object(values) if values.len() > MCP_ARGUMENT_KEYS_LIMIT => Err(
            rmcp::ErrorData::invalid_params("MCP argument object has too many fields", None),
        ),
        Value::Array(values) => values
            .iter()
            .try_for_each(|value| validate_argument_tree(value, depth + 1)),
        Value::Object(values) => values
            .values()
            .try_for_each(|value| validate_argument_tree(value, depth + 1)),
        _ => Ok(()),
    }
}

fn validate_content(text: &str) -> Result<(), rmcp::ErrorData> {
    if text.is_empty() || text.len() > MCP_WRITE_LIMIT {
        return Err(rmcp::ErrorData::invalid_params(
            "invalid MCP content size",
            None,
        ));
    }
    Ok(())
}

fn safe_basename(name: &str) -> Result<&str, rmcp::ErrorData> {
    let path = Path::new(name);
    if name.is_empty()
        || name.len() > 255
        || name == "."
        || name == ".."
        || name.as_bytes().contains(&0)
        || name.contains('/')
        || name.contains('\\')
        || path.is_absolute()
        || !path
            .components()
            .all(|component| matches!(component, std::path::Component::Normal(_)))
    {
        return Err(rmcp::ErrorData::invalid_params(
            "invalid document name",
            None,
        ));
    }
    Ok(name)
}

fn internal_error() -> rmcp::ErrorData {
    rmcp::ErrorData::internal_error("workspace request failed", None)
}

fn diagnostic_counts(diagnostics: &[kubesmith_core::validation::Diagnostic]) -> Value {
    let mut errors = 0;
    let mut warnings = 0;
    for diagnostic in diagnostics {
        match diagnostic.severity {
            Severity::Error => errors += 1,
            Severity::Warning => warnings += 1,
            Severity::Info => {}
        }
    }
    json!({"errors": errors, "warnings": warnings})
}

fn startup_status(startup: &kubesmith_app::workspace::StartupState) -> &'static str {
    use kubesmith_app::workspace::StartupState;
    match startup {
        StartupState::Initializing => "initializing",
        StartupState::Loading => "loading",
        StartupState::AwaitingReconciliation => "reconciling",
        StartupState::Ready => "ready",
        StartupState::Incomplete(_) => "incomplete",
        StartupState::BrowserEmpty => "empty",
    }
}

/// Run the MCP stdio transport until the client closes stdin.
#[allow(dead_code)]
pub async fn serve_stdio(
    submission: WorkspaceSubmission,
    cancellation_token: CancellationToken,
) -> Result<(), String> {
    serve_stdio_with_registry(
        submission,
        cancellation_token,
        Arc::new(Mutex::new(Vec::new())),
    )
    .await
}

pub async fn serve_stdio_with_registry(
    submission: WorkspaceSubmission,
    cancellation_token: CancellationToken,
    folders: FolderRegistry,
) -> Result<(), String> {
    let service = McpServer::with_registry(Some(submission), folders)
        .serve_with_ct(rmcp::transport::stdio_pipes(), cancellation_token)
        .await
        .map_err(|error| format!("MCP stdio startup failed: {error}"))?;
    service
        .waiting()
        .await
        .map(|_| ())
        .map_err(|error| format!("MCP stdio service failed: {error}"))
}

/// Build the Streamable HTTP service for the dedicated MCP endpoint.
#[cfg(test)]
pub fn streamable_http_service(
    submission: Option<WorkspaceSubmission>,
    cancellation_token: CancellationToken,
    additional_hosts: &[String],
) -> StreamableHttpService<McpServer, LocalSessionManager> {
    streamable_http_service_with_registry(
        submission,
        cancellation_token,
        additional_hosts,
        Arc::new(Mutex::new(Vec::new())),
    )
}

pub fn streamable_http_service_with_registry(
    submission: Option<WorkspaceSubmission>,
    cancellation_token: CancellationToken,
    additional_hosts: &[String],
    folders: FolderRegistry,
) -> StreamableHttpService<McpServer, LocalSessionManager> {
    let mut allowed_hosts = vec![
        "localhost".to_owned(),
        "127.0.0.1".to_owned(),
        "::1".to_owned(),
    ];
    allowed_hosts.extend(additional_hosts.iter().cloned());
    let mut allowed_origins = vec![
        "http://localhost:*".to_owned(),
        "http://127.0.0.1:*".to_owned(),
        "http://[::1]:*".to_owned(),
    ];
    allowed_origins.extend(
        additional_hosts
            .iter()
            .map(|host| format!("http://{host}:*")),
    );
    let config = StreamableHttpServerConfig::default()
        .with_json_response(true)
        .with_sse_keep_alive(None)
        .with_allowed_hosts(allowed_hosts)
        .with_allowed_origins(allowed_origins)
        .enforce_origin_validation()
        .with_cancellation_token(cancellation_token);
    StreamableHttpService::new(
        move || {
            Ok(McpServer::with_registry(
                submission.clone(),
                folders.clone(),
            ))
        },
        Default::default(),
        config,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::body::{Body, to_bytes};
    use axum::http::{Request, StatusCode};
    use rmcp::ServerHandler;
    use tower::ServiceExt;

    #[test]
    fn server_advertises_tools_and_safe_identity() {
        let info = McpServer::default().get_info();
        assert!(info.capabilities.tools.is_some());
        assert_eq!(info.server_info.name, "kubesmith");
        assert_eq!(info.server_info.version, env!("CARGO_PKG_VERSION"));
        assert_eq!(
            info.instructions.as_deref(),
            Some("Use scoped kubeconfig workspace tools.")
        );
    }

    #[tokio::test]
    async fn streamable_http_initializes_and_lists_deterministic_tools() {
        let cancellation = CancellationToken::new();
        let app = Router::new().route_service(
            "/mcp",
            streamable_http_service(None, cancellation.clone(), &[]),
        );
        let initialize = Request::post("/mcp")
            .header("accept", "application/json, text/event-stream")
            .header("content-type", "application/json")
            .header("host", "127.0.0.1:8821")
            .header("mcp-protocol-version", "2025-11-25")
            .body(Body::from(
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"test","version":"0"}}}"#,
            ))
            .expect("initialize request");
        let response = app.clone().oneshot(initialize).await.expect("response");
        let status = response.status();
        let headers = response.headers().clone();
        let session = headers.get("mcp-session-id").cloned();
        let body = to_bytes(response.into_body(), 64 * 1024)
            .await
            .expect("initialize body");
        let text = String::from_utf8(body.to_vec()).expect("UTF-8 response");
        assert_eq!(status, StatusCode::OK, "{text}");
        assert!(session.is_some(), "headers: {headers:?}, body: {text}");
        assert!(text.contains("\"name\":\"kubesmith\""), "{text}");
        assert!(text.contains("\"tools\":{}"), "{text}");

        let list = Request::post("/mcp")
            .header("accept", "application/json, text/event-stream")
            .header("content-type", "application/json")
            .header("host", "127.0.0.1:8821")
            .header("mcp-protocol-version", "2025-11-25")
            .header("mcp-session-id", session.expect("session header"))
            .body(Body::from(
                r#"{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}"#,
            ))
            .expect("tools/list request");
        let response = app.oneshot(list).await.expect("response");
        let status = response.status();
        let body = to_bytes(response.into_body(), 256 * 1024)
            .await
            .expect("tools/list body");
        let text = String::from_utf8(body.to_vec()).expect("UTF-8 response");
        assert_eq!(status, StatusCode::OK, "{text}");
        let first = text.find("workspace_list_files").expect("first tool");
        let second = text.find("workspace_read_file").expect("second tool");
        assert!(first < second, "tools are deterministic: {text}");
        assert!(text.contains("workspace_redo"), "{text}");
        assert!(text.contains("maxBytes"), "read schema is bounded: {text}");
        assert!(
            text.contains("locationIndex"),
            "reveal schema is explicit: {text}"
        );
        cancellation.cancel();
    }

    #[tokio::test]
    async fn streamable_http_rejects_a_non_local_host_before_dispatch() {
        let cancellation = CancellationToken::new();
        let app = kubesmith_web::with_host_checks(
            &[],
            Router::new().route_service(
                "/mcp",
                streamable_http_service(None, cancellation.clone(), &[]),
            ),
        );
        let request = Request::post("/mcp")
            .header("accept", "application/json, text/event-stream")
            .header("content-type", "application/json")
            .header("host", "evil.example")
            .body(Body::from(
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
            ))
            .expect("request");
        let response = app.oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        cancellation.cancel();
    }

    #[tokio::test]
    async fn streamable_http_rejects_a_non_local_origin_before_dispatch() {
        let cancellation = CancellationToken::new();
        let app = kubesmith_web::with_host_checks(
            &[],
            Router::new().route_service(
                "/mcp",
                streamable_http_service(None, cancellation.clone(), &[]),
            ),
        );
        let request = Request::post("/mcp")
            .header("accept", "application/json, text/event-stream")
            .header("content-type", "application/json")
            .header("host", "127.0.0.1:8821")
            .header("origin", "https://evil.example")
            .body(Body::from(
                r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#,
            ))
            .expect("request");
        let response = app.oneshot(request).await.expect("response");
        assert_eq!(response.status(), StatusCode::FORBIDDEN);
        cancellation.cancel();
    }
}
