mod commands;
mod settings;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use rust_rag_providers::CancellationToken;
use rust_rag_retrieval::Store;
use settings::DesktopSettings;
use tauri::{Manager, Wry};

pub(crate) struct AppState {
    data_dir: PathBuf,
    database_path: PathBuf,
    settings_path: PathBuf,
    settings: Mutex<DesktopSettings>,
    jobs: Arc<Mutex<HashMap<String, CancellationToken>>>,
    download_jobs: Arc<Mutex<HashMap<String, Arc<AtomicBool>>>>,
}

impl AppState {
    fn new(data_dir: PathBuf, settings: DesktopSettings) -> Self {
        Self {
            database_path: data_dir.join("index.sqlite3"),
            settings_path: data_dir.join("settings.json"),
            data_dir,
            settings: Mutex::new(settings),
            jobs: Arc::default(),
            download_jobs: Arc::default(),
        }
    }
}

pub fn run() -> Result<(), tauri::Error> {
    tauri::Builder::<Wry>::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let settings_path = data_dir.join("settings.json");
            let settings = settings::load(&settings_path).map_err(std::io::Error::other)?;
            let mut store =
                Store::open(data_dir.join("index.sqlite3")).map_err(std::io::Error::other)?;
            store
                .recover_interrupted_messages()
                .map_err(std::io::Error::other)?;
            if !app.manage(AppState::new(data_dir, settings)) {
                return Err(
                    std::io::Error::other("desktop application state already exists").into(),
                );
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_settings,
            commands::save_settings,
            commands::remove_api_key,
            commands::list_documents,
            commands::list_workspaces,
            commands::create_workspace,
            commands::rename_workspace,
            commands::delete_workspace,
            commands::list_workspace_documents,
            commands::remove_workspace_document,
            commands::list_conversations,
            commands::create_conversation,
            commands::get_conversation_messages,
            commands::rename_conversation,
            commands::delete_conversation,
            commands::export_conversation,
            commands::write_export_file,
            commands::backup_workspace,
            commands::restore_workspace,
            commands::preview_document,
            commands::preview_workspace_document,
            commands::index_documents,
            commands::reindex_workspace_document,
            commands::open_original_document,
            commands::delete_document,
            commands::list_embedding_models,
            commands::get_system_overview,
            commands::download_embedding_model,
            commands::delete_embedding_model_cache,
            commands::verify_embedding_model,
            commands::select_embedding_model,
            commands::list_local_models,
            commands::pull_local_model,
            commands::delete_local_model,
            commands::cancel_model_download,
            commands::check_provider,
            commands::list_provider_models,
            commands::start_chat,
            commands::cancel_chat
        ])
        .run(tauri::generate_context!())
}
