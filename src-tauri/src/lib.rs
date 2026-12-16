pub mod assistant;
pub mod attachments;
pub mod audio;
#[cfg(feature = "desktop")]
pub mod commands;
#[cfg(feature = "desktop")]
pub mod commands_meetings;
pub mod config;
pub mod db;
pub mod error;
pub mod jobs;
pub mod links;
pub mod logging;
pub mod live;
pub mod live_state;
pub mod mail;
pub mod mcp;
pub mod meetings;
pub mod norms;
pub mod openai;
pub mod secrets;
pub mod single_instance;
pub mod transcription;
#[cfg(feature = "desktop")]
pub mod tray;

#[cfg(feature = "desktop")]
use std::sync::Arc;
#[cfg(feature = "desktop")]
use std::time::Duration;

#[cfg(feature = "desktop")]
use tauri::{webview::NewWindowResponse, Emitter, Manager, WebviewUrl, WebviewWindowBuilder, WindowEvent};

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

/// A retenção de 90 dias e a exclusão valem também para o áudio: some a gravação de
/// toda reunião que não existe mais no banco.
#[cfg(feature = "desktop")]
fn sweep_recordings(db: &Database) {
    if let Ok(base) = crate::audio::recording::recordings_dir() {
        let _ = crate::audio::recording::sweep(&base, |id| db.meeting_exists(id).unwrap_or(true));
    }
}

/// Ícones da janela nos tamanhos que o Windows mostra: 16 px na barra de título e 24 px na
/// barra de tarefas (em 100%). O Tauri só manda o de 32 px, que o Windows reduz e borra; os
/// desenhos de cada tamanho já estão no executável.
#[cfg(all(feature = "desktop", windows))]
fn use_exact_icons(w: &tauri::WebviewWindow) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetSystemMetrics, GetWindowLongPtrW, LoadImageW, SendMessageW, GWLP_HINSTANCE, ICON_BIG, ICON_SMALL, IMAGE_ICON,
        LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON, WM_SETICON,
    };
    /// Número do ícone no executável, dado pelo tauri-build.
    const APP_ICON: usize = 32512;
    let Ok(h) = w.hwnd() else { return };
    let hwnd = h.0 as windows_sys::Win32::Foundation::HWND;
    unsafe {
        let exe = GetWindowLongPtrW(hwnd, GWLP_HINSTANCE) as windows_sys::Win32::Foundation::HINSTANCE;
        let taskbar = GetSystemMetrics(SM_CXICON) * 3 / 4;
        for (kind, px) in [(ICON_SMALL, GetSystemMetrics(SM_CXSMICON)), (ICON_BIG, taskbar)] {
            let icon = LoadImageW(exe, APP_ICON as *const u16, IMAGE_ICON, px, px, LR_DEFAULTCOLOR);
            if icon.is_null() {
                log::warn!("ícone de {px} px não encontrado no executável; fica o de 32 px");
                continue;
            }
            SendMessageW(hwnd, WM_SETICON, kind as usize, icon as isize);
        }
    }
}

#[cfg(feature = "desktop")]
#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Antes de tudo: uma segunda cópia só acorda a primeira e sai. Ela não pode chegar a
    // `close_orphan_meetings`, que encerraria a reunião que a primeira está gravando.
    let Some(instance) = single_instance::acquire(single_instance::APP_NAME) else {
        return;
    };
    let path = db_path().expect("Não foi possível preparar %APPDATA%\\Pauta");
    let database = Arc::new(Database::open(&path).expect("Falha ao abrir banco SQLite do Pauta"));
    // Nenhuma reunião grava ainda: as que ficaram sem fim (app fechado no meio) deixam de
    // aparecer como "ao vivo".
    let _ = database.close_orphan_meetings();
    // Retenção automática de 90 dias executada imediatamente na abertura do app.
    let _ = database.purge_expired_meetings();
    sweep_recordings(&database);
    let _ = database.seed_own_sample_norms();
    let statuses = new_status_map();
    let token_cache = TokenCache::new();

    let state = AppState {
        db: Arc::clone(&database),
        statuses: Arc::clone(&statuses),
        token_cache: Arc::clone(&token_cache),
    };

    tauri::Builder::default()
        .plugin(
            tauri_plugin_log::Builder::new()
                .clear_targets()
                .target(tauri_plugin_log::Target::new(
                    tauri_plugin_log::TargetKind::LogDir {
                        file_name: Some("pauta".into()),
                    },
                ))
                .level(log::LevelFilter::Info)
                .max_file_size(5 * 1024 * 1024)
                .rotation_strategy(tauri_plugin_log::RotationStrategy::KeepSome(5))
                .format(|out, message, record| {
                    out.finish(format_args!(
                        "{} [{}] {}",
                        chrono::Local::now().format("%Y-%m-%d %H:%M:%S"),
                        record.level(),
                        crate::logging::redact_secrets(&message.to_string())
                    ))
                })
                .build(),
        )
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_positioner::init())
        .manage(state)
        .manage(commands_meetings::LiveState::default())
        .manage(crate::audio::sound_test::SoundTest::default())
        .setup(move |app| {
            // Só aqui o plugin de log já está ativo; antes disso as linhas se perdem.
            log::info!("Pauta {} iniciado", env!("CARGO_PKG_VERSION"));
            log::info!("Banco de dados: {}", path.display());
            let handle = app.handle().clone();
            let db_bg = Arc::clone(&database);
            let statuses_bg = Arc::clone(&statuses);
            let token_cache_bg = Arc::clone(&token_cache);

            // Sincronização automática na abertura e a cada 2 minutos.
            tauri::async_runtime::spawn(async move {
                loop {
                    let results = sync_all_accounts(
                        Arc::clone(&db_bg),
                        Arc::clone(&statuses_bg),
                        Arc::clone(&token_cache_bg),
                    )
                    .await;
                    for st in results.iter().filter(|s| s.state == "error") {
                        log::warn!(
                            "Falha na sincronização da conta {}: {}",
                            st.label,
                            st.detail.as_deref().unwrap_or("sem detalhe")
                        );
                    }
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
                    sweep_recordings(&db_retention);
                }
            });

            // Fila de trabalhos (transcrição da gravação, canal Eu no fim, download do
            // modelo): um worker de prioridade baixa, fora da thread da janela.
            let jobs_handle = app.handle().clone();
            let jobs = crate::jobs::JobQueue::new(Arc::clone(&database), move |job| {
                let _ = jobs_handle.emit(commands_meetings::JOBS_EVENT, job);
                crate::tray::on_job(&jobs_handle, job);
            })?;
            jobs.start(Arc::new(commands_meetings::AppJobRunner { app: app.handle().clone(), db: Arc::clone(&database) }))?;
            app.manage(jobs);

            let main_window =
                WebviewWindowBuilder::new(app, "main", WebviewUrl::App("index.html".into()))
                    .title("Pauta")
                    .inner_size(1440.0, 900.0)
                    .min_inner_size(820.0, 600.0)
                    // Barra de título do Windows: ícone, minimizar, maximizar (com os
                    // layouts de encaixe) e fechar no lugar de costume. O app só tem tema claro.
                    .decorations(true)
                    .theme(Some(tauri::Theme::Light))
                    .transparent(true)
                    .resizable(true)
                    .center()
                    .on_navigation(|url| crate::links::is_allowed_app_origin(url))
                    .on_new_window(|_url, _features| NewWindowResponse::Deny)
                    .build()?;

            #[cfg(windows)]
            use_exact_icons(&main_window);

            // Fechar a janela principal só a esconde: o Pauta segue na bandeja. "Sair" (no
            // menu da bandeja) encerra de verdade.
            let main_hide = main_window.clone();
            main_window.on_window_event(move |e| {
                if let WindowEvent::CloseRequested { api, .. } = e {
                    api.prevent_close();
                    // No log: "a janela sumiu" quase sempre é este fechar para a bandeja.
                    log::info!("janela principal: pedido de fechar, vai para a bandeja");
                    let _ = main_hide.hide();
                }
            });
            // Abrir o Pauta de novo traz esta janela para a frente.
            let reopen = app.handle().clone();
            instance.on_second_launch(move || {
                log::info!("o Pauta foi aberto de novo: mostrando a janela principal");
                tray::show_main(&reopen);
            });
            tray::setup(app)?;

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
            commands::set_show_minibar,
            commands::set_card_ttl,
            commands_meetings::get_live_state,
            tray::show_main_window,
            tray::fit_panel,
            tray::open_panel,
            tray::open_meeting_in_main,
            tray::open_new_recording,
            tray::quit_app,
            commands::send_reply,
            commands::send_forward,
            commands::send_new_email,
            commands::archive_message,
            commands::delete_message,
            commands::open_attachment,
            commands::reveal_attachment_in_folder,
            commands::open_logs_folder,
            commands::open_external_link,
            commands_meetings::get_lgpd_notice,
            commands_meetings::deepen_question,
            commands_meetings::list_meetings,
            commands_meetings::get_meeting,
            commands_meetings::list_meetings_for_email,
            commands_meetings::create_meeting,
            commands_meetings::save_notes,
            commands_meetings::add_note,
            commands_meetings::save_noted_question,
            commands_meetings::delete_meeting,
            commands_meetings::set_question_state,
            commands_meetings::save_minutes,
            commands_meetings::set_meeting_client,
            commands_meetings::detect_call_platform,
            commands_meetings::suggest_meeting_context,
            commands_meetings::update_meeting_info,
            commands_meetings::add_meeting_participant,
            commands_meetings::get_live_status,
            commands_meetings::start_live_meeting,
            commands_meetings::pause_live_meeting,
            commands_meetings::stop_live_meeting,
            commands_meetings::get_recording_info,
            commands_meetings::transcribe_recording,
            commands_meetings::get_transcription_info,
            commands_meetings::set_transcription_settings,
            commands_meetings::get_microphone_info,
            commands_meetings::choose_microphone,
            commands_meetings::start_sound_test,
            commands_meetings::stop_sound_test,
            commands_meetings::get_recording_readiness,
            commands_meetings::check_openai_credits,
            commands_meetings::get_pending_recordings,
            commands_meetings::transcribe_pending_recordings,
            commands_meetings::download_local_model,
            commands_meetings::list_jobs,
            commands_meetings::cancel_job,
            commands_meetings::list_norms,
            commands_meetings::get_norm,
            commands_meetings::save_norm,
            commands_meetings::delete_norm,
            commands_meetings::search_norms,
            commands_meetings::import_norm_file,
            commands_meetings::import_seed_json,
            commands_meetings::list_training,
            commands_meetings::submit_training_answer,
            commands_meetings::add_training_item,
            commands_meetings::delete_training_item,
            commands_meetings::get_openai_status,
            commands_meetings::set_openai_key,
            commands_meetings::delete_openai_key,
            commands_meetings::set_answer_key,
            commands_meetings::delete_answer_key,
            commands_meetings::set_openai_settings,
            commands_meetings::set_openai_pricing,
            commands_meetings::set_monthly_limit,
            commands_meetings::unlock_budget,
        ])
        .run(tauri::generate_context!())
        .expect("Erro ao executar Pauta");
}
