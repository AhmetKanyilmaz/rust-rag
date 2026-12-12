use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::MutexGuard;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::time::Duration;

use futures_util::StreamExt;
use rust_rag_application::{AnswerEvent, ChatTurn, Citation, RagAnswer, RagOptions, answer_stream};
use rust_rag_ingestion::{IngestionConfig, ingest_bytes, ingest_file};
use rust_rag_providers::native::{NativeEngine, NativeModelConfig, NativeStage};
use rust_rag_providers::{
    GenerationSettings, LlmProvider, OllamaProvider, ProviderConfig, ProviderKind,
    cancellation_token,
};
use rust_rag_retrieval::{
    ConversationHistory, DocumentListOptions, EmbeddingProvider, EmbeddingRuntime, IndexOutcome,
    IndexingOptions, LocalEmbeddingModel, ModelDownloadProgress as EmbeddingDownloadProgress,
    SearchOptions, Store, delete_model_cache, download_model_with_progress, embedding_models,
    model_has_integrity_manifest, model_is_downloaded, verify_model_integrity,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use sysinfo::System;
use tauri::{AppHandle, Emitter, State};
use tokio::runtime::Builder;
use url::Url;
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use crate::AppState;
use crate::settings::{self, DesktopSettings, SettingsResponse};

const INDEX_PROGRESS_EVENT: &str = "rust-rag://index-progress";
const CHAT_EVENT: &str = "rust-rag://chat";
const MODEL_DOWNLOAD_EVENT: &str = "rust-rag://model-download";
const MAX_FILES_PER_IMPORT: usize = 100;
const MAX_DOCUMENT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_QUESTION_CHARS: usize = 10_000;
const MAX_BACKUP_BYTES: u64 = 512 * 1024 * 1024;
const MAX_BACKUP_MANIFEST_BYTES: u64 = 64 * 1024 * 1024;
const MAX_BACKUP_DOCUMENTS: usize = 1_000;
const MAX_BACKUP_CONVERSATIONS: usize = 1_000;
const MAX_BACKUP_MESSAGES: usize = 10_000;
static NEXT_REQUEST_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentSummary {
    pub document_id: String,
    pub filename: String,
    pub file_type: String,
    pub file_hash: String,
    pub chunk_count: usize,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceSummary {
    pub id: String,
    pub name: String,
    pub created_at: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceDocumentSummary {
    pub document_id: String,
    pub filename: String,
    pub file_type: String,
    pub file_hash: String,
    pub chunk_count: usize,
    pub file_size: u64,
    pub source_available: bool,
    pub imported_at: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationSummary {
    pub id: String,
    pub workspace_id: String,
    pub title: String,
    pub created_at: String,
    pub updated_at: String,
    pub message_count: usize,
}

impl From<rust_rag_retrieval::ConversationSummary> for ConversationSummary {
    fn from(summary: rust_rag_retrieval::ConversationSummary) -> Self {
        Self {
            id: summary.id,
            workspace_id: summary.workspace_id,
            title: summary.title,
            created_at: summary.created_at,
            updated_at: summary.updated_at,
            message_count: summary.message_count,
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConversationMessage {
    pub id: String,
    pub conversation_id: String,
    pub position: usize,
    pub role: String,
    pub content: String,
    pub status: String,
    pub citations: Vec<CitationPayload>,
    pub insufficient_evidence: bool,
    pub error: Option<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WorkspaceDocumentListRequest {
    workspace_id: String,
    query: Option<String>,
    file_type: Option<String>,
    sort_by: String,
    descending: bool,
    limit: usize,
    offset: usize,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct WorkspaceBackupManifest {
    format_version: u32,
    workspace_name: String,
    documents: Vec<BackupDocument>,
    conversations: Vec<BackupConversation>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BackupDocument {
    document_id: String,
    filename: String,
    file_type: String,
    file_hash: String,
    file_size: u64,
    archive_path: String,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BackupConversation {
    id: String,
    title: String,
    created_at: String,
    updated_at: String,
    messages: Vec<ConversationMessage>,
}
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmbeddingModelStatus {
    pub id: String,
    pub dimensions: usize,
    pub description: String,
    pub recommended: bool,
    pub downloaded: bool,
    pub integrity_manifest_available: bool,
    pub selected: bool,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemOverview {
    pub total_memory_bytes: u64,
    pub available_memory_bytes: u64,
    pub available_disk_bytes: Option<u64>,
    pub cpu_cores: usize,
    pub ollama_installed: bool,
    pub ollama_version: Option<String>,
    pub ollama_running: bool,
    pub ollama_error: Option<String>,
    pub installed_models: Vec<LocalModelInfo>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all(serialize = "camelCase", deserialize = "snake_case"))]
pub struct LocalModelInfo {
    pub name: String,
    pub model: String,
    pub size: u64,
    pub digest: String,
    pub modified_at: String,
    #[serde(default)]
    pub details: LocalModelDetails,
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all(serialize = "camelCase", deserialize = "snake_case"))]
#[serde(default)]
pub struct LocalModelDetails {
    pub parent_model: String,
    pub format: String,
    pub family: String,
    pub families: Option<Vec<String>>,
    pub parameter_size: String,
    pub quantization_level: String,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelDownloadEvent {
    pub request_id: String,
    pub model_id: String,
    pub status: String,
    pub completed_bytes: Option<u64>,
    pub total_bytes: Option<u64>,
    pub asset: Option<String>,
}

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum IndexStatus {
    Indexing,
    Indexed,
    AlreadyIndexed,
    Reindexed,
    Failed,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexFileResult {
    pub filename: String,
    pub document_id: Option<String>,
    pub chunks: usize,
    pub status: IndexStatus,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct IndexProgress {
    request_id: String,
    filename: String,
    completed: usize,
    total: usize,
    status: IndexStatus,
    error: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatRequest {
    pub generation_id: String,
    pub workspace_id: String,
    pub conversation_id: String,
    pub user_message_id: String,
    pub assistant_message_id: String,
    pub edit_message_id: Option<String>,
    pub question: String,
    pub confirm_remote: bool,
    pub model: String,
    pub provider: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct ChatEvent {
    generation_id: String,
    kind: &'static str,
    text: Option<String>,
    answer: Option<RagAnswerPayload>,
    error: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct RagAnswerPayload {
    answer: String,
    citations: Vec<CitationPayload>,
    insufficient_evidence: bool,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CitationPayload {
    pub source_id: String,
    pub document_id: String,
    pub chunk_id: String,
    pub filename: String,
    pub page_number: Option<u32>,
    pub excerpt: String,
    #[serde(default = "citation_source_available")]
    pub source_available: bool,
}

impl From<RagAnswer> for RagAnswerPayload {
    fn from(answer: RagAnswer) -> Self {
        Self {
            answer: answer.answer,
            citations: answer
                .citations
                .into_iter()
                .map(|citation: Citation| CitationPayload {
                    source_id: citation.source_id,
                    document_id: citation.document_id,
                    chunk_id: citation.chunk_id,
                    filename: citation.filename,
                    page_number: citation.page_number,
                    excerpt: citation.excerpt,
                    source_available: true,
                })
                .collect(),
            insufficient_evidence: answer.insufficient_evidence,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DocumentPreviewChunk {
    pub chunk_id: String,
    pub page_number: Option<u32>,
    pub section_title: Option<String>,
    pub text: String,
}

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> Result<SettingsResponse, String> {
    let settings = settings_lock(&state)?.clone();
    let provider = settings.provider_kind()?;
    let (api_key_configured, credential_store_error) =
        tauri::async_runtime::spawn_blocking(move || credential_status(provider))
            .await
            .map_err(|_| "credential status worker failed".to_owned())?;
    Ok(SettingsResponse {
        settings,
        api_key_configured,
        credential_store_error,
    })
}

#[tauri::command]
pub async fn save_settings(
    state: State<'_, AppState>,
    settings: DesktopSettings,
    api_key: Option<String>,
) -> Result<SettingsResponse, String> {
    settings.validate()?;
    let provider = settings.provider_kind()?;
    if api_key.is_some() && provider.is_local() {
        return Err("local providers do not use a remote API key".to_owned());
    }
    let current_embedding_model = settings_lock(&state)?.embedding_model.clone();
    if current_embedding_model != settings.embedding_model {
        let requested_model = LocalEmbeddingModel::from_str(&settings.embedding_model)
            .map_err(|error| error.to_string())?;
        let database_path = state.database_path.clone();
        let requested_signature = requested_model.storage_id();
        tauri::async_runtime::spawn_blocking(move || {
            let store = Store::open(database_path).map_err(|error| error.to_string())?;
            let documents = store
                .list_documents()
                .map_err(|error| error.to_string())?;
            if !documents.is_empty()
                && store
                    .embedding_model_id()
                    .map_err(|error| error.to_string())?
                    .as_deref()
                    != Some(requested_signature.as_str())
            {
                return Err(
                    "the indexed documents use another embedding model; select the new model in the model library and confirm reindexing"
                        .to_owned(),
                );
            }
            Ok(())
        })
        .await
        .map_err(|_| "embedding compatibility check worker failed".to_owned())??;
    }
    let settings_path = state.settings_path.clone();
    let settings_to_save = settings.clone();
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(api_key) = api_key {
            settings::store_api_key(provider, &api_key)?;
        }
        settings::save(&settings_path, &settings_to_save)
    })
    .await
    .map_err(|_| "settings storage worker failed".to_owned())??;
    *settings_lock(&state)? = settings.clone();
    // Apply the persisted profile's embedding batch limit at runtime so the
    // choice survives restarts and takes effect on the next embedding call.
    let profile = settings.performance_profile()?;
    let custom = settings.custom_performance();
    let data_dir = state.data_dir.clone();
    if let Ok(batch_size) = tauri::async_runtime::spawn_blocking(move || {
        crate::hardware::embedding_batch_size_for_profile(&data_dir, profile, custom)
    })
    .await
    {
        state.set_embedding_batch_size(batch_size);
    }
    let (api_key_configured, credential_store_error) =
        tauri::async_runtime::spawn_blocking(move || credential_status(provider))
            .await
            .map_err(|_| "credential status worker failed".to_owned())?;
    Ok(SettingsResponse {
        settings,
        api_key_configured,
        credential_store_error,
    })
}

#[tauri::command]
pub async fn remove_api_key(state: State<'_, AppState>) -> Result<(), String> {
    let provider = settings_lock(&state)?.provider_kind()?;
    if provider.is_local() {
        return Err("local providers do not use a remote API key".to_owned());
    }
    tauri::async_runtime::spawn_blocking(move || settings::remove_api_key(provider))
        .await
        .map_err(|_| "credential removal worker failed".to_owned())?
}

#[tauri::command]
pub async fn list_documents(state: State<'_, AppState>) -> Result<Vec<DocumentSummary>, String> {
    let database_path = state.database_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let store = Store::open(database_path).map_err(|error| error.to_string())?;
        store
            .list_documents()
            .map(|documents| {
                documents
                    .into_iter()
                    .map(|document| DocumentSummary {
                        document_id: document.document_id,
                        filename: document.filename,
                        file_type: document.file_type,
                        file_hash: document.file_hash,
                        chunk_count: document.chunk_count,
                    })
                    .collect()
            })
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "document listing worker failed".to_owned())?
}

#[tauri::command]
pub async fn list_workspaces(state: State<'_, AppState>) -> Result<Vec<WorkspaceSummary>, String> {
    let database_path = state.database_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Store::open(database_path)
            .and_then(|store| store.list_workspaces())
            .map(|workspaces| {
                workspaces
                    .into_iter()
                    .map(|workspace| WorkspaceSummary {
                        id: workspace.id,
                        name: workspace.name,
                        created_at: workspace.created_at,
                    })
                    .collect()
            })
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "workspace listing worker failed".to_owned())?
}

#[tauri::command]
pub async fn create_workspace(
    state: State<'_, AppState>,
    workspace_id: String,
    name: String,
) -> Result<WorkspaceSummary, String> {
    validate_entity_id(&workspace_id, "workspace")?;
    let database_path = state.database_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Store::open(database_path)
            .and_then(|mut store| store.create_workspace(&workspace_id, &name))
            .map(|workspace| WorkspaceSummary {
                id: workspace.id,
                name: workspace.name,
                created_at: workspace.created_at,
            })
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "workspace creation worker failed".to_owned())?
}

#[tauri::command]
pub async fn rename_workspace(
    state: State<'_, AppState>,
    workspace_id: String,
    name: String,
) -> Result<(), String> {
    validate_entity_id(&workspace_id, "workspace")?;
    let database_path = state.database_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Store::open(database_path)
            .and_then(|mut store| store.rename_workspace(&workspace_id, &name))
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "workspace rename worker failed".to_owned())?
}

#[tauri::command]
pub async fn delete_workspace(
    state: State<'_, AppState>,
    workspace_id: String,
    confirm_delete: bool,
) -> Result<(), String> {
    validate_entity_id(&workspace_id, "workspace")?;
    if !confirm_delete {
        return Err("confirm workspace deletion before continuing".to_owned());
    }
    let database_path = state.database_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut store = Store::open(database_path).map_err(|error| error.to_string())?;
        if !store
            .delete_workspace(&workspace_id)
            .map_err(|error| error.to_string())?
        {
            return Err("workspace does not exist".to_owned());
        }
        Ok(())
    })
    .await
    .map_err(|_| "workspace deletion worker failed".to_owned())?
}

#[tauri::command]
pub async fn list_workspace_documents(
    state: State<'_, AppState>,
    request: WorkspaceDocumentListRequest,
) -> Result<Vec<WorkspaceDocumentSummary>, String> {
    let WorkspaceDocumentListRequest {
        workspace_id,
        query,
        file_type,
        sort_by,
        descending,
        limit,
        offset,
    } = request;
    validate_entity_id(&workspace_id, "workspace")?;
    if query
        .as_ref()
        .is_some_and(|value| value.chars().count() > 256)
    {
        return Err("document search query exceeds 256 characters".to_owned());
    }
    if file_type
        .as_ref()
        .is_some_and(|value| !matches!(value.as_str(), "pdf" | "docx" | "txt" | "md" | "markdown"))
    {
        return Err("document format filter is invalid".to_owned());
    }
    let database_path = state.database_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let store = Store::open(database_path).map_err(|error| error.to_string())?;
        store
            .list_documents_in_workspace(
                &workspace_id,
                DocumentListOptions {
                    query: query.as_deref(),
                    file_type: file_type.as_deref(),
                    sort_by: &sort_by,
                    descending,
                    limit,
                    offset,
                },
            )
            .map(|documents| {
                documents
                    .into_iter()
                    .map(|document| WorkspaceDocumentSummary {
                        source_available: document
                            .source_path
                            .as_deref()
                            .is_some_and(|path| Path::new(path).is_file()),
                        document_id: document.document_id,
                        filename: document.filename,
                        file_type: document.file_type,
                        file_hash: document.file_hash,
                        chunk_count: document.chunk_count,
                        file_size: document.file_size,
                        imported_at: document.imported_at,
                    })
                    .collect()
            })
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "workspace document listing worker failed".to_owned())?
}

#[tauri::command]
pub async fn remove_workspace_document(
    state: State<'_, AppState>,
    workspace_id: String,
    document_id: String,
    confirm_delete: bool,
) -> Result<(), String> {
    validate_entity_id(&workspace_id, "workspace")?;
    validate_document_id(&document_id)?;
    if !confirm_delete {
        return Err("confirm document removal before continuing".to_owned());
    }
    let database_path = state.database_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut store = Store::open(database_path).map_err(|error| error.to_string())?;
        if !store
            .remove_document_from_workspace(&workspace_id, &document_id)
            .map_err(|error| error.to_string())?
        {
            return Err("document does not exist in this workspace".to_owned());
        }
        Ok(())
    })
    .await
    .map_err(|_| "workspace document removal worker failed".to_owned())?
}

#[tauri::command]
pub async fn list_conversations(
    state: State<'_, AppState>,
    workspace_id: String,
    query: Option<String>,
    limit: usize,
    offset: usize,
) -> Result<Vec<ConversationSummary>, String> {
    validate_entity_id(&workspace_id, "workspace")?;
    if query
        .as_ref()
        .is_some_and(|value| value.chars().count() > 256)
    {
        return Err("conversation search query exceeds 256 characters".to_owned());
    }
    let database_path = state.database_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Store::open(database_path)
            .and_then(|store| {
                store.list_conversations(&workspace_id, query.as_deref(), limit, offset)
            })
            .map(|conversations| conversations.into_iter().map(Into::into).collect())
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "conversation listing worker failed".to_owned())?
}

#[tauri::command]
pub async fn create_conversation(
    state: State<'_, AppState>,
    workspace_id: String,
    conversation_id: String,
) -> Result<ConversationSummary, String> {
    validate_entity_id(&workspace_id, "workspace")?;
    validate_entity_id(&conversation_id, "conversation")?;
    let database_path = state.database_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Store::open(database_path)
            .and_then(|mut store| {
                store.create_conversation(&conversation_id, &workspace_id, "New conversation")
            })
            .map(Into::into)
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "conversation creation worker failed".to_owned())?
}

#[tauri::command]
pub async fn get_conversation_messages(
    state: State<'_, AppState>,
    workspace_id: String,
    conversation_id: String,
) -> Result<Vec<ConversationMessage>, String> {
    validate_entity_id(&workspace_id, "workspace")?;
    validate_entity_id(&conversation_id, "conversation")?;
    let database_path = state.database_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let store = Store::open(database_path).map_err(|error| error.to_string())?;
        conversation_message_payloads(&store, &workspace_id, &conversation_id)
    })
    .await
    .map_err(|_| "conversation message worker failed".to_owned())?
}

#[tauri::command]
pub async fn rename_conversation(
    state: State<'_, AppState>,
    workspace_id: String,
    conversation_id: String,
    title: String,
) -> Result<(), String> {
    validate_entity_id(&workspace_id, "workspace")?;
    validate_entity_id(&conversation_id, "conversation")?;
    let database_path = state.database_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Store::open(database_path)
            .and_then(|mut store| {
                store.rename_conversation(&workspace_id, &conversation_id, &title)
            })
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "conversation rename worker failed".to_owned())?
}

#[tauri::command]
pub async fn delete_conversation(
    state: State<'_, AppState>,
    workspace_id: String,
    conversation_id: String,
    confirm_delete: bool,
) -> Result<(), String> {
    validate_entity_id(&workspace_id, "workspace")?;
    validate_entity_id(&conversation_id, "conversation")?;
    if !confirm_delete {
        return Err("confirm conversation deletion before continuing".to_owned());
    }
    let database_path = state.database_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let mut store = Store::open(database_path).map_err(|error| error.to_string())?;
        if !store
            .delete_conversation(&workspace_id, &conversation_id)
            .map_err(|error| error.to_string())?
        {
            return Err("conversation does not exist in this workspace".to_owned());
        }
        Ok(())
    })
    .await
    .map_err(|_| "conversation deletion worker failed".to_owned())?
}

#[tauri::command]
pub async fn export_conversation(
    state: State<'_, AppState>,
    workspace_id: String,
    conversation_id: String,
    format: String,
) -> Result<String, String> {
    validate_entity_id(&workspace_id, "workspace")?;
    validate_entity_id(&conversation_id, "conversation")?;
    if !matches!(format.as_str(), "markdown" | "json") {
        return Err("conversation export format must be Markdown or JSON".to_owned());
    }
    let database_path = state.database_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let store = Store::open(database_path).map_err(|error| error.to_string())?;
        let conversation: ConversationSummary = store
            .conversation(&workspace_id, &conversation_id)
            .map_err(|error| error.to_string())?
            .into();
        let messages = conversation_message_payloads(&store, &workspace_id, &conversation_id)?;
        if format == "json" {
            let exported = serde_json::to_string_pretty(&serde_json::json!({
                "formatVersion": 1,
                "workspaceId": workspace_id,
                "conversation": conversation,
                "messages": messages,
            }))
            .map_err(|_| "conversation export could not be encoded".to_owned())?;
            if exported.len() > MAX_BACKUP_MANIFEST_BYTES as usize {
                return Err("conversation export exceeds the 64 MiB limit".to_owned());
            }
            return Ok(exported);
        }
        let mut markdown = format!("# {}\n\n", conversation.title);
        for message in messages {
            let heading = if message.role == "user" {
                "User"
            } else {
                "Assistant"
            };
            markdown.push_str(&format!("## {heading}\n\n{}\n\n", message.content));
            for citation in message.citations {
                let page = citation
                    .page_number
                    .map(|number| format!(" · page {number}"))
                    .unwrap_or_default();
                let availability = if citation.source_available {
                    ""
                } else {
                    " · source unavailable"
                };
                markdown.push_str(&format!(
                    "- [{}] {}{}{} — {}\n",
                    citation.source_id,
                    citation.filename,
                    page,
                    availability,
                    citation.excerpt.replace('\n', " ")
                ));
            }
            if message.status != "complete" && message.role == "assistant" {
                markdown.push_str(&format!("_Status: {}_\n", message.status));
            }
            markdown.push('\n');
        }
        if markdown.len() > MAX_BACKUP_MANIFEST_BYTES as usize {
            return Err("conversation export exceeds the 64 MiB limit".to_owned());
        }
        Ok(markdown)
    })
    .await
    .map_err(|_| "conversation export worker failed".to_owned())?
}

#[tauri::command]
pub fn write_export_file(path: String, contents: String, extension: String) -> Result<(), String> {
    if !matches!(extension.as_str(), "md" | "json") {
        return Err("export file extension is invalid".to_owned());
    }
    if contents.len() > MAX_BACKUP_MANIFEST_BYTES as usize {
        return Err("export exceeds the 64 MiB limit".to_owned());
    }
    let path = PathBuf::from(path);
    if path.extension().and_then(|value| value.to_str()) != Some(extension.as_str()) {
        return Err("export file must use the selected extension".to_owned());
    }
    write_user_selected_file(&path, contents.as_bytes())
}

#[tauri::command]
pub async fn backup_workspace(
    state: State<'_, AppState>,
    workspace_id: String,
    path: String,
) -> Result<(), String> {
    validate_entity_id(&workspace_id, "workspace")?;
    let database_path = state.database_path.clone();
    let path = PathBuf::from(path);
    tauri::async_runtime::spawn_blocking(move || {
        create_workspace_backup(&database_path, &workspace_id, &path)
    })
    .await
    .map_err(|_| "workspace backup worker failed".to_owned())?
}

#[tauri::command]
pub async fn restore_workspace(
    state: State<'_, AppState>,
    workspace_id: String,
    name: String,
    path: String,
) -> Result<WorkspaceSummary, String> {
    validate_entity_id(&workspace_id, "workspace")?;
    let data_dir = state.data_dir.clone();
    let database_path = state.database_path.clone();
    let settings = settings_lock(&state)?.clone();
    let embedding_model = settings.embedding_kind()?;
    let runtime = Arc::clone(&state.embedding_runtime);
    let embedding_batch_size = state.embedding_batch_size();
    tauri::async_runtime::spawn_blocking(move || {
        restore_workspace_backup(
            &data_dir,
            &database_path,
            &PathBuf::from(path),
            &workspace_id,
            &name,
            embedding_model,
            SharedEmbedding {
                runtime: runtime.as_ref(),
                batch_size: embedding_batch_size,
            },
        )
    })
    .await
    .map_err(|_| "workspace restore worker failed".to_owned())?
}

#[tauri::command]
pub async fn preview_document(
    state: State<'_, AppState>,
    document_id: String,
) -> Result<Vec<DocumentPreviewChunk>, String> {
    validate_document_id(&document_id)?;
    let database_path = state.database_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Store::open(database_path)
            .and_then(|store| store.preview_document(&document_id, 32))
            .map_err(|error| error.to_string())
            .map(|chunks| {
                chunks
                    .into_iter()
                    .map(|chunk| DocumentPreviewChunk {
                        chunk_id: chunk.chunk_id,
                        page_number: chunk.page_number,
                        section_title: chunk.section_title,
                        text: chunk.text,
                    })
                    .collect()
            })
    })
    .await
    .map_err(|_| "document preview worker failed".to_owned())?
}

#[tauri::command]
pub async fn preview_workspace_document(
    state: State<'_, AppState>,
    workspace_id: String,
    document_id: String,
) -> Result<Vec<DocumentPreviewChunk>, String> {
    validate_entity_id(&workspace_id, "workspace")?;
    validate_document_id(&document_id)?;
    let database_path = state.database_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Store::open(database_path)
            .and_then(|store| store.preview_document_in_workspace(&workspace_id, &document_id, 32))
            .map_err(|error| error.to_string())
            .map(|chunks| {
                chunks
                    .into_iter()
                    .map(|chunk| DocumentPreviewChunk {
                        chunk_id: chunk.chunk_id,
                        page_number: chunk.page_number,
                        section_title: chunk.section_title,
                        text: chunk.text,
                    })
                    .collect()
            })
    })
    .await
    .map_err(|_| "document preview worker failed".to_owned())?
}

#[tauri::command]
pub async fn index_documents(
    app: AppHandle,
    state: State<'_, AppState>,
    request_id: String,
    workspace_id: String,
    paths: Vec<PathBuf>,
    reindex: bool,
) -> Result<Vec<IndexFileResult>, String> {
    if !valid_generation_id(&request_id) {
        return Err("indexing request ID is invalid".to_owned());
    }
    validate_entity_id(&workspace_id, "workspace")?;
    if paths.is_empty() || paths.len() > MAX_FILES_PER_IMPORT {
        return Err("select between 1 and 100 documents".to_owned());
    }
    let settings = settings_lock(&state)?.clone();
    let embedding_model = settings.embedding_kind()?;
    let data_dir = state.data_dir.clone();
    let database_path = state.database_path.clone();
    let runtime = Arc::clone(&state.embedding_runtime);
    let embedding_batch_size = state.embedding_batch_size();
    tauri::async_runtime::spawn_blocking(move || {
        index_documents_blocking(IndexDocumentsJob {
            app: &app,
            data_dir: &data_dir,
            database_path: &database_path,
            embedding_model,
            embedding: SharedEmbedding {
                runtime: runtime.as_ref(),
                batch_size: embedding_batch_size,
            },
            workspace_id: &workspace_id,
            request_id: &request_id,
            paths,
            reindex,
        })
    })
    .await
    .map_err(|_| "document indexing worker failed".to_owned())?
}

#[tauri::command]
pub async fn reindex_workspace_document(
    app: AppHandle,
    state: State<'_, AppState>,
    workspace_id: String,
    document_id: String,
) -> Result<IndexFileResult, String> {
    validate_entity_id(&workspace_id, "workspace")?;
    validate_document_id(&document_id)?;
    let settings = settings_lock(&state)?.clone();
    let embedding_model = settings.embedding_kind()?;
    let data_dir = state.data_dir.clone();
    let database_path = state.database_path.clone();
    let request_id = uuid_like_generation_id();
    let runtime = Arc::clone(&state.embedding_runtime);
    let embedding_batch_size = state.embedding_batch_size();
    tauri::async_runtime::spawn_blocking(move || {
        let store = Store::open(&database_path).map_err(|error| error.to_string())?;
        let document = store
            .workspace_document(&workspace_id, &document_id)
            .map_err(|error| error.to_string())?;
        let source_path = document.source_path.as_deref().ok_or_else(|| {
            "original file location is unavailable; import the file again".to_owned()
        })?;
        let path = PathBuf::from(source_path);
        index_documents_blocking(IndexDocumentsJob {
            app: &app,
            data_dir: &data_dir,
            database_path: &database_path,
            embedding_model,
            embedding: SharedEmbedding {
                runtime: runtime.as_ref(),
                batch_size: embedding_batch_size,
            },
            workspace_id: &workspace_id,
            request_id: &request_id,
            paths: vec![path],
            reindex: true,
        })?
        .into_iter()
        .next()
        .ok_or_else(|| "document reindexing returned no result".to_owned())
    })
    .await
    .map_err(|_| "document reindexing worker failed".to_owned())?
}

#[tauri::command]
pub async fn open_original_document(
    state: State<'_, AppState>,
    workspace_id: String,
    document_id: String,
) -> Result<(), String> {
    validate_entity_id(&workspace_id, "workspace")?;
    validate_document_id(&document_id)?;
    let store = Store::open(&state.database_path).map_err(|error| error.to_string())?;
    let document = store
        .workspace_document(&workspace_id, &document_id)
        .map_err(|error| error.to_string())?;
    let path = document
        .source_path
        .as_deref()
        .ok_or_else(|| "original file location is unavailable; import the file again".to_owned())?;
    validate_document_path(Path::new(path))?;
    let canonical = fs::canonicalize(path)
        .map_err(|_| "original file could not be located; it may have moved".to_owned())?;
    open_with_system_handler(&canonical)
}

#[tauri::command]
pub async fn delete_document(
    state: State<'_, AppState>,
    document_id: String,
) -> Result<bool, String> {
    validate_document_id(&document_id)?;
    let database_path = state.database_path.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Store::open(database_path)
            .and_then(|mut store| store.delete_document(&document_id))
            .map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "document deletion worker failed".to_owned())?
}

#[tauri::command]
pub async fn list_embedding_models(
    state: State<'_, AppState>,
) -> Result<Vec<EmbeddingModelStatus>, String> {
    let selected_model = settings_lock(&state)?.embedding_model.clone();
    let cache_dir = state.data_dir.join("models");
    tauri::async_runtime::spawn_blocking(move || {
        embedding_models()
            .map_err(|error| error.to_string())?
            .into_iter()
            .map(|model| {
                let local_model =
                    LocalEmbeddingModel::from_str(model.id).map_err(|error| error.to_string())?;
                Ok(EmbeddingModelStatus {
                    id: model.id.to_owned(),
                    dimensions: model.dimensions,
                    description: model.description.to_owned(),
                    recommended: model.recommended,
                    downloaded: model_is_downloaded(local_model, &cache_dir)
                        .map_err(|error| error.to_string())?,
                    integrity_manifest_available: model_has_integrity_manifest(
                        local_model,
                        &cache_dir,
                    )
                    .map_err(|error| error.to_string())?,
                    selected: model.id == selected_model,
                })
            })
            .collect::<Result<Vec<_>, String>>()
    })
    .await
    .map_err(|_| "embedding model status worker failed".to_owned())?
}

#[tauri::command]
pub async fn get_system_overview(state: State<'_, AppState>) -> Result<SystemOverview, String> {
    let settings = settings_lock(&state)?.clone();
    let data_dir = state.data_dir.clone();
    let probe_ollama = settings.provider_kind()? != ProviderKind::Native;
    let endpoint = probe_ollama.then(|| management_endpoint(&settings));
    let (ollama_installed, ollama_version) = if probe_ollama {
        tauri::async_runtime::spawn_blocking(detect_ollama_installation)
            .await
            .map_err(|_| "Ollama installation check worker failed".to_owned())?
    } else {
        (false, None)
    };

    let mut system = System::new_all();
    system.refresh_memory();
    let available_disk_bytes = crate::hardware::data_volume_space(&data_dir).1;
    let cpu_cores = std::thread::available_parallelism()
        .map(usize::from)
        .map_err(|_| "available CPU count could not be determined".to_owned())?;

    let (ollama_running, installed_models, ollama_error) = match endpoint {
        Some(Ok(endpoint)) => {
            let client = management_client()?;
            let tags_url = endpoint
                .join("api/tags")
                .map_err(|_| "local Ollama URL is invalid".to_owned())?;
            match client.get(tags_url).send().await {
                Ok(response) if response.status().is_success() => {
                    let tags = response
                        .json::<OllamaTags>()
                        .await
                        .map_err(|_| "local Ollama returned invalid model metadata".to_owned())?;
                    (true, tags.models, None)
                }
                Ok(_) => (
                    false,
                    Vec::new(),
                    Some("local Ollama service returned an error".to_owned()),
                ),
                Err(_) => (
                    false,
                    Vec::new(),
                    Some("local Ollama service is not reachable".to_owned()),
                ),
            }
        }
        Some(Err(error)) => (false, Vec::new(), Some(error)),
        None => (false, Vec::new(), None),
    };

    Ok(SystemOverview {
        total_memory_bytes: system.total_memory(),
        available_memory_bytes: system.available_memory(),
        available_disk_bytes,
        cpu_cores,
        ollama_installed,
        ollama_version,
        ollama_running,
        ollama_error,
        installed_models,
    })
}

/// Detect CPU, memory, disk, and GPU information without elevated permissions.
#[tauri::command]
pub async fn get_hardware_profile(
    state: State<'_, AppState>,
) -> Result<crate::hardware::HardwareProfile, String> {
    let data_dir = state.data_dir.clone();
    tauri::async_runtime::spawn_blocking(move || crate::hardware::detect(&data_dir))
        .await
        .map_err(|_| "hardware detection worker failed".to_owned())
}

/// Detect hardware and return recommendations for a performance profile.
#[tauri::command]
pub async fn get_hardware_recommendations(
    state: State<'_, AppState>,
    performance_profile: Option<String>,
    custom_performance: Option<crate::hardware::CustomPerformanceTuning>,
) -> Result<crate::hardware::HardwareRecommendations, String> {
    let profile = match performance_profile.as_deref() {
        Some(value) => crate::hardware::PerformanceProfile::parse(value)?,
        None => crate::hardware::PerformanceProfile::Balanced,
    };
    if let Some(custom) = custom_performance {
        custom.validate()?;
    }
    let data_dir = state.data_dir.clone();
    let recommendations = tauri::async_runtime::spawn_blocking(move || {
        let detected = crate::hardware::detect(&data_dir);
        crate::hardware::recommend(&detected, profile, custom_performance)
    })
    .await
    .map_err(|_| "hardware recommendation worker failed".to_owned())??;
    // Fetching recommendations is read-only on purpose: it must not change the
    // active profile, batch size, or model. Applying a profile is a separate,
    // explicit command.
    Ok(recommendations)
}

/// Persist a performance profile and apply its runtime limits.
///
/// This never changes the provider or the generation model. Only the effective
/// context budget, the embedding batch size, and the stored profile change.
#[tauri::command]
pub async fn apply_performance_profile(
    state: State<'_, AppState>,
    performance_profile: String,
    custom_performance: Option<crate::hardware::CustomPerformanceTuning>,
) -> Result<crate::hardware::HardwareRecommendations, String> {
    let profile = crate::hardware::PerformanceProfile::parse(&performance_profile)?;
    if let Some(custom) = custom_performance {
        custom.validate()?;
    }
    let data_dir = state.data_dir.clone();
    let recommendations = tauri::async_runtime::spawn_blocking(move || {
        let detected = crate::hardware::detect(&data_dir);
        crate::hardware::recommend(&detected, profile, custom_performance)
    })
    .await
    .map_err(|_| "performance profile worker failed".to_owned())??;

    let settings_path = state.settings_path.clone();
    let batch_size = recommendations.recommended_embedding_batch_size;
    let effective_context = recommendations.tuning.context_tokens;
    let next = {
        let guard = settings_lock(&state)?;
        let mut next = guard.clone();
        next.performance_profile = profile.as_str().to_owned();
        next.custom_context_tokens = custom_performance.and_then(|custom| custom.context_tokens);
        next.custom_embedding_batch_size =
            custom_performance.and_then(|custom| custom.embedding_batch_size);
        next.custom_gpu_layers = custom_performance.and_then(|custom| custom.gpu_layers);
        // Apply the profile's effective context budget to the persisted setting.
        next.context_token_budget = effective_context.clamp(256, 65_536);
        next.native_context_window = next.context_token_budget;
        next.validate()?;
        next
    };
    let to_save = next.clone();
    tauri::async_runtime::spawn_blocking(move || settings::save(&settings_path, &to_save))
        .await
        .map_err(|_| "settings storage worker failed".to_owned())??;
    *settings_lock(&state)? = next;
    // Only the resident provider's batch size changes; the model stays loaded.
    state.set_embedding_batch_size(batch_size);
    Ok(recommendations)
}

/// Release the idle embedding model to reclaim memory.
///
/// A model that is currently serving an embedding lease is never released, so
/// active indexing, restore, and import jobs keep running to completion.
#[tauri::command]
pub async fn release_embedding_runtime(state: State<'_, AppState>) -> Result<bool, String> {
    let runtime = Arc::clone(&state.embedding_runtime);
    tauri::async_runtime::spawn_blocking(move || runtime.release())
        .await
        .map_err(|_| "embedding runtime release worker failed".to_owned())
}

#[tauri::command]
pub async fn list_local_models(state: State<'_, AppState>) -> Result<Vec<LocalModelInfo>, String> {
    let settings = settings_lock(&state)?.clone();
    let endpoint = management_endpoint(&settings)?;
    let url = endpoint
        .join("api/tags")
        .map_err(|_| "local Ollama URL is invalid".to_owned())?;
    let response = management_client()?
        .get(url)
        .send()
        .await
        .map_err(|_| "local Ollama service is not reachable".to_owned())?
        .error_for_status()
        .map_err(|_| "local Ollama service returned an error".to_owned())?;
    response
        .json::<OllamaTags>()
        .await
        .map(|tags| tags.models)
        .map_err(|_| "local Ollama returned invalid model metadata".to_owned())
}

#[tauri::command]
pub async fn download_embedding_model(
    app: AppHandle,
    state: State<'_, AppState>,
    request_id: String,
    model_id: String,
    confirm_download: bool,
) -> Result<(), String> {
    validate_download_request(&request_id)?;
    let settings = settings_lock(&state)?.clone();
    authorize_model_download(&settings, confirm_download)?;
    let model = LocalEmbeddingModel::from_str(&model_id).map_err(|error| error.to_string())?;
    let cancellation = register_download(&state, &request_id)?;
    let worker_cancellation = Arc::clone(&cancellation);
    let cache_dir = state.data_dir.join("models");
    let app_handle = app.clone();
    let worker_request_id = request_id.clone();
    let worker_result = tauri::async_runtime::spawn_blocking(move || {
        let mut event_error = None;
        let download_result = download_model_with_progress(
            model,
            &cache_dir,
            &worker_cancellation,
            |progress: EmbeddingDownloadProgress| {
                if emit_model_download(
                    &app_handle,
                    ModelDownloadEvent {
                        request_id: worker_request_id.clone(),
                        model_id: model.id().to_owned(),
                        status: "downloading".to_owned(),
                        completed_bytes: Some(progress.completed_bytes),
                        total_bytes: progress.total_bytes,
                        asset: Some(progress.asset),
                    },
                )
                .is_err()
                {
                    worker_cancellation.store(true, Ordering::Relaxed);
                    event_error = Some("model download progress could not be delivered".to_owned());
                }
            },
        );
        if let Some(error) = event_error {
            return Err(error);
        }
        download_result.map_err(|error| error.to_string())?;
        emit_model_download(
            &app_handle,
            ModelDownloadEvent {
                request_id: worker_request_id,
                model_id: model.id().to_owned(),
                status: "completed".to_owned(),
                completed_bytes: None,
                total_bytes: None,
                asset: None,
            },
        )
    })
    .await;
    remove_download(&state, &request_id)?;
    worker_result.map_err(|_| "embedding model download worker failed".to_owned())?
}

#[tauri::command]
pub async fn pull_local_model(
    app: AppHandle,
    state: State<'_, AppState>,
    request_id: String,
    model_name: String,
    confirm_download: bool,
) -> Result<(), String> {
    validate_download_request(&request_id)?;
    validate_ollama_model_name(&model_name)?;
    let settings = settings_lock(&state)?.clone();
    authorize_model_download(&settings, confirm_download)?;
    let endpoint = management_endpoint(&settings)?;
    let cancellation = register_download(&state, &request_id)?;
    let result = run_ollama_pull(&app, &endpoint, &request_id, &model_name, cancellation).await;
    remove_download(&state, &request_id)?;
    result
}

#[tauri::command]
pub async fn delete_local_model(
    state: State<'_, AppState>,
    model_name: String,
    confirm_delete: bool,
) -> Result<(), String> {
    validate_ollama_model_name(&model_name)?;
    if !confirm_delete {
        return Err("confirm model deletion before continuing".to_owned());
    }
    let settings = settings_lock(&state)?.clone();
    if settings.model == model_name && settings.provider == "ollama" {
        return Err("select a different generation model before deleting this one".to_owned());
    }
    let endpoint = management_endpoint(&settings)?;
    let url = endpoint
        .join("api/delete")
        .map_err(|_| "local Ollama URL is invalid".to_owned())?;
    let response = management_client()?
        .delete(url)
        .json(&serde_json::json!({ "name": model_name }))
        .send()
        .await
        .map_err(|_| "local Ollama service is not reachable".to_owned())?;
    if response.status().is_success() {
        Ok(())
    } else {
        Err("local Ollama could not delete the selected model".to_owned())
    }
}

#[tauri::command]
pub fn cancel_model_download(state: State<'_, AppState>, request_id: String) -> Result<(), String> {
    validate_download_request(&request_id)?;
    let downloads = state
        .download_jobs
        .lock()
        .map_err(|_| "model download state is unavailable".to_owned())?;
    let cancellation = downloads
        .get(&request_id)
        .ok_or_else(|| "model download is no longer active".to_owned())?;
    cancellation.store(true, Ordering::Relaxed);
    Ok(())
}

#[tauri::command]
pub async fn select_embedding_model(
    state: State<'_, AppState>,
    model_id: String,
    confirm_reindex: bool,
) -> Result<(), String> {
    let model = LocalEmbeddingModel::from_str(&model_id).map_err(|error| error.to_string())?;
    let settings_path = state.settings_path.clone();
    let database_path = state.database_path.clone();
    let cache_dir = state.data_dir.join("models");
    let mut next_settings = settings_lock(&state)?.clone();
    next_settings.embedding_model = model_id;
    next_settings.validate()?;
    let saved_settings = next_settings.clone();
    let runtime = Arc::clone(&state.embedding_runtime);
    let embedding_batch_size = state.embedding_batch_size();
    tauri::async_runtime::spawn_blocking(move || {
        let mut store = Store::open(database_path).map_err(|error| error.to_string())?;
        let documents = store.list_documents().map_err(|error| error.to_string())?;
        let requested_signature = model.storage_id();
        if !documents.is_empty()
            && store
                .embedding_model_id()
                .map_err(|error| error.to_string())?
                .as_deref()
                != Some(requested_signature.as_str())
        {
            if !confirm_reindex {
                return Err(
                    "confirm reindexing all indexed text before changing embedding models"
                        .to_owned(),
                );
            }
            // Re-embedding a whole index is the longest embedding operation, so
            // it borrows the resident model instead of loading a second copy.
            let mut lease = runtime
                .acquire(model, &cache_dir, embedding_batch_size)
                .map_err(|error| error.to_string())?;
            let reindexed = store
                .reindex_embeddings(lease.provider(), embedding_batch_size)
                .map_err(|error| error.to_string());
            drop(lease);
            reindexed?;
        } else {
            // Still verify the newly selected model can be loaded once, so a
            // broken cache is reported at selection time.
            let lease = runtime
                .acquire(model, &cache_dir, embedding_batch_size)
                .map_err(|error| error.to_string())?;
            drop(lease);
        }
        settings::save(&settings_path, &saved_settings)
    })
    .await
    .map_err(|_| "embedding model selection worker failed".to_owned())??;
    // The selected model changed: drop the resident provider so the next
    // operation loads the new model and the old weights are freed.
    let _ = state.embedding_runtime.release();
    *settings_lock(&state)? = next_settings;
    Ok(())
}

#[tauri::command]
pub async fn delete_embedding_model_cache(
    state: State<'_, AppState>,
    model_id: String,
    confirm_delete: bool,
) -> Result<(), String> {
    if !confirm_delete {
        return Err("confirm embedding cache deletion before continuing".to_owned());
    }
    let model = LocalEmbeddingModel::from_str(&model_id).map_err(|error| error.to_string())?;
    let selected_model = settings_lock(&state)?.embedding_model.clone();
    if selected_model == model_id {
        return Err("select another embedding model before deleting this cache".to_owned());
    }
    let database_path = state.database_path.clone();
    let cache_dir = state.data_dir.join("models");
    let runtime = Arc::clone(&state.embedding_runtime);
    tauri::async_runtime::spawn_blocking(move || {
        let store = Store::open(database_path).map_err(|error| error.to_string())?;
        if store
            .embedding_model_id()
            .map_err(|error| error.to_string())?
            .as_deref()
            == Some(model.storage_id().as_str())
        {
            return Err(
                "this model is used by the current index; reindex before deleting it".to_owned(),
            );
        }
        delete_model_cache(model, &cache_dir).map_err(|error| error.to_string())?;
        // A resident provider may still point at the deleted cache files, so the
        // cached model is invalidated and reloaded on the next embedding call.
        let _ = runtime.release();
        Ok(())
    })
    .await
    .map_err(|_| "embedding cache deletion worker failed".to_owned())?
}

#[tauri::command]
pub async fn verify_embedding_model(
    state: State<'_, AppState>,
    model_id: String,
) -> Result<bool, String> {
    let model = LocalEmbeddingModel::from_str(&model_id).map_err(|error| error.to_string())?;
    let cache_dir = state.data_dir.join("models");
    tauri::async_runtime::spawn_blocking(move || {
        verify_model_integrity(model, &cache_dir).map_err(|error| error.to_string())
    })
    .await
    .map_err(|_| "embedding integrity check worker failed".to_owned())?
}

#[tauri::command]
pub async fn check_provider(
    state: State<'_, AppState>,
    confirm_remote: bool,
) -> Result<ProviderStatus, String> {
    let settings = settings_lock(&state)?.clone();
    let provider = create_provider(&settings, &state, None)?;
    authorize_endpoint(
        provider.endpoint_is_remote(),
        settings.offline_mode,
        confirm_remote,
        "checking its connection",
    )?;
    let availability = provider
        .check_availability()
        .await
        .map_err(|error| error.to_string())?;
    Ok(ProviderStatus {
        provider: availability.provider.to_owned(),
        model: availability.model,
        available: availability.available,
        remote: provider.endpoint_is_remote(),
    })
}

#[tauri::command]
pub async fn list_provider_models(
    state: State<'_, AppState>,
    confirm_remote: bool,
) -> Result<Vec<String>, String> {
    let settings = settings_lock(&state)?.clone();
    if settings.provider_kind()? != ProviderKind::Ollama {
        return Ok(Vec::new());
    }
    let provider = OllamaProvider::new(
        settings.endpoint.clone(),
        settings.model.clone(),
        settings::provider_timeout(),
    )
    .map_err(|error| error.to_string())?;
    authorize_endpoint(
        provider.endpoint_is_remote(),
        settings.offline_mode,
        confirm_remote,
        "listing its models",
    )?;
    provider
        .list_models()
        .await
        .map_err(|error| error.to_string())
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProviderStatus {
    pub provider: String,
    pub model: String,
    pub available: bool,
    pub remote: bool,
}

#[tauri::command]
pub async fn start_chat(
    app: AppHandle,
    state: State<'_, AppState>,
    request: ChatRequest,
) -> Result<String, String> {
    validate_chat_request(&request)?;
    let mut settings = settings_lock(&state)?.clone();
    if request
        .provider
        .as_ref()
        .is_some_and(|provider| provider != &settings.provider)
    {
        return Err("save the selected generation provider before sending a question".to_owned());
    }
    if settings.provider_kind()? != ProviderKind::Native {
        if request.model.trim().is_empty() || request.model.len() > 256 {
            return Err("model name must contain 1 to 256 characters".to_owned());
        }
        settings.model = request.model.clone();
    }
    let generation_id = request.generation_id.clone();
    let provider = create_provider(
        &settings,
        &state,
        Some((app.clone(), generation_id.clone())),
    )?;
    authorize_endpoint(
        provider.endpoint_is_remote(),
        settings.offline_mode,
        request.confirm_remote,
        "sending this question",
    )?;
    let cancellation = cancellation_token();
    let jobs = std::sync::Arc::clone(&state.jobs);
    {
        let mut active = jobs
            .lock()
            .map_err(|_| "generation state is unavailable".to_owned())?;
        if active.contains_key(&generation_id) {
            return Err("generation ID is already active".to_owned());
        }
        active.insert(generation_id.clone(), cancellation.clone());
    }

    let data_dir = state.data_dir.clone();
    let database_path = state.database_path.clone();
    let storage_path = database_path.clone();
    let storage_request = request.clone();
    let history = tauri::async_runtime::spawn_blocking(move || {
        let mut store = Store::open(storage_path).map_err(|error| error.to_string())?;
        store
            .prepare_conversation_turn(
                &storage_request.workspace_id,
                &storage_request.conversation_id,
                &storage_request.user_message_id,
                &storage_request.assistant_message_id,
                &storage_request.question,
                storage_request.edit_message_id.as_deref(),
            )
            .map_err(|error| error.to_string())
    })
    .await;
    let history = match history {
        Ok(history) => history,
        Err(_) => {
            if let Ok(mut active) = jobs.lock() {
                active.remove(&generation_id);
            }
            return Err("conversation persistence worker failed".to_owned());
        }
    };
    let history = match history {
        Ok(history) => history
            .into_iter()
            .map(|turn: ConversationHistory| ChatTurn {
                question: turn.question,
                answer: turn.answer,
            })
            .collect::<Vec<_>>(),
        Err(error) => {
            if let Ok(mut active) = jobs.lock() {
                active.remove(&generation_id);
            }
            return Err(error);
        }
    };
    let app_handle = app.clone();
    let worker_generation_id = generation_id.clone();
    let embedding_runtime = Arc::clone(&state.embedding_runtime);
    let embedding_batch_size = state.embedding_batch_size();
    tauri::async_runtime::spawn_blocking(move || {
        let cancellation_observer = cancellation.clone();
        let outcome = run_chat(ChatGenerationJob {
            app: &app_handle,
            data_dir: &data_dir,
            database_path: &database_path,
            settings,
            request,
            history,
            provider,
            cancellation,
            runtime: embedding_runtime,
            embedding_batch_size,
        });
        if let Err(error) = outcome {
            let event = if cancellation_observer.is_cancelled() {
                ChatEvent {
                    generation_id: worker_generation_id.clone(),
                    kind: "stopped",
                    text: None,
                    answer: None,
                    error: None,
                }
            } else {
                ChatEvent {
                    generation_id: worker_generation_id.clone(),
                    kind: "error",
                    text: None,
                    answer: None,
                    error: Some(error),
                }
            };
            let _ = emit_chat(&app_handle, event);
        }
        if let Ok(mut jobs) = jobs.lock() {
            jobs.remove(&worker_generation_id);
        }
    });
    Ok(generation_id)
}

#[tauri::command]
pub fn cancel_chat(state: State<'_, AppState>, generation_id: String) -> Result<(), String> {
    if !valid_generation_id(&generation_id) {
        return Err("generation ID is invalid".to_owned());
    }
    let jobs = state
        .jobs
        .lock()
        .map_err(|_| "generation state is unavailable".to_owned())?;
    let cancellation = jobs
        .get(&generation_id)
        .ok_or_else(|| "generation is no longer active".to_owned())?;
    cancellation.cancel();
    Ok(())
}

fn settings_lock<'a>(
    state: &'a State<'_, AppState>,
) -> Result<MutexGuard<'a, DesktopSettings>, String> {
    state
        .settings
        .lock()
        .map_err(|_| "desktop settings are unavailable".to_owned())
}

#[derive(Deserialize)]
struct OllamaTags {
    #[serde(default)]
    models: Vec<LocalModelInfo>,
}

#[derive(Deserialize)]
struct OllamaPullUpdate {
    status: String,
    completed: Option<u64>,
    total: Option<u64>,
    error: Option<String>,
}

fn detect_ollama_installation() -> (bool, Option<String>) {
    let Ok(output) = Command::new("ollama").arg("--version").output() else {
        return (false, None);
    };
    if !output.status.success() {
        return (false, None);
    }
    let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    let version = if version.is_empty() {
        String::from_utf8_lossy(&output.stderr).trim().to_owned()
    } else {
        version
    };
    (true, (!version.is_empty()).then_some(version))
}

fn management_endpoint(settings: &DesktopSettings) -> Result<Url, String> {
    let endpoint = if settings.provider == "ollama" {
        settings.endpoint.as_str()
    } else {
        "http://127.0.0.1:11434"
    };
    let mut url = Url::parse(endpoint).map_err(|_| "local Ollama URL is invalid".to_owned())?;
    let host = url
        .host_str()
        .ok_or_else(|| "local Ollama URL must include a loopback host".to_owned())?;
    let ip = host.trim_matches(['[', ']']).parse::<std::net::IpAddr>();
    let is_loopback =
        host.eq_ignore_ascii_case("localhost") || ip.is_ok_and(|address| address.is_loopback());
    if !is_loopback
        || !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !matches!(url.path(), "" | "/")
    {
        return Err("desktop model management only connects to a local Ollama service".to_owned());
    }
    url.set_path("/");
    Ok(url)
}

fn management_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(2))
        .build()
        .map_err(|_| "local model-management HTTP client could not be created".to_owned())
}

fn authorize_model_download(settings: &DesktopSettings, confirmed: bool) -> Result<(), String> {
    if settings.offline_mode {
        return Err(
            "turn off offline mode before requesting an explicit model download".to_owned(),
        );
    }
    if !confirmed {
        return Err("confirm this model download before continuing".to_owned());
    }
    Ok(())
}

fn validate_download_request(request_id: &str) -> Result<(), String> {
    if valid_generation_id(request_id) {
        Ok(())
    } else {
        Err("model download request ID is invalid".to_owned())
    }
}

fn validate_ollama_model_name(value: &str) -> Result<(), String> {
    if value.is_empty()
        || value.len() > 128
        || !value.bytes().all(|byte| {
            byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'/' | b':')
        })
        || !value.as_bytes()[0].is_ascii_alphanumeric()
        || value.contains("..")
        || value.contains("//")
        || value.ends_with('/')
        || value.ends_with(':')
    {
        return Err("model name contains unsupported characters or format".to_owned());
    }
    Ok(())
}

fn register_download(
    state: &State<'_, AppState>,
    request_id: &str,
) -> Result<Arc<AtomicBool>, String> {
    let cancellation = Arc::new(AtomicBool::new(false));
    let mut jobs = state
        .download_jobs
        .lock()
        .map_err(|_| "model download state is unavailable".to_owned())?;
    if jobs.contains_key(request_id) {
        return Err("model download request ID is already active".to_owned());
    }
    jobs.insert(request_id.to_owned(), Arc::clone(&cancellation));
    Ok(cancellation)
}

fn remove_download(state: &State<'_, AppState>, request_id: &str) -> Result<(), String> {
    state
        .download_jobs
        .lock()
        .map_err(|_| "model download state is unavailable".to_owned())?
        .remove(request_id);
    Ok(())
}

fn emit_model_download(app: &AppHandle, event: ModelDownloadEvent) -> Result<(), String> {
    app.emit(MODEL_DOWNLOAD_EVENT, event)
        .map_err(|_| "model download progress could not be delivered".to_owned())
}

async fn run_ollama_pull(
    app: &AppHandle,
    endpoint: &Url,
    request_id: &str,
    model_name: &str,
    cancellation: Arc<AtomicBool>,
) -> Result<(), String> {
    let url = endpoint
        .join("api/pull")
        .map_err(|_| "local Ollama URL is invalid".to_owned())?;
    let response = management_client()?
        .post(url)
        .json(&serde_json::json!({ "name": model_name, "stream": true }))
        .send()
        .await
        .map_err(|_| "local Ollama service is not reachable".to_owned())?
        .error_for_status()
        .map_err(|_| "local Ollama could not start the model download".to_owned())?;
    let mut stream = response.bytes_stream();
    let mut pending = Vec::new();
    let mut succeeded = false;
    loop {
        if cancellation.load(Ordering::Relaxed) {
            emit_model_download(
                app,
                ModelDownloadEvent {
                    request_id: request_id.to_owned(),
                    model_id: model_name.to_owned(),
                    status: "cancelled".to_owned(),
                    completed_bytes: None,
                    total_bytes: None,
                    asset: None,
                },
            )?;
            return Err("model download was cancelled".to_owned());
        }
        let next = tokio::time::timeout(Duration::from_millis(250), stream.next()).await;
        let chunk = match next {
            Err(_) => continue,
            Ok(Some(Ok(chunk))) => chunk,
            Ok(Some(Err(_))) => {
                return Err("local Ollama model download stream failed".to_owned());
            }
            Ok(None) => break,
        };
        pending.extend_from_slice(&chunk);
        while let Some(newline) = pending.iter().position(|byte| *byte == b'\n') {
            let line: Vec<_> = pending.drain(..=newline).collect();
            if process_ollama_pull_line(app, request_id, model_name, &line, &mut succeeded)? {
                return Ok(());
            }
        }
        if pending.len() > 64 * 1024 {
            return Err("local Ollama returned an oversized progress message".to_owned());
        }
    }
    if !pending.is_empty() {
        process_ollama_pull_line(app, request_id, model_name, &pending, &mut succeeded)?;
    }
    if succeeded {
        Ok(())
    } else {
        Err("local Ollama ended the download without a success response".to_owned())
    }
}

fn process_ollama_pull_line(
    app: &AppHandle,
    request_id: &str,
    model_name: &str,
    line: &[u8],
    succeeded: &mut bool,
) -> Result<bool, String> {
    if line.iter().all(u8::is_ascii_whitespace) {
        return Ok(false);
    }
    let update: OllamaPullUpdate = serde_json::from_slice(line)
        .map_err(|_| "local Ollama returned invalid download progress".to_owned())?;
    if let Some(error) = update.error {
        return Err(format!("local Ollama model download failed: {error}"));
    }
    if update.status.len() > 256 {
        return Err("local Ollama returned an invalid progress status".to_owned());
    }
    *succeeded |= update.status == "success";
    emit_model_download(
        app,
        ModelDownloadEvent {
            request_id: request_id.to_owned(),
            model_id: model_name.to_owned(),
            status: update.status,
            completed_bytes: update.completed,
            total_bytes: update.total,
            asset: None,
        },
    )?;
    Ok(*succeeded)
}

fn create_provider(
    settings: &DesktopSettings,
    state: &AppState,
    events: Option<(AppHandle, String)>,
) -> Result<Box<dyn LlmProvider>, String> {
    settings.validate()?;
    let kind = settings.provider_kind()?;
    if kind == ProviderKind::Native {
        let path = settings
            .native_model_path
            .clone()
            .ok_or("select a local GGUF model")?;
        let (threads, budget) = crate::hardware::native_cpu_limits(
            settings.performance_profile()?,
            settings.custom_performance(),
            settings.native_threads,
        )?;
        let mut config = NativeModelConfig::new(path)
            .and_then(|config| config.with_threads(threads))
            .map_err(|error| error.to_string())?
            .with_thinking(settings.native_thinking);
        if let Some(budget) = budget {
            config = config.with_memory_budget(budget);
        }
        let engine = state
            .native_engine
            .get_or_init(|| NativeEngine::new(std::time::Duration::from_secs(120)))
            .as_ref()
            .map_err(|error| error.to_string())?;
        let provider = engine.provider(config);
        return Ok(Box::new(if let Some((app, generation_id)) = events {
            provider.with_status(move |stage| {
                let _ = emit_chat(
                    &app,
                    ChatEvent {
                        generation_id: generation_id.clone(),
                        kind: match stage {
                            NativeStage::Loading => "nativeLoading",
                            NativeStage::Generating => "nativeGenerating",
                        },
                        text: None,
                        answer: None,
                        error: None,
                    },
                );
            })
        } else {
            provider
        }));
    }
    let api_key = if kind.is_local() {
        None
    } else {
        settings::load_api_key(kind)?
    };
    ProviderConfig::from_values(
        kind,
        settings.model.clone(),
        settings.endpoint.clone(),
        api_key,
        settings::provider_timeout(),
    )
    .and_then(ProviderConfig::create_provider)
    .map_err(|error| error.to_string())
}

fn conversation_message_payloads(
    store: &Store,
    workspace_id: &str,
    conversation_id: &str,
) -> Result<Vec<ConversationMessage>, String> {
    store
        .conversation_messages(workspace_id, conversation_id)
        .map_err(|error| error.to_string())?
        .into_iter()
        .map(|message| {
            let mut citations: Vec<CitationPayload> = serde_json::from_str(&message.citations_json)
                .map_err(|_| "stored conversation citations are invalid".to_owned())?;
            for citation in &mut citations {
                citation.source_available = store
                    .workspace_has_document(workspace_id, &citation.document_id)
                    .map_err(|error| error.to_string())?;
            }
            Ok(ConversationMessage {
                id: message.id,
                conversation_id: message.conversation_id,
                position: message.position,
                role: message.role,
                content: message.content,
                status: message.status,
                citations,
                insufficient_evidence: message.insufficient_evidence,
                error: message.error,
                created_at: message.created_at,
            })
        })
        .collect()
}

fn create_workspace_backup(
    database_path: &Path,
    workspace_id: &str,
    destination: &Path,
) -> Result<(), String> {
    let store = Store::open(database_path).map_err(|error| error.to_string())?;
    let workspace = store
        .workspace(workspace_id)
        .map_err(|error| error.to_string())?;
    let mut manifest = WorkspaceBackupManifest {
        format_version: 1,
        workspace_name: workspace.name,
        documents: Vec::new(),
        conversations: Vec::new(),
    };
    let mut total_uncompressed = 0_u64;
    loop {
        let page = store
            .list_documents_in_workspace(
                workspace_id,
                DocumentListOptions {
                    query: None,
                    file_type: None,
                    sort_by: "filename",
                    descending: false,
                    limit: 500,
                    offset: manifest.documents.len(),
                },
            )
            .map_err(|error| error.to_string())?;
        if page.is_empty() {
            break;
        }
        for document in page {
            if manifest.documents.len() == MAX_BACKUP_DOCUMENTS {
                return Err("workspace has too many documents to back up".to_owned());
            }
            let source = document
                .source_path
                .as_deref()
                .ok_or_else(|| format!("source file is unavailable: {}", document.filename))?;
            let source = PathBuf::from(source);
            validate_document_path(&source)?;
            let source = fs::canonicalize(source)
                .map_err(|_| format!("source file is unavailable: {}", document.filename))?;
            let metadata = fs::metadata(&source)
                .map_err(|_| format!("source file is unavailable: {}", document.filename))?;
            let extension = validated_document_extension(&document.filename)?.to_owned();
            let digest = hash_file(&source)?;
            if document.document_id != format!("sha256:{digest}")
                || document.file_hash != format!("sha256:{digest}")
                || metadata.len() != document.file_size
            {
                return Err(format!(
                    "source file changed since indexing: {}",
                    document.filename
                ));
            }
            total_uncompressed = total_uncompressed
                .checked_add(metadata.len())
                .ok_or_else(|| "workspace backup size overflowed".to_owned())?;
            if total_uncompressed > MAX_BACKUP_BYTES {
                return Err("workspace backup exceeds the 512 MiB limit".to_owned());
            }
            manifest.documents.push(BackupDocument {
                document_id: document.document_id,
                filename: document.filename,
                file_type: document.file_type,
                file_hash: digest.clone(),
                file_size: metadata.len(),
                archive_path: format!("documents/{digest}.{extension}"),
            });
        }
        if !manifest.documents.len().is_multiple_of(500) {
            break;
        }
    }

    let mut offset = 0;
    let mut message_count = 0;
    loop {
        let page = store
            .list_conversations(workspace_id, None, 100, offset)
            .map_err(|error| error.to_string())?;
        if page.is_empty() {
            break;
        }
        offset += page.len();
        for conversation in page {
            if manifest.conversations.len() == MAX_BACKUP_CONVERSATIONS {
                return Err("workspace has too many conversations to back up".to_owned());
            }
            let messages = conversation_message_payloads(&store, workspace_id, &conversation.id)?;
            message_count += messages.len();
            if message_count > MAX_BACKUP_MESSAGES {
                return Err("workspace has too many messages to back up".to_owned());
            }
            manifest.conversations.push(BackupConversation {
                id: conversation.id,
                title: conversation.title,
                created_at: conversation.created_at,
                updated_at: conversation.updated_at,
                messages,
            });
        }
    }

    let (target, temporary) = prepare_export_paths(destination, "zip")?;
    let mut created_temporary = false;
    let result = (|| {
        let file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|_| "workspace backup could not create a temporary file".to_owned())?;
        created_temporary = true;
        let mut archive = ZipWriter::new(file);
        let options = SimpleFileOptions::default()
            .compression_method(CompressionMethod::Deflated)
            .unix_permissions(0o600);
        let manifest_bytes = serde_json::to_vec(&manifest)
            .map_err(|_| "workspace backup manifest could not be encoded".to_owned())?;
        if manifest_bytes.len() as u64 > MAX_BACKUP_MANIFEST_BYTES {
            return Err("workspace backup manifest exceeds the 64 MiB limit".to_owned());
        }
        archive
            .start_file("workspace.json", options)
            .map_err(|_| "workspace backup archive could not be created".to_owned())?;
        archive
            .write_all(&manifest_bytes)
            .map_err(|_| "workspace backup manifest could not be written".to_owned())?;
        for document in &manifest.documents {
            let source = store
                .workspace_document(workspace_id, &document.document_id)
                .map_err(|error| error.to_string())?
                .source_path
                .ok_or_else(|| format!("source file is unavailable: {}", document.filename))?;
            let mut file = fs::File::open(&source)
                .map_err(|_| format!("source file is unavailable: {}", document.filename))?;
            archive
                .start_file(&document.archive_path, options)
                .map_err(|_| "workspace backup archive could not add a document".to_owned())?;
            let mut hasher = Sha256::new();
            let mut copied = 0_u64;
            let mut buffer = [0_u8; 64 * 1024];
            loop {
                let count = file
                    .read(&mut buffer)
                    .map_err(|_| format!("source file could not be read: {}", document.filename))?;
                if count == 0 {
                    break;
                }
                copied += count as u64;
                if copied > document.file_size || copied > MAX_DOCUMENT_BYTES {
                    return Err(format!(
                        "source file changed during backup: {}",
                        document.filename
                    ));
                }
                hasher.update(&buffer[..count]);
                archive
                    .write_all(&buffer[..count])
                    .map_err(|_| "workspace backup document could not be written".to_owned())?;
            }
            if copied != document.file_size
                || format!("{:x}", hasher.finalize()) != document.file_hash
            {
                return Err(format!(
                    "source file changed during backup: {}",
                    document.filename
                ));
            }
        }
        let file = archive
            .finish()
            .map_err(|_| "workspace backup archive could not be finalized".to_owned())?;
        let archive_size = file
            .metadata()
            .map_err(|_| "workspace backup size could not be checked".to_owned())?
            .len();
        if archive_size > MAX_BACKUP_BYTES {
            return Err("workspace backup exceeds the 512 MiB limit".to_owned());
        }
        file.sync_all()
            .map_err(|_| "workspace backup could not be synchronized".to_owned())?;
        fs::rename(&temporary, &target)
            .map_err(|_| "workspace backup could not be saved to the selected path".to_owned())?;
        Ok(())
    })();
    if result.is_err() && created_temporary {
        let _ = fs::remove_file(&temporary);
    }
    result
}

/// Documents restored from a backup are embedded with the process-wide resident
/// model, so the restore borrows the runtime's provider through this lazily
/// created reference instead of loading a second copy.
type RestoreProvider<'a> = &'a mut dyn EmbeddingProvider;

fn restore_workspace_backup(
    data_dir: &Path,
    database_path: &Path,
    archive_path: &Path,
    workspace_id: &str,
    workspace_name: &str,
    embedding_model: LocalEmbeddingModel,
    embedding: SharedEmbedding<'_>,
) -> Result<WorkspaceSummary, String> {
    let manifest = validate_workspace_backup(archive_path)?;
    if manifest.documents.is_empty() {
        return restore_workspace_backup_with_provider(
            data_dir,
            database_path,
            archive_path,
            workspace_id,
            workspace_name,
            manifest,
            || Ok(None),
        );
    }

    // Fail before touching the filesystem or the resident model when the model
    // needed to re-embed the restored documents is missing or damaged.
    let model_dir = data_dir.join("models");
    let downloaded = model_is_downloaded(embedding_model, &model_dir).map_err(|e| e.to_string())?;
    let integrity =
        verify_model_integrity(embedding_model, &model_dir).map_err(|e| e.to_string())?;
    if !downloaded || !integrity {
        return Err(format!(
            "embedding model {} is missing or failed its integrity check; download and verify it before restoring documents",
            embedding_model.id()
        ));
    }

    let mut lease = embedding
        .runtime
        .acquire(embedding_model, &model_dir, embedding.batch_size)
        .map_err(|error| error.to_string())?;
    let result = restore_workspace_backup_with_provider(
        data_dir,
        database_path,
        archive_path,
        workspace_id,
        workspace_name,
        manifest,
        || Ok(Some(lease.provider() as &mut dyn EmbeddingProvider)),
    );
    drop(lease);
    result
}

fn restore_workspace_backup_with_provider<'a>(
    data_dir: &Path,
    database_path: &Path,
    archive_path: &Path,
    workspace_id: &str,
    workspace_name: &str,
    manifest: WorkspaceBackupManifest,
    create_provider: impl FnOnce() -> Result<Option<RestoreProvider<'a>>, String>,
) -> Result<WorkspaceSummary, String> {
    let mut archive = ZipArchive::new(
        fs::File::open(archive_path)
            .map_err(|_| "workspace backup could not be opened".to_owned())?,
    )
    .map_err(|_| "workspace backup archive is invalid".to_owned())?;
    let workspace_root = data_dir.join("workspace-files");
    fs::create_dir_all(&workspace_root)
        .map_err(|_| "workspace document storage could not be created".to_owned())?;
    let managed_directory = workspace_root.join(workspace_id);
    let mut store = Store::open(database_path).map_err(|error| error.to_string())?;
    store
        .create_workspace(workspace_id, workspace_name)
        .map_err(|error| error.to_string())?;
    if fs::create_dir(&managed_directory).is_err() {
        store
            .discard_workspace_after_failed_restore(workspace_id)
            .map_err(|error| {
                format!("workspace storage creation failed and database cleanup failed: {error}")
            })?;
        return Err("workspace document storage already exists or is inaccessible".to_owned());
    }
    let restore_result = (|| {
        let mut provider = create_provider()?;
        let ingestion_config = IngestionConfig::default();
        for document in &manifest.documents {
            let entry = archive
                .by_name(&document.archive_path)
                .map_err(|_| format!("backup is missing {}", document.filename))?;
            let mut bytes = Vec::with_capacity(document.file_size as usize);
            entry
                .take(document.file_size.saturating_add(1))
                .read_to_end(&mut bytes)
                .map_err(|_| format!("backup document could not be read: {}", document.filename))?;
            if bytes.len() as u64 != document.file_size
                || format!("{:x}", Sha256::digest(&bytes)) != document.file_hash
            {
                return Err(format!(
                    "backup document integrity failed: {}",
                    document.filename
                ));
            }
            let managed_path = managed_directory.join(format!(
                "{}.{}",
                document.file_hash,
                validated_document_extension(&document.filename)?
            ));
            write_managed_document(&managed_path, &bytes)?;
            let ingested = ingest_bytes(&document.filename, &bytes, &ingestion_config)
                .map_err(|error| format!("{}: {error}", document.filename))?;
            let provider = provider
                .as_deref_mut()
                .ok_or_else(|| "embedding provider was not initialized".to_owned())?;
            store
                .index_document_in_workspace(
                    &ingested,
                    provider,
                    IndexingOptions::default(),
                    workspace_id,
                    managed_path.to_str(),
                    bytes.len() as u64,
                )
                .map_err(|error| error.to_string())?;
        }
        for conversation in &manifest.conversations {
            let messages = conversation
                .messages
                .iter()
                .map(|message| {
                    Ok(rust_rag_retrieval::StoredMessage {
                        id: uuid::Uuid::new_v4().to_string(),
                        conversation_id: String::new(),
                        position: message.position,
                        role: message.role.clone(),
                        content: message.content.clone(),
                        status: message.status.clone(),
                        citations_json: serde_json::to_string(&message.citations).map_err(
                            |_| "conversation citations could not be encoded".to_owned(),
                        )?,
                        insufficient_evidence: message.insufficient_evidence,
                        error: message.error.clone(),
                        created_at: message.created_at.clone(),
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            store
                .restore_conversation(
                    &uuid::Uuid::new_v4().to_string(),
                    workspace_id,
                    &conversation.title,
                    &conversation.created_at,
                    &conversation.updated_at,
                    &messages,
                )
                .map_err(|error| error.to_string())?;
        }
        let workspace = store
            .workspace(workspace_id)
            .map_err(|error| error.to_string())?;
        Ok(WorkspaceSummary {
            id: workspace.id,
            name: workspace.name,
            created_at: workspace.created_at,
        })
    })();
    match restore_result {
        Ok(workspace) => Ok(workspace),
        Err(restore_error) => {
            store
                .discard_workspace_after_failed_restore(workspace_id)
                .map_err(|error| {
                    format!("{restore_error}; workspace database cleanup failed: {error}")
                })?;
            fs::remove_dir_all(&managed_directory)
                .map_err(|_| format!("{restore_error}; workspace file cleanup failed"))?;
            Err(restore_error)
        }
    }
}

fn validate_workspace_backup(path: &Path) -> Result<WorkspaceBackupManifest, String> {
    let metadata = fs::symlink_metadata(path)
        .map_err(|_| "workspace backup file could not be read".to_owned())?;
    if !metadata.file_type().is_file() || metadata.len() > MAX_BACKUP_BYTES {
        return Err("workspace backup must be a regular file no larger than 512 MiB".to_owned());
    }
    let file =
        fs::File::open(path).map_err(|_| "workspace backup file could not be read".to_owned())?;
    let mut archive =
        ZipArchive::new(file).map_err(|_| "workspace backup archive is invalid".to_owned())?;
    if archive.len() > MAX_BACKUP_DOCUMENTS + 1 {
        return Err("workspace backup contains too many entries".to_owned());
    }
    let mut manifest_bytes = Vec::new();
    {
        let entry = archive
            .by_name("workspace.json")
            .map_err(|_| "workspace backup manifest is missing".to_owned())?;
        if entry.size() > MAX_BACKUP_MANIFEST_BYTES {
            return Err("workspace backup manifest exceeds the 64 MiB limit".to_owned());
        }
        entry
            .take(MAX_BACKUP_MANIFEST_BYTES.saturating_add(1))
            .read_to_end(&mut manifest_bytes)
            .map_err(|_| "workspace backup manifest could not be read".to_owned())?;
    }
    if manifest_bytes.len() as u64 > MAX_BACKUP_MANIFEST_BYTES {
        return Err("workspace backup manifest exceeds the 64 MiB limit".to_owned());
    }
    let manifest: WorkspaceBackupManifest = serde_json::from_slice(&manifest_bytes)
        .map_err(|_| "workspace backup manifest is invalid".to_owned())?;
    validate_backup_manifest(&manifest)?;

    let expected_entries: std::collections::HashSet<&str> = manifest
        .documents
        .iter()
        .map(|document| document.archive_path.as_str())
        .chain(std::iter::once("workspace.json"))
        .collect();
    if archive.len() != expected_entries.len() {
        return Err("workspace backup contains unexpected or duplicate archive entries".to_owned());
    }
    for index in 0..archive.len() {
        let entry = archive
            .by_index(index)
            .map_err(|_| "workspace backup contains an invalid entry".to_owned())?;
        if entry.is_dir() || !expected_entries.contains(entry.name()) {
            return Err("workspace backup contains an unsafe archive path".to_owned());
        }
    }
    let mut total_uncompressed = manifest_bytes.len() as u64;
    for document in &manifest.documents {
        total_uncompressed = total_uncompressed
            .checked_add(document.file_size)
            .ok_or_else(|| "workspace backup size overflowed".to_owned())?;
        if total_uncompressed > MAX_BACKUP_BYTES {
            return Err("workspace backup expands beyond the 512 MiB limit".to_owned());
        }
        let mut entry = archive
            .by_name(&document.archive_path)
            .map_err(|_| format!("backup is missing {}", document.filename))?;
        if entry.size() != document.file_size || entry.size() > MAX_DOCUMENT_BYTES {
            return Err(format!(
                "backup document size is invalid: {}",
                document.filename
            ));
        }
        let mut hasher = Sha256::new();
        let mut copied = 0_u64;
        let mut buffer = [0_u8; 64 * 1024];
        loop {
            let count = entry
                .read(&mut buffer)
                .map_err(|_| format!("backup document could not be read: {}", document.filename))?;
            if count == 0 {
                break;
            }
            copied += count as u64;
            hasher.update(&buffer[..count]);
        }
        if copied != document.file_size || format!("{:x}", hasher.finalize()) != document.file_hash
        {
            return Err(format!(
                "backup document integrity failed: {}",
                document.filename
            ));
        }
    }
    Ok(manifest)
}

fn validate_backup_manifest(manifest: &WorkspaceBackupManifest) -> Result<(), String> {
    if manifest.format_version != 1
        || manifest.workspace_name.trim().is_empty()
        || manifest.workspace_name.chars().count() > 80
        || manifest.documents.len() > MAX_BACKUP_DOCUMENTS
        || manifest.conversations.len() > MAX_BACKUP_CONVERSATIONS
    {
        return Err("workspace backup manifest metadata is invalid".to_owned());
    }
    let mut document_ids = std::collections::HashSet::new();
    let mut archive_paths = std::collections::HashSet::new();
    for document in &manifest.documents {
        let extension = validated_document_extension(&document.filename)?;
        let expected_hash = document
            .file_hash
            .strip_prefix("sha256:")
            .unwrap_or(document.file_hash.as_str());
        let file_type = document.file_type.to_ascii_lowercase();
        if document.file_size == 0
            || document.file_size > MAX_DOCUMENT_BYTES
            || expected_hash.len() != 64
            || !expected_hash.bytes().all(|byte| byte.is_ascii_hexdigit())
            || document.document_id != format!("sha256:{}", expected_hash.to_ascii_lowercase())
            || document.file_hash != expected_hash.to_ascii_lowercase()
            || document.archive_path
                != format!(
                    "documents/{}.{}",
                    expected_hash.to_ascii_lowercase(),
                    extension
                )
            || !document_ids.insert(document.document_id.as_str())
            || !archive_paths.insert(document.archive_path.as_str())
            || !matches!(
                (file_type.as_str(), extension),
                ("pdf", "pdf")
                    | ("docx", "docx")
                    | ("txt", "txt")
                    | ("markdown", "md" | "markdown")
            )
        {
            return Err("workspace backup contains invalid document metadata".to_owned());
        }
    }
    let mut conversation_ids = std::collections::HashSet::new();
    let mut message_ids = std::collections::HashSet::new();
    let mut message_count = 0;
    for conversation in &manifest.conversations {
        validate_entity_id(&conversation.id, "conversation")?;
        if conversation.title.trim().is_empty()
            || conversation.title.chars().count() > 80
            || conversation.created_at.is_empty()
            || conversation.created_at.len() > 64
            || conversation.updated_at.is_empty()
            || conversation.updated_at.len() > 64
            || !conversation_ids.insert(conversation.id.as_str())
        {
            return Err("workspace backup contains invalid conversation metadata".to_owned());
        }
        let mut previous_position = None;
        for message in &conversation.messages {
            message_count += 1;
            if message_count > MAX_BACKUP_MESSAGES
                || !valid_generation_id(&message.id)
                || !message_ids.insert(message.id.as_str())
                || message.conversation_id != conversation.id
                || !matches!(message.role.as_str(), "user" | "assistant")
                || !matches!(
                    message.status.as_str(),
                    "complete" | "cancelled" | "error" | "interrupted" | "streaming"
                )
                || message.content.chars().count() > 1_000_000
                || message
                    .error
                    .as_ref()
                    .is_some_and(|error| error.len() > 16_000)
                || message.created_at.is_empty()
                || message.created_at.len() > 64
                || previous_position.is_some_and(|previous| message.position <= previous)
                || message.citations.len() > 1_000
            {
                return Err("workspace backup contains an invalid conversation message".to_owned());
            }
            previous_position = Some(message.position);
            for citation in &message.citations {
                if citation.document_id.len() > 128
                    || citation.chunk_id.len() > 128
                    || citation.source_id.len() > 128
                    || citation.filename.len() > 512
                    || citation.excerpt.chars().count() > 100_000
                {
                    return Err("workspace backup contains an invalid citation".to_owned());
                }
            }
        }
    }
    Ok(())
}

fn validated_document_extension(filename: &str) -> Result<&str, String> {
    if filename.is_empty()
        || filename.len() > 512
        || filename == "."
        || filename == ".."
        || filename.contains('/')
        || filename.contains('\\')
        || filename.chars().any(char::is_control)
    {
        return Err("workspace backup contains an unsafe filename".to_owned());
    }
    match Path::new(filename)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("pdf") => Ok("pdf"),
        Some("docx") => Ok("docx"),
        Some("txt") => Ok("txt"),
        Some("md") => Ok("md"),
        Some("markdown") => Ok("markdown"),
        _ => Err("workspace backup contains an unsupported document format".to_owned()),
    }
}

fn prepare_export_paths(destination: &Path, extension: &str) -> Result<(PathBuf, PathBuf), String> {
    if !destination.is_absolute()
        || destination.as_os_str().len() > 4_096
        || destination.extension().and_then(|value| value.to_str()) != Some(extension)
    {
        return Err("selected export path is invalid".to_owned());
    }
    let parent = destination
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .ok_or_else(|| "selected export directory is invalid".to_owned())?;
    let parent = fs::canonicalize(parent)
        .map_err(|_| "selected export directory does not exist".to_owned())?;
    let filename = destination
        .file_name()
        .ok_or_else(|| "selected export filename is invalid".to_owned())?;
    let target = parent.join(filename);
    match fs::symlink_metadata(&target) {
        Ok(_) => return Err("the selected export file already exists".to_owned()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(_) => return Err("selected export path could not be checked".to_owned()),
    }
    let nonce = NEXT_REQUEST_ID.fetch_add(1, Ordering::Relaxed);
    let temporary = parent.join(format!(".rust-rag-{}-{nonce}.tmp", std::process::id()));
    Ok((target, temporary))
}

fn write_user_selected_file(path: &Path, contents: &[u8]) -> Result<(), String> {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .ok_or_else(|| "selected export path is invalid".to_owned())?;
    let (target, temporary) = prepare_export_paths(path, extension)?;
    let mut created_temporary = false;
    let result = (|| {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|_| "export file could not be created".to_owned())?;
        created_temporary = true;
        file.write_all(contents)
            .map_err(|_| "export contents could not be written".to_owned())?;
        file.sync_all()
            .map_err(|_| "export file could not be synchronized".to_owned())?;
        fs::rename(&temporary, &target).map_err(|_| "export file could not be saved".to_owned())
    })();
    if result.is_err() && created_temporary {
        let _ = fs::remove_file(&temporary);
    }
    result
}

fn write_managed_document(path: &Path, contents: &[u8]) -> Result<(), String> {
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
        .map_err(|_| "restored document file could not be created".to_owned())?;
    file.write_all(contents)
        .map_err(|_| "restored document could not be written".to_owned())?;
    file.sync_all()
        .map_err(|_| "restored document could not be synchronized".to_owned())
}

fn hash_file(path: &Path) -> Result<String, String> {
    let mut file = fs::File::open(path).map_err(|_| "source file could not be read".to_owned())?;
    let mut hasher = Sha256::new();
    let mut buffer = [0_u8; 64 * 1024];
    loop {
        let count = file
            .read(&mut buffer)
            .map_err(|_| "source file could not be read".to_owned())?;
        if count == 0 {
            break;
        }
        hasher.update(&buffer[..count]);
    }
    Ok(format!("{:x}", hasher.finalize()))
}

/// Resident embedding runtime paired with the hardware-bounded batch size that
/// must be applied to it.
#[derive(Clone, Copy)]
struct SharedEmbedding<'a> {
    runtime: &'a EmbeddingRuntime,
    batch_size: usize,
}

struct IndexDocumentsJob<'a> {
    app: &'a AppHandle,
    data_dir: &'a Path,
    database_path: &'a Path,
    embedding_model: LocalEmbeddingModel,
    /// Process-wide embedding runtime; one model stays resident across imports.
    embedding: SharedEmbedding<'a>,
    workspace_id: &'a str,
    request_id: &'a str,
    paths: Vec<PathBuf>,
    reindex: bool,
}

fn index_documents_blocking(job: IndexDocumentsJob<'_>) -> Result<Vec<IndexFileResult>, String> {
    let IndexDocumentsJob {
        app,
        data_dir,
        database_path,
        embedding_model,
        embedding,
        workspace_id,
        request_id,
        paths,
        reindex,
    } = job;
    let total = paths.len();
    let mut lease = embedding
        .runtime
        .acquire(
            embedding_model,
            &data_dir.join("models"),
            embedding.batch_size,
        )
        .map_err(|error| error.to_string())?;
    let provider = lease.provider();
    let mut store = Store::open(database_path).map_err(|error| error.to_string())?;
    let mut results = Vec::with_capacity(total);

    for (index, path) in paths.into_iter().enumerate() {
        let filename = file_name(&path)?;
        emit_index_progress(
            app,
            IndexProgress {
                request_id: request_id.to_owned(),
                filename: filename.clone(),
                completed: index,
                total,
                status: IndexStatus::Indexing,
                error: None,
            },
        )?;

        let indexed = validate_document_path(&path).and_then(|()| {
            let canonical = fs::canonicalize(&path)
                .map_err(|_| "selected document could not be located".to_owned())?;
            let metadata = fs::metadata(&canonical)
                .map_err(|_| "selected document metadata could not be read".to_owned())?;
            let source_path = canonical
                .to_str()
                .ok_or_else(|| "selected document path is not valid Unicode".to_owned())?;
            let document =
                ingest_file(&canonical, &IngestionConfig::default()).map_err(|e| e.to_string())?;
            let document_id = document.metadata.id.to_string();
            let outcome = store
                .index_document_in_workspace(
                    &document,
                    provider,
                    IndexingOptions {
                        reindex,
                        ..IndexingOptions::default()
                    },
                    workspace_id,
                    Some(source_path),
                    metadata.len(),
                )
                .map_err(|error| error.to_string())?;
            Ok::<_, String>((document_id, outcome))
        });
        let result = match indexed {
            Ok((document_id, outcome)) => {
                let (status, chunks) = match outcome {
                    IndexOutcome::Indexed { chunks } => (IndexStatus::Indexed, chunks),
                    IndexOutcome::AlreadyIndexed { chunks } => {
                        (IndexStatus::AlreadyIndexed, chunks)
                    }
                    IndexOutcome::Reindexed { chunks } => (IndexStatus::Reindexed, chunks),
                };
                IndexFileResult {
                    filename: filename.clone(),
                    document_id: Some(document_id),
                    chunks,
                    status,
                    error: None,
                }
            }
            Err(error) => IndexFileResult {
                filename: filename.clone(),
                document_id: None,
                chunks: 0,
                status: IndexStatus::Failed,
                error: Some(error),
            },
        };
        emit_index_progress(
            app,
            IndexProgress {
                request_id: request_id.to_owned(),
                filename: filename.clone(),
                completed: index + 1,
                total,
                status: result.status,
                error: result.error.clone(),
            },
        )?;
        results.push(result);
    }
    // Release the shared model only after every document has been embedded.
    drop(lease);
    Ok(results)
}

fn uuid_like_generation_id() -> String {
    format!(
        "request-{}-{}",
        std::process::id(),
        NEXT_REQUEST_ID.fetch_add(1, Ordering::Relaxed)
    )
}

fn open_with_system_handler(path: &Path) -> Result<(), String> {
    #[cfg(target_os = "linux")]
    let mut command = Command::new("xdg-open");
    #[cfg(target_os = "macos")]
    let mut command = Command::new("open");
    #[cfg(target_os = "windows")]
    let mut command = Command::new("explorer.exe");
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    return Err("opening original files is not supported on this platform".to_owned());

    #[cfg(any(target_os = "linux", target_os = "macos", target_os = "windows"))]
    command
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|_| "the system could not open the original document".to_owned())
}

fn credential_status(provider: ProviderKind) -> (bool, Option<String>) {
    if provider.is_local() {
        return (false, None);
    }
    match settings::api_key_is_configured(provider) {
        Ok(configured) => (configured, None),
        Err(error) => (false, Some(error)),
    }
}

struct ChatGenerationJob<'a> {
    app: &'a AppHandle,
    data_dir: &'a Path,
    database_path: &'a Path,
    settings: DesktopSettings,
    request: ChatRequest,
    history: Vec<ChatTurn>,
    provider: Box<dyn LlmProvider>,
    cancellation: rust_rag_providers::CancellationToken,
    /// Process-wide embedding runtime shared with indexing and restore.
    runtime: Arc<EmbeddingRuntime>,
    /// Hardware-bounded batch size handed to the resident provider.
    embedding_batch_size: usize,
}

fn run_chat(job: ChatGenerationJob<'_>) -> Result<(), String> {
    let ChatGenerationJob {
        app,
        data_dir,
        database_path,
        settings,
        request,
        history,
        provider,
        cancellation,
        runtime,
        embedding_batch_size,
    } = job;
    let runtime_builder = Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "chat runtime could not be started".to_owned())?;
    runtime_builder.block_on(async move {
        let embedding_model = settings.embedding_kind()?;
        let model_dir = data_dir.join("models");
        let mut lease = runtime
            .acquire(embedding_model, &model_dir, embedding_batch_size)
            .map_err(|error| error.to_string())?;
        let mut store = Store::open(database_path).map_err(|error| error.to_string())?;
        let options = RagOptions {
            retrieval: SearchOptions {
                top_k: settings.top_k,
                filter: rust_rag_retrieval::SearchFilter {
                    workspace_id: Some(request.workspace_id.clone()),
                    ..rust_rag_retrieval::SearchFilter::default()
                },
                ..SearchOptions::default()
            },
            context_token_budget: settings.context_token_budget,
            generation: GenerationSettings {
                context_window: if settings.provider_kind()? == ProviderKind::Native {
                    settings.native_context_window
                } else {
                    settings.context_window
                },
                max_output_tokens: settings.max_output_tokens,
                temperature: settings.temperature,
            },
        };
        // Retrieval happens before `answer_stream` returns, so the shared model
        // is released as soon as the stream is created: streaming generation
        // must not hold the embedding lock, otherwise a concurrent import or a
        // cached-model release would block for the whole answer.
        let stream = answer_stream(
            &store,
            lease.provider(),
            provider.as_ref(),
            &request.question,
            &history,
            &options,
            cancellation.clone(),
        )
        .await;
        drop(lease);
        let mut stream = match stream {
            Ok(stream) => stream,
            Err(error) => {
                let cancelled = cancellation.is_cancelled();
                let error_text = error.to_string();
                store
                    .update_assistant_message(
                        &request.assistant_message_id,
                        "",
                        if cancelled { "cancelled" } else { "error" },
                        "[]",
                        false,
                        (!cancelled).then_some(error_text.as_str()),
                    )
                    .map_err(|persist_error| persist_error.to_string())?;
                return Err(error_text);
            }
        };
        let mut partial_answer = String::new();
        while let Some(event) = stream.next().await {
            let event = match event {
                Ok(event) => event,
                Err(error) => {
                    let cancelled = cancellation.is_cancelled();
                    let error_text = error.to_string();
                    store
                        .update_assistant_message(
                            &request.assistant_message_id,
                            &partial_answer,
                            if cancelled { "cancelled" } else { "error" },
                            "[]",
                            false,
                            (!cancelled).then_some(error_text.as_str()),
                        )
                        .map_err(|persist_error| persist_error.to_string())?;
                    return Err(error_text);
                }
            };
            match event {
                AnswerEvent::Text(text) => {
                    partial_answer.push_str(&text);
                    store
                        .update_assistant_message(
                            &request.assistant_message_id,
                            &partial_answer,
                            "streaming",
                            "[]",
                            false,
                            None,
                        )
                        .map_err(|error| error.to_string())?;
                    emit_chat(
                        app,
                        ChatEvent {
                            generation_id: request.generation_id.clone(),
                            kind: "text",
                            text: Some(text),
                            answer: None,
                            error: None,
                        },
                    )?;
                }
                AnswerEvent::Completed(answer) => {
                    partial_answer = answer.answer.clone();
                    let answer_payload = RagAnswerPayload::from(answer);
                    let citations_json = serde_json::to_string(&answer_payload.citations)
                        .map_err(|_| "conversation citations could not be saved".to_owned())?;
                    store
                        .update_assistant_message(
                            &request.assistant_message_id,
                            &partial_answer,
                            "complete",
                            &citations_json,
                            answer_payload.insufficient_evidence,
                            None,
                        )
                        .map_err(|error| error.to_string())?;
                    emit_chat(
                        app,
                        ChatEvent {
                            generation_id: request.generation_id.clone(),
                            kind: "completed",
                            text: None,
                            answer: Some(answer_payload),
                            error: None,
                        },
                    )?;
                }
            }
        }
        Ok(())
    })
}

fn validate_chat_request(request: &ChatRequest) -> Result<(), String> {
    for (value, label) in [
        (request.generation_id.as_str(), "generation"),
        (request.workspace_id.as_str(), "workspace"),
        (request.conversation_id.as_str(), "conversation"),
        (request.user_message_id.as_str(), "user message"),
        (request.assistant_message_id.as_str(), "assistant message"),
    ] {
        validate_entity_id(value, label)?;
    }
    if request
        .edit_message_id
        .as_deref()
        .is_some_and(|id| !valid_generation_id(id))
    {
        return Err("message ID is invalid".to_owned());
    }
    if request.question.trim().is_empty() || request.question.chars().count() > MAX_QUESTION_CHARS {
        return Err("question must contain 1 to 10000 characters".to_owned());
    }
    Ok(())
}

fn validate_entity_id(value: &str, label: &str) -> Result<(), String> {
    if valid_generation_id(value) {
        Ok(())
    } else {
        Err(format!("{label} ID is invalid"))
    }
}

fn citation_source_available() -> bool {
    true
}

fn valid_generation_id(value: &str) -> bool {
    (1..=128).contains(&value.len())
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
}

fn authorize_endpoint(
    remote: bool,
    offline_mode: bool,
    confirmed: bool,
    action: &str,
) -> Result<(), String> {
    if !remote {
        return Ok(());
    }
    if offline_mode {
        return Err("offline mode blocks connections to remote endpoints".to_owned());
    }
    if !confirmed {
        return Err(format!("confirm remote provider use before {action}"));
    }
    Ok(())
}

fn validate_document_id(value: &str) -> Result<(), String> {
    if value.starts_with("sha256:")
        && value.len() == 71
        && value[7..].bytes().all(|byte| byte.is_ascii_hexdigit())
    {
        Ok(())
    } else {
        Err("document ID must be a SHA-256 identifier".to_owned())
    }
}

fn validate_document_path(path: &Path) -> Result<(), String> {
    let metadata =
        fs::symlink_metadata(path).map_err(|_| "selected document could not be read".to_owned())?;
    if !metadata.file_type().is_file() {
        return Err("selected path must be a regular file, not a symbolic link".to_owned());
    }
    if metadata.len() > MAX_DOCUMENT_BYTES {
        return Err("document exceeds the 32 MiB import limit".to_owned());
    }
    Ok(())
}

fn file_name(path: &Path) -> Result<String, String> {
    path.file_name()
        .and_then(|name| name.to_str())
        .map(str::to_owned)
        .ok_or_else(|| "selected document has an invalid filename".to_owned())
}

fn emit_index_progress(app: &AppHandle, progress: IndexProgress) -> Result<(), String> {
    app.emit(INDEX_PROGRESS_EVENT, progress)
        .map_err(|_| "indexing progress could not be delivered".to_owned())
}

fn emit_chat(app: &AppHandle, event: ChatEvent) -> Result<(), String> {
    app.emit(CHAT_EVENT, event)
        .map_err(|_| "chat update could not be delivered".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    struct MockWorkspaceEmbedding;

    impl EmbeddingProvider for MockWorkspaceEmbedding {
        fn model_id(&self) -> &str {
            "mock-embedding@1"
        }

        fn dimensions(&self) -> usize {
            2
        }

        fn embed(
            &mut self,
            texts: &[&str],
            _kind: rust_rag_retrieval::InputKind,
        ) -> Result<Vec<Vec<f32>>, rust_rag_retrieval::RetrievalError> {
            Ok(texts.iter().map(|_| vec![1.0, 0.0]).collect())
        }
    }

    #[test]
    fn chat_inputs_are_bounded_and_generation_ids_are_strict() {
        let request = ChatRequest {
            generation_id: "chat-1".to_owned(),
            workspace_id: "default".to_owned(),
            conversation_id: "conversation-1".to_owned(),
            user_message_id: "user-1".to_owned(),
            assistant_message_id: "assistant-1".to_owned(),
            edit_message_id: None,
            question: "What is in the document?".to_owned(),
            confirm_remote: false,
            model: "qwen2.5:3b".to_owned(),
            provider: None,
        };
        assert!(validate_chat_request(&request).is_ok());
        assert!(valid_generation_id("valid_id-1"));
        assert!(!valid_generation_id("../secret"));

        let oversized = ChatRequest {
            question: "x".repeat(MAX_QUESTION_CHARS + 1),
            ..request
        };
        assert!(validate_chat_request(&oversized).is_err());
    }

    #[test]
    fn chat_events_serialize_answer_and_citation_fields_for_typescript() {
        let event = ChatEvent {
            generation_id: "generation-1".to_owned(),
            kind: "completed",
            text: None,
            answer: Some(
                RagAnswer {
                    answer: "Answer".to_owned(),
                    citations: vec![Citation {
                        source_id: "S1".to_owned(),
                        document_id: "sha256:document".to_owned(),
                        chunk_id: "chunk-1".to_owned(),
                        filename: "guide.pdf".to_owned(),
                        page_number: Some(3),
                        excerpt: "Relevant excerpt".to_owned(),
                    }],
                    insufficient_evidence: false,
                }
                .into(),
            ),
            error: None,
        };
        let value = serde_json::to_value(event).expect("chat event should serialize");

        assert_eq!(value["generationId"], "generation-1");
        assert_eq!(value["answer"]["insufficientEvidence"], false);
        assert_eq!(value["answer"]["citations"][0]["sourceId"], "S1");
        assert_eq!(value["answer"]["citations"][0]["pageNumber"], 3);
        assert!(value["answer"].get("insufficient_evidence").is_none());
    }

    #[test]
    fn document_ids_are_sha256_only() {
        assert!(validate_document_id(&format!("sha256:{}", "a".repeat(64))).is_ok());
        assert!(validate_document_id("invalid-id").is_err());
        assert!(validate_document_path(&std::env::temp_dir()).is_err());
    }

    #[test]
    fn workspace_backup_restores_conversations_and_rejects_unsafe_entries() {
        let directory =
            std::env::temp_dir().join(format!("rust-rag-backup-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory).expect("test directory should be created");
        let result = {
            let database_path = directory.join("index.sqlite3");
            let mut store = Store::open(&database_path).expect("database should open");
            store
                .create_workspace("workspace-1", "Research")
                .expect("workspace should be created");
            let source_path = directory.join("report.txt");
            fs::write(&source_path, "A report with a verifiable source excerpt.")
                .expect("source document should be created");
            let indexed_document = ingest_file(&source_path, &IngestionConfig::default())
                .expect("source document should ingest");
            let file_size = fs::metadata(&source_path)
                .expect("source metadata should be available")
                .len();
            store
                .index_document_in_workspace(
                    &indexed_document,
                    &mut MockWorkspaceEmbedding,
                    IndexingOptions::default(),
                    "workspace-1",
                    source_path.to_str(),
                    file_size,
                )
                .expect("source document should be indexed");
            store
                .restore_conversation(
                    "conversation-1",
                    "workspace-1",
                    "Evidence review",
                    "2026-01-02T03:04:05Z",
                    "2026-01-02T03:06:05Z",
                    &[
                        rust_rag_retrieval::StoredMessage {
                            id: "message-1".to_owned(),
                            conversation_id: "conversation-1".to_owned(),
                            position: 0,
                            role: "user".to_owned(),
                            content: "What does the report say?".to_owned(),
                            status: "complete".to_owned(),
                            citations_json: "[]".to_owned(),
                            insufficient_evidence: false,
                            error: None,
                            created_at: "2026-01-02T03:04:05Z".to_owned(),
                        },
                        rust_rag_retrieval::StoredMessage {
                            id: "message-2".to_owned(),
                            conversation_id: "conversation-1".to_owned(),
                            position: 1,
                            role: "assistant".to_owned(),
                            content: "The response was cancelled.".to_owned(),
                            status: "cancelled".to_owned(),
                            citations_json: serde_json::to_string(&[CitationPayload {
                                source_id: "S1".to_owned(),
                                document_id: "sha256:historical".to_owned(),
                                chunk_id: "chunk-1".to_owned(),
                                filename: "report.pdf".to_owned(),
                                page_number: Some(4),
                                excerpt: "Historical excerpt".to_owned(),
                                source_available: false,
                            }])
                            .expect("citation should serialize"),
                            insufficient_evidence: false,
                            error: None,
                            created_at: "2026-01-02T03:05:05Z".to_owned(),
                        },
                    ],
                )
                .expect("conversation should be stored");
            drop(store);

            let archive_path = directory.join("backup.zip");
            create_workspace_backup(&database_path, "workspace-1", &archive_path)
                .expect("workspace backup should be created");
            let manifest =
                validate_workspace_backup(&archive_path).expect("backup should validate");
            assert_eq!(manifest.conversations.len(), 1);
            assert_eq!(
                manifest.conversations[0].messages[0].content,
                "What does the report say?"
            );
            assert_eq!(manifest.conversations[0].created_at, "2026-01-02T03:04:05Z");

            let restored_database = directory.join("restored.sqlite3");
            let manifest =
                validate_workspace_backup(&archive_path).expect("backup should validate");
            let mut mock_embedding = MockWorkspaceEmbedding;
            let restored = restore_workspace_backup_with_provider(
                &directory.join("restore-data"),
                &restored_database,
                &archive_path,
                "restored-1",
                "Restored research",
                manifest,
                || Ok(Some(&mut mock_embedding as &mut dyn EmbeddingProvider)),
            )
            .expect("workspace should restore using the deterministic test embedding");
            assert_eq!(restored.name, "Restored research");
            let restored_store =
                Store::open(&restored_database).expect("restored database should open");
            let restored_documents = restored_store
                .list_documents_in_workspace(
                    "restored-1",
                    DocumentListOptions {
                        query: None,
                        file_type: None,
                        sort_by: "filename",
                        descending: false,
                        limit: 10,
                        offset: 0,
                    },
                )
                .expect("restored document should be queryable");
            assert_eq!(restored_documents.len(), 1);
            assert!(
                restored_documents[0]
                    .source_path
                    .as_deref()
                    .is_some_and(|path| Path::new(path).is_file())
            );
            let restored_conversations = restored_store
                .list_conversations("restored-1", None, 10, 0)
                .expect("restored conversation should be queryable");
            assert_eq!(restored_conversations.len(), 1);
            assert_eq!(restored_conversations[0].title, "Evidence review");
            let restored_messages = restored_store
                .conversation_messages("restored-1", &restored_conversations[0].id)
                .expect("restored messages should be queryable");
            assert_eq!(restored_messages[0].content, "What does the report say?");
            assert_eq!(restored_messages[0].created_at, "2026-01-02T03:04:05Z");
            assert_eq!(restored_messages[1].status, "cancelled");
            let citations: Vec<CitationPayload> =
                serde_json::from_str(&restored_messages[1].citations_json)
                    .expect("citation JSON should remain structured");
            assert_eq!(citations[0].source_id, "S1");
            assert!(!citations[0].source_available);

            let unsafe_archive_path = directory.join("unsafe.zip");
            let manifest = WorkspaceBackupManifest {
                format_version: 1,
                workspace_name: "Unsafe".to_owned(),
                documents: Vec::new(),
                conversations: Vec::new(),
            };
            let file =
                fs::File::create(&unsafe_archive_path).expect("unsafe archive should be created");
            let mut archive = ZipWriter::new(file);
            archive
                .start_file("../escape.txt", SimpleFileOptions::default())
                .expect("unsafe entry should be written");
            archive
                .write_all(b"not extracted")
                .expect("unsafe entry should be written");
            archive
                .start_file("workspace.json", SimpleFileOptions::default())
                .expect("manifest entry should be written");
            archive
                .write_all(&serde_json::to_vec(&manifest).expect("manifest should encode"))
                .expect("manifest should be written");
            archive
                .finish()
                .expect("unsafe archive should be finalized");
            assert!(validate_workspace_backup(&unsafe_archive_path).is_err());
            Ok::<(), String>(())
        };
        let cleanup = fs::remove_dir_all(&directory);
        assert!(cleanup.is_ok(), "test directory should be removed");
        result.expect("backup/restore scenario should succeed");
    }

    #[test]
    fn offline_mode_and_missing_confirmation_block_remote_ipc() {
        assert!(authorize_endpoint(false, true, false, "sending").is_ok());
        assert!(authorize_endpoint(true, true, true, "sending").is_err());
        assert!(authorize_endpoint(true, false, false, "sending").is_err());
        assert!(authorize_endpoint(true, false, true, "sending").is_ok());
    }

    #[test]
    fn model_download_requires_online_mode_and_explicit_confirmation() {
        let settings = DesktopSettings::default();
        assert!(authorize_model_download(&settings, true).is_err());
        let online = DesktopSettings {
            offline_mode: false,
            ..settings
        };
        assert!(authorize_model_download(&online, false).is_err());
        assert!(authorize_model_download(&online, true).is_ok());
    }

    #[test]
    fn model_management_rejects_non_loopback_ollama_endpoints() {
        let remote = DesktopSettings {
            endpoint: "https://example.com".to_owned(),
            ..DesktopSettings::default()
        };
        assert!(management_endpoint(&remote).is_err());
        let local = DesktopSettings::default();
        assert_eq!(
            management_endpoint(&local)
                .expect("local endpoint should be accepted")
                .host_str(),
            Some("127.0.0.1")
        );
    }

    #[test]
    fn custom_ollama_model_names_are_bounded_and_path_safe() {
        for valid in ["qwen3:1.7b", "organization/model:Q4_K_M", "custom-model_v2"] {
            assert!(validate_ollama_model_name(valid).is_ok());
        }
        for invalid in ["", "../model", "/model", "model//tag", "bad name", "name?x"] {
            assert!(validate_ollama_model_name(invalid).is_err());
        }
        assert!(validate_ollama_model_name(&"a".repeat(129)).is_err());
    }

    #[test]
    fn ollama_inventory_uses_actual_quantization_metadata() {
        let tags: OllamaTags = serde_json::from_str(
            r#"{"models":[{"name":"qwen3:1.7b","model":"qwen3:1.7b","size":1200,"digest":"sha256:test","modified_at":"2026-01-01T00:00:00Z","details":{"family":"qwen3","parameter_size":"1.7B","quantization_level":"Q4_K_M"}}]}"#,
        )
        .expect("Ollama metadata should parse");
        assert_eq!(tags.models[0].details.parameter_size, "1.7B");
        assert_eq!(tags.models[0].details.quantization_level, "Q4_K_M");
        assert_eq!(tags.models[0].size, 1200);
    }

    #[test]
    fn app_state_shares_one_embedding_runtime_and_bounds_the_batch_size() {
        let directory =
            std::env::temp_dir().join(format!("rust-rag-state-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory).expect("test directory should be created");
        let state = AppState::new(directory.clone(), DesktopSettings::default());

        // Startup detection supplies a usable, hardware-bounded batch size.
        assert!(
            (1..=crate::hardware::MAX_EMBEDDING_BATCH_SIZE).contains(&state.embedding_batch_size())
        );
        // A zero or missing value can never reach the provider.
        state.set_embedding_batch_size(0);
        assert_eq!(state.embedding_batch_size(), 1);
        state.set_embedding_batch_size(8);
        assert_eq!(state.embedding_batch_size(), 8);

        // Every command clones the same runtime, so one model stays resident and
        // no weights are loaded until the first embedding operation runs.
        let shared = Arc::clone(&state.embedding_runtime);
        assert!(Arc::ptr_eq(&shared, &state.embedding_runtime));
        assert!(!shared.is_loaded());
        assert_eq!(shared.initialization_count(), 0);
        assert!(!shared.release());

        let _ = fs::remove_dir_all(&directory);
    }

    #[test]
    fn hardware_batch_size_never_exceeds_the_supported_range() {
        use crate::hardware::{
            CpuInfo, DiskInfo, HardwareProfile, MemoryInfo, PerformanceProfile,
            embedding_batch_size_for,
        };

        let profile = |total: Option<u64>| HardwareProfile {
            cpu: CpuInfo {
                architecture: "x86_64".to_owned(),
                brand: Some("Mock CPU".to_owned()),
                logical_cores: Some(8),
                physical_cores: Some(4),
            },
            memory: MemoryInfo {
                total_bytes: total,
                available_bytes: total,
            },
            disk: DiskInfo {
                total_bytes: Some(512 * 1024 * 1024 * 1024),
                available_bytes: Some(256 * 1024 * 1024 * 1024),
            },
            gpus: Vec::new(),
            detection_notes: Vec::new(),
        };

        // Unknown memory stays conservative, roomy memory reaches the ceiling and
        // both stay inside the bounds the provider and the UI accept.
        let unknown = embedding_batch_size_for(&profile(None), PerformanceProfile::Balanced)
            .expect("unknown memory should still produce a batch size");
        let roomy = embedding_batch_size_for(
            &profile(Some(64 * 1024 * 1024 * 1024)),
            PerformanceProfile::Balanced,
        )
        .expect("roomy memory should produce a batch size");
        assert_eq!(unknown, 4);
        assert!((1..=crate::hardware::MAX_EMBEDDING_BATCH_SIZE).contains(&roomy));
        assert!(roomy > unknown);
    }

    #[test]
    fn saved_performance_profile_drives_startup_batch_size() {
        let directory =
            std::env::temp_dir().join(format!("rust-rag-profile-test-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&directory).expect("test directory should be created");

        // A custom batch override persisted before restart must be applied at
        // startup instead of the default profile.
        let custom = DesktopSettings {
            performance_profile: "custom".to_owned(),
            custom_embedding_batch_size: Some(2),
            ..DesktopSettings::default()
        };
        let state = AppState::new(directory.clone(), custom);
        assert_eq!(state.embedding_batch_size(), 2);
        // The runtime has not loaded weights, so releasing is a safe no-op that
        // never touches active jobs.
        assert!(!state.embedding_runtime.release());

        // An unreadable profile falls back to a bounded batch size, not a panic.
        let invalid = DesktopSettings {
            performance_profile: "turbo".to_owned(),
            ..DesktopSettings::default()
        };
        let fallback = AppState::new(directory.clone(), invalid);
        assert!(
            (1..=crate::hardware::MAX_EMBEDDING_BATCH_SIZE)
                .contains(&fallback.embedding_batch_size())
        );

        let _ = fs::remove_dir_all(&directory);
    }
}
