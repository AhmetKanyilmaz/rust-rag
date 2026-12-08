use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::str::FromStr;
use std::sync::Arc;
use std::sync::MutexGuard;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures_util::StreamExt;
use rust_rag_application::{AnswerEvent, ChatTurn, Citation, RagAnswer, RagOptions, answer_stream};
use rust_rag_ingestion::{IngestionConfig, ingest_file};
use rust_rag_providers::{
    GenerationSettings, LlmProvider, OllamaProvider, ProviderConfig, ProviderKind,
    cancellation_token,
};
use rust_rag_retrieval::{
    FastEmbedProvider, IndexOutcome, IndexingOptions, LocalEmbeddingModel,
    ModelDownloadProgress as EmbeddingDownloadProgress, SearchOptions, Store, delete_model_cache,
    download_model_with_progress, embedding_models, model_has_integrity_manifest,
    model_is_downloaded, verify_model_integrity,
};
use serde::{Deserialize, Serialize};
use sysinfo::{Disks, System};
use tauri::{AppHandle, Emitter, State};
use tokio::runtime::Builder;
use url::Url;

use crate::AppState;
use crate::settings::{self, DesktopSettings, SettingsResponse};

const INDEX_PROGRESS_EVENT: &str = "rust-rag://index-progress";
const CHAT_EVENT: &str = "rust-rag://chat";
const MODEL_DOWNLOAD_EVENT: &str = "rust-rag://model-download";
const MAX_FILES_PER_IMPORT: usize = 100;
const MAX_DOCUMENT_BYTES: u64 = 32 * 1024 * 1024;
const MAX_QUESTION_CHARS: usize = 10_000;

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
    pub question: String,
    pub history: Vec<ChatTurn>,
    pub confirm_remote: bool,
    pub model: String,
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

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct CitationPayload {
    source_id: String,
    document_id: String,
    chunk_id: String,
    filename: String,
    page_number: Option<u32>,
    excerpt: String,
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
        return Err("Ollama does not use a remote API key".to_owned());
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
        return Err("Ollama does not use a remote API key".to_owned());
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
pub async fn index_documents(
    app: AppHandle,
    state: State<'_, AppState>,
    request_id: String,
    paths: Vec<PathBuf>,
) -> Result<Vec<IndexFileResult>, String> {
    if !valid_generation_id(&request_id) {
        return Err("indexing request ID is invalid".to_owned());
    }
    if paths.is_empty() || paths.len() > MAX_FILES_PER_IMPORT {
        return Err("select between 1 and 100 documents".to_owned());
    }
    let settings = settings_lock(&state)?.clone();
    let embedding_model = settings.embedding_kind()?;
    let data_dir = state.data_dir.clone();
    let database_path = state.database_path.clone();
    let total = paths.len();
    tauri::async_runtime::spawn_blocking(move || {
        let mut provider = FastEmbedProvider::open(
            embedding_model,
            &data_dir.join("models"),
            IndexingOptions::default().batch_size,
        )
        .map_err(|error| error.to_string())?;
        let mut store = Store::open(database_path).map_err(|error| error.to_string())?;
        let mut results = Vec::with_capacity(total);

        for (index, path) in paths.into_iter().enumerate() {
            let filename = file_name(&path)?;
            emit_index_progress(
                &app,
                IndexProgress {
                    request_id: request_id.clone(),
                    filename: filename.clone(),
                    completed: index,
                    total,
                    status: IndexStatus::Indexing,
                    error: None,
                },
            )?;

            let indexed = validate_document_path(&path)
                .and_then(|()| {
                    ingest_file(&path, &IngestionConfig::default()).map_err(|e| e.to_string())
                })
                .and_then(|document| {
                    let document_id = document.metadata.id.to_string();
                    store
                        .index_document(&document, &mut provider, IndexingOptions::default())
                        .map(|outcome| (document_id, outcome))
                        .map_err(|error| error.to_string())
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
                &app,
                IndexProgress {
                    request_id: request_id.clone(),
                    filename: filename.clone(),
                    completed: index + 1,
                    total,
                    status: result.status,
                    error: result.error.clone(),
                },
            )?;
            results.push(result);
        }
        Ok(results)
    })
    .await
    .map_err(|_| "document indexing worker failed".to_owned())?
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
    let endpoint = management_endpoint(&settings);
    let (ollama_installed, ollama_version) =
        tauri::async_runtime::spawn_blocking(detect_ollama_installation)
            .await
            .map_err(|_| "Ollama installation check worker failed".to_owned())?;

    let mut system = System::new_all();
    system.refresh_memory();
    let disks = Disks::new_with_refreshed_list();
    let available_disk_bytes = disks
        .list()
        .iter()
        .filter(|disk| data_dir.starts_with(disk.mount_point()))
        .max_by_key(|disk| disk.mount_point().components().count())
        .map(|disk| disk.available_space());
    let cpu_cores = std::thread::available_parallelism()
        .map(usize::from)
        .map_err(|_| "available CPU count could not be determined".to_owned())?;

    let (ollama_running, installed_models, ollama_error) = match endpoint {
        Ok(endpoint) => {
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
        Err(error) => (false, Vec::new(), Some(error)),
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
            let mut provider = FastEmbedProvider::open(model, &cache_dir, 16)
                .map_err(|error| error.to_string())?;
            store
                .reindex_embeddings(&mut provider, 16)
                .map_err(|error| error.to_string())?;
        } else {
            FastEmbedProvider::open(model, &cache_dir, 16).map_err(|error| error.to_string())?;
        }
        settings::save(&settings_path, &saved_settings)
    })
    .await
    .map_err(|_| "embedding model selection worker failed".to_owned())??;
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
        delete_model_cache(model, &cache_dir).map_err(|error| error.to_string())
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
    let provider = create_provider(&settings)?;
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
pub fn start_chat(
    app: AppHandle,
    state: State<'_, AppState>,
    request: ChatRequest,
) -> Result<String, String> {
    validate_chat_request(&request)?;
    let mut settings = settings_lock(&state)?.clone();
    if request.model.trim().is_empty() || request.model.len() > 256 {
        return Err("model name must contain 1 to 256 characters".to_owned());
    }
    settings.model = request.model.clone();
    let provider = create_provider(&settings)?;
    authorize_endpoint(
        provider.endpoint_is_remote(),
        settings.offline_mode,
        request.confirm_remote,
        "sending this question",
    )?;
    let generation_id = request.generation_id.clone();
    let cancellation = cancellation_token();
    {
        let mut jobs = state
            .jobs
            .lock()
            .map_err(|_| "generation state is unavailable".to_owned())?;
        if jobs.contains_key(&generation_id) {
            return Err("generation ID is already active".to_owned());
        }
        jobs.insert(generation_id.clone(), cancellation.clone());
    }

    let data_dir = state.data_dir.clone();
    let database_path = state.database_path.clone();
    let jobs = std::sync::Arc::clone(&state.jobs);
    let app_handle = app.clone();
    let worker_generation_id = generation_id.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let cancellation_observer = cancellation.clone();
        let outcome = run_chat(
            &app_handle,
            &data_dir,
            &database_path,
            settings,
            request,
            provider,
            cancellation,
        );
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

fn create_provider(settings: &DesktopSettings) -> Result<Box<dyn LlmProvider>, String> {
    settings.validate()?;
    let kind = settings.provider_kind()?;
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

fn credential_status(provider: ProviderKind) -> (bool, Option<String>) {
    if provider.is_local() {
        return (false, None);
    }
    match settings::api_key_is_configured(provider) {
        Ok(configured) => (configured, None),
        Err(error) => (false, Some(error)),
    }
}

fn run_chat(
    app: &AppHandle,
    data_dir: &Path,
    database_path: &Path,
    settings: DesktopSettings,
    request: ChatRequest,
    provider: Box<dyn LlmProvider>,
    cancellation: rust_rag_providers::CancellationToken,
) -> Result<(), String> {
    let runtime = Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|_| "chat runtime could not be started".to_owned())?;
    runtime.block_on(async move {
        let embedding_model = settings.embedding_kind()?;
        let mut embedding_provider = FastEmbedProvider::open(
            embedding_model,
            &data_dir.join("models"),
            IndexingOptions::default().batch_size,
        )
        .map_err(|error| error.to_string())?;
        let store = Store::open(database_path).map_err(|error| error.to_string())?;
        let options = RagOptions {
            retrieval: SearchOptions {
                top_k: settings.top_k,
                ..SearchOptions::default()
            },
            context_token_budget: settings.context_token_budget,
            generation: GenerationSettings {
                context_window: settings.context_window,
                max_output_tokens: settings.max_output_tokens,
                temperature: settings.temperature,
            },
        };
        let mut stream = answer_stream(
            &store,
            &mut embedding_provider,
            provider.as_ref(),
            &request.question,
            &request.history,
            &options,
            cancellation,
        )
        .await
        .map_err(|error| error.to_string())?;
        while let Some(event) = stream.next().await {
            match event.map_err(|error| error.to_string())? {
                AnswerEvent::Text(text) => emit_chat(
                    app,
                    ChatEvent {
                        generation_id: request.generation_id.clone(),
                        kind: "text",
                        text: Some(text),
                        answer: None,
                        error: None,
                    },
                )?,
                AnswerEvent::Completed(answer) => emit_chat(
                    app,
                    ChatEvent {
                        generation_id: request.generation_id.clone(),
                        kind: "completed",
                        text: None,
                        answer: Some(answer.into()),
                        error: None,
                    },
                )?,
            }
        }
        Ok(())
    })
}

fn validate_chat_request(request: &ChatRequest) -> Result<(), String> {
    if !valid_generation_id(&request.generation_id) {
        return Err("generation ID is invalid".to_owned());
    }
    if request.question.trim().is_empty() || request.question.chars().count() > MAX_QUESTION_CHARS {
        return Err("question must contain 1 to 10000 characters".to_owned());
    }
    if request.history.len() > 8
        || request.history.iter().any(|turn| {
            turn.question.chars().count() > 4_000 || turn.answer.chars().count() > 4_000
        })
    {
        return Err("chat history exceeds the supported size".to_owned());
    }
    Ok(())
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

    #[test]
    fn chat_inputs_are_bounded_and_generation_ids_are_strict() {
        let request = ChatRequest {
            generation_id: "chat-1".to_owned(),
            question: "What is in the document?".to_owned(),
            history: Vec::new(),
            confirm_remote: false,
            model: "qwen2.5:3b".to_owned(),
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
}
