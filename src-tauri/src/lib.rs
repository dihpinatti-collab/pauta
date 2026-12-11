pub mod assistant;
pub mod attachments;
#[cfg(feature = "desktop")]
pub mod commands;
pub mod config;
pub mod db;
pub mod error;
pub mod links;
pub mod live;
pub mod mail;
pub mod meetings;
pub mod norms;
pub mod openai;
pub mod secrets;

#[cfg(feature = "desktop")]
use std::sync::Arc;
#[cfg(feature = "desktop")]
use std::time::Duration;

#[cfg(feature = "desktop")]
use tauri::{webview::NewWindowResponse, Emitter, WebviewUrl, WebviewWindowBuilder};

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
    // Retenção automática de 90 dias executada imediatamente na abertura do app.
    let _ = database.purge_expired_meetings();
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

            // Retenção automática de 90 dias para reuniões a cada 6 horas.
            let db_retention = Arc::clone(&database);
            tauri::async_runtime::spawn(async move {
                loop {
                    tokio::time::sleep(Duration::from_secs(6 * 3600)).await;
                    let _ = db_retention.purge_expired_meetings();
                }
            });

            let main_window =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title("Pauta — Entrada")
                    .inner_size(1440.0, 900.0)
                    .min_inner_size(820.0, 600.0)
                    .decorations(false)
                    .transparent(true)
                    .resizable(true)
                    .center()
                    .on_navigation(|url| crate::links::is_allowed_app_origin(url))
                    .on_new_window(|_url, _features| NewWindowResponse::Deny)
                    .build()?;

            // Aplica Mica/Acrylic nativo do Windows 11 somente na moldura; fallback para --chrome-solid.
            #[cfg(target_os = "windows")]
            {
                let applied = window_vibrancy::apply_mica(&main_window, Some(false))
                    .or_else(|_| {
                        window_vibrancy::apply_acrylic(&main_window, Some((236, 241, 245, 200)))
                    })
                    .is_ok();
                let _ = main_window.eval(if applied {
                    "document.documentElement.classList.add('vibrancy-on');"
                } else {
                    "document.documentElement.classList.add('vibrancy-off');"
                });
            }
            #[cfg(not(target_os = "windows"))]
            {
                let _ = main_window.eval("document.documentElement.classList.add('vibrancy-off');");
            }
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
            commands::get_preferences,
            commands::set_mark_read_on_server,
            commands::send_reply,
            commands::send_forward,
            commands::send_new_email,
            commands::archive_message,
            commands::delete_message,
            commands::open_attachment,
            commands::reveal_attachment_in_folder,
            commands::open_external_link,
        ])
        .run(tauri::generate_context!())
        .expect("Erro ao executar Pauta");
}
