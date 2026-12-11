pub mod attachments;
#[cfg(feature = "desktop")]
pub mod commands;
pub mod config;
pub mod db;
pub mod error;
pub mod links;
pub mod mail;
pub mod secrets;

#[cfg(feature = "desktop")]
use std::sync::Arc;
#[cfg(feature = "desktop")]
use std::time::Duration;

#[cfg(feature = "desktop")]
use tauri::{Emitter, WebviewUrl, WebviewWindowBuilder};

#[cfg(feature = "desktop")]
use crate::commands::AppState;
#[cfg(feature = "desktop")]
use crate::config::db_path;
#[cfg(feature = "desktop")]
use crate::db::Database;
#[cfg(feature = "desktop")]
use crate::mail::sync::{new_status_map, sync_all_accounts};
#[cfg(feature = "desktop")]
use crate::secrets::TokenCache;

#[cfg(feature = "desktop")]
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let path = db_path().expect("Não foi possível preparar %APPDATA%\\Pauta");
    let database = Arc::new(Database::open(&path).expect("Falha ao abrir banco SQLite do Pauta"));
    let statuses = new_status_map();
    let token_cache = TokenCache::new();

    let state = AppState {
        db: Arc::clone(&database),
        statuses: Arc::clone(&statuses),
        token_cache: Arc::clone(&token_cache),
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(state)
        .setup(move |app| {
            let handle = app.handle().clone();
            let db_bg = Arc::clone(&database);
            let statuses_bg = Arc::clone(&statuses);
            let token_cache_bg = Arc::clone(&token_cache);

            // Sincronização automática na abertura e a cada 2 minutos.
            tauri::async_runtime::spawn(async move {
                loop {
                    let _ = sync_all_accounts(
                        Arc::clone(&db_bg),
                        Arc::clone(&statuses_bg),
                        Arc::clone(&token_cache_bg),
                    )
                    .await;
                    let _ = handle.emit("pauta://sync-updated", ());
                    tokio::time::sleep(Duration::from_secs(120)).await;
                }
            });

            let _main_window =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title("Pauta — Livro de Protocolo")
                    .inner_size(1340.0, 840.0)
                    .min_inner_size(900.0, 600.0)
                    .decorations(false)
                    .transparent(false)
                    .resizable(true)
                    .center()
                    .on_navigation(|url| crate::links::is_allowed_app_origin(url))
                    .build()?;
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_info,
            commands::list_accounts,
            commands::get_sync_status,
            commands::add_password_account,
            commands::start_microsoft_oauth,
            commands::remove_account,
            commands::sync_now,
            commands::list_messages,
            commands::get_message,
            commands::get_inbox_counts,
            commands::open_attachment,
            commands::reveal_attachment_in_folder,
            commands::open_external_link,
        ])
        .run(tauri::generate_context!())
        .expect("Erro ao executar Pauta");
}
