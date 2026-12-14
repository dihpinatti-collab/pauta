use std::fs;
use std::path::PathBuf;
use std::sync::Arc;

use chrono::Utc;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, State};
use tauri_plugin_opener::OpenerExt;
use uuid::Uuid;

use crate::attachments::{classify_attachment, write_attachment_safely, AttachmentPolicy};
use crate::config::{attachments_temp_dir, data_dir, load_config};
use crate::links::validate_external_url;
use crate::db::queries::ListMessagesFilter;
use crate::db::Database;
use crate::error::{PautaError, PautaResult};
use crate::mail::headers::{
    build_forward_subject, build_reply_headers, format_forward_body, format_reply_body,
};
use crate::mail::imap::{
    append_sent_if_missing, fetch_full_message_readonly, mark_seen_on_server,
    move_message_on_server, test_imap_readonly, ImapAuth,
};
use crate::mail::oauth::{authorize_microsoft_pkce, get_or_refresh_microsoft_access_token};
use crate::mail::smtp::{send_via_smtp, OutgoingEmail, SmtpAuth};
use crate::mail::sync::{snapshot_statuses, sync_all_accounts, sync_one_account, StatusMap};
use crate::mail::{Account, AccountSyncStatus, FolderKind, MessageDetail, MessageSummary, Provider, TlsMode};
use crate::secrets::{self, TokenCache};

pub struct AppState {
    pub db: Arc<Database>,
    pub statuses: StatusMap,
    pub token_cache: Arc<TokenCache>,
}

#[derive(Debug, Deserialize)]
pub struct AddPasswordAccountInput {
    pub provider: Provider,
    pub display_name: Option<String>,
    pub email: String,
    pub password: String,
    pub imap_host: Option<String>,
    pub imap_port: Option<u16>,
    pub imap_tls: Option<TlsMode>,
    pub smtp_host: Option<String>,
    pub smtp_port: Option<u16>,
    pub smtp_tls: Option<TlsMode>,
}

#[derive(Debug, Deserialize)]
pub struct ListMessagesInput {
    pub folder: FolderKind,
    pub account_id: Option<String>,
    pub search: Option<String>,
    pub sort_by: Option<String>,
    pub sort_dir: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct InboxCounts {
    pub total: i64,
    pub unread: i64,
    pub archived: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppPreferences {
    pub mark_read_on_server: bool,
    /// Abrir o painel da bandeja ao começar a gravar (ligada por padrão). O nome vem do
    /// tempo da barra mínima, que o painel substituiu.
    pub show_minibar: bool,
    /// Em quantos segundos um cartão de pergunta some do painel (0 = nunca).
    pub card_ttl_secs: u32,
}

/// Preferências mudaram: o painel da bandeja relê o prazo dos cartões.
pub const PREFS_EVENT: &str = "pauta://prefs";

#[derive(Debug, Deserialize)]
pub struct SendReplyInput {
    pub message_id: String,
    pub to: String,
    pub subject: String,
    pub body_text: String,
}

#[derive(Debug, Deserialize)]
pub struct SendForwardInput {
    pub message_id: String,
    pub to: String,
    pub subject: String,
    pub body_text: String,
}

#[derive(Debug, Deserialize)]
pub struct SendNewEmailInput {
    pub account_id: String,
    pub to: String,
    pub subject: String,
    pub body_text: String,
}

#[derive(Debug, Serialize)]
pub struct SendOutcome {
    pub account_label: String,
    pub account_email: String,
    pub replied_at: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct AppInfo {
    pub version: String,
    pub data_dir: String,
    pub microsoft_configured: bool,
}

fn validate_email(email: &str) -> PautaResult<String> {
    let trimmed = email.trim().to_ascii_lowercase();
    let parts: Vec<&str> = trimmed.split('@').collect();
    if parts.len() != 2 || parts[0].is_empty() || !parts[1].contains('.') || parts[1].starts_with('.') || parts[1].ends_with('.') {
        return Err(PautaError::Config("Endereço de e-mail inválido.".into()));
    }
    Ok(trimmed)
}

#[tauri::command]
pub fn get_app_info() -> PautaResult<AppInfo> {
    let dir = data_dir()?;
    let cfg = load_config();
    Ok(AppInfo {
        version: "0.2.0 (v1 — leitura, resposta e envio)".into(),
        data_dir: dir.to_string_lossy().to_string(),
        microsoft_configured: cfg.microsoft_client_id.is_some(),
    })
}

#[tauri::command]
pub fn list_accounts(state: State<'_, AppState>) -> PautaResult<Vec<Account>> {
    state.db.list_accounts()
}

#[tauri::command]
pub fn get_sync_status(state: State<'_, AppState>) -> PautaResult<Vec<AccountSyncStatus>> {
    let accounts = state.db.list_accounts()?;
    Ok(snapshot_statuses(&state.statuses, &accounts))
}

#[tauri::command]
pub async fn add_password_account(
    app: AppHandle,
    state: State<'_, AppState>,
    input: AddPasswordAccountInput,
) -> PautaResult<Account> {
    if input.provider == Provider::Hotmail {
        return Err(PautaError::Auth(
            "Contas pessoais Microsoft não aceitam senha desde 16/09/2024. Use o botão Entrar com Microsoft (OAuth2).".into(),
        ));
    }

    let email = validate_email(&input.email)?;
    if input.password.trim().is_empty() {
        return Err(PautaError::Config("Informe a senha (ou senha de app do Google).".into()));
    }

    let (imap_host, imap_port, imap_tls, smtp_host, smtp_port, smtp_tls) = match input.provider {
        Provider::Gmail => (
            "imap.gmail.com".to_string(),
            993,
            TlsMode::Tls,
            Some("smtp.gmail.com".to_string()),
            Some(587),
            Some(TlsMode::StartTls),
        ),
        Provider::Imap => {
            let host = input
                .imap_host
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .ok_or_else(|| PautaError::Config("Informe o servidor IMAP.".into()))?
                .to_string();
            let port = input.imap_port.unwrap_or(993);
            let tls = input.imap_tls.unwrap_or(TlsMode::Tls);
            let allow_insecure = std::env::var("PAUTA_ALLOW_INSECURE_IMAP")
                .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
                .unwrap_or(false);
            tls.ensure_allowed_for_account(allow_insecure, cfg!(debug_assertions))
                .map_err(PautaError::Config)?;
            (
                host,
                port,
                tls,
                input.smtp_host.filter(|s| !s.trim().is_empty()),
                input.smtp_port,
                input.smtp_tls,
            )
        }
        Provider::Hotmail => unreachable!(),
    };

    // Valida login em modo estritamente somente leitura (EXAMINE INBOX) antes de salvar.
    test_imap_readonly(
        &imap_host,
        imap_port,
        imap_tls,
        &email,
        ImapAuth::Password(input.password.clone()),
    )
    .await?;

    let display_name = input
        .display_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| email.clone());

    let account = Account {
        id: Uuid::new_v4().to_string(),
        display_name,
        email,
        provider: input.provider,
        imap_host,
        imap_port,
        imap_tls,
        smtp_host,
        smtp_port,
        smtp_tls,
        created_at: Utc::now().to_rfc3339(),
    };

    secrets::save_password(&account.id, &input.password)?;
    if let Err(e) = state.db.insert_account(&account) {
        secrets::delete_account_secrets(&account.id);
        return Err(e);
    }

    let db_clone = Arc::clone(&state.db);
    let statuses_clone = Arc::clone(&state.statuses);
    let token_cache_clone = Arc::clone(&state.token_cache);
    let acc_clone = account.clone();
    let app_clone = app.clone();
    tauri::async_runtime::spawn(async move {
        sync_one_account(acc_clone, db_clone, statuses_clone, token_cache_clone).await;
        let _ = app_clone.emit("pauta://sync-updated", ());
    });

    Ok(account)
}

#[tauri::command]
pub async fn start_microsoft_oauth(
    app: AppHandle,
    state: State<'_, AppState>,
    email: String,
    display_name: Option<String>,
) -> PautaResult<Account> {
    let email = validate_email(&email)?;
    let cfg = load_config();
    let client_id = cfg.microsoft_client_id.ok_or_else(|| {
        PautaError::Config(
            "ID do cliente Microsoft Entra não configurado. Siga o passo a passo no README.md e salve em %APPDATA%\\Pauta\\pauta.config.json.".into(),
        )
    })?;

    let app_for_open = app.clone();
    let tokens = authorize_microsoft_pkce(&client_id, Some(&email), move |url| {
        app_for_open
            .opener()
            .open_url(url, None::<&str>)
            .map_err(|e| PautaError::Internal(format!("Não foi possível abrir o navegador: {e}")))
    })
    .await?;

    // Testa acesso IMAP somente leitura (EXAMINE INBOX) com XOAUTH2 antes de concluir.
    test_imap_readonly(
        "outlook.office365.com",
        993,
        TlsMode::Tls,
        &email,
        ImapAuth::XOAuth2 {
            access_token: tokens.access_token.clone(),
        },
    )
    .await?;

    let account = Account {
        id: Uuid::new_v4().to_string(),
        display_name: display_name
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| email.clone()),
        email,
        provider: Provider::Hotmail,
        imap_host: "outlook.office365.com".into(),
        imap_port: 993,
        imap_tls: TlsMode::Tls,
        smtp_host: Some("smtp-mail.outlook.com".into()),
        smtp_port: Some(587),
        smtp_tls: Some(TlsMode::StartTls),
        created_at: Utc::now().to_rfc3339(),
    };

    let refresh_token = tokens.refresh_token.ok_or_else(|| {
        PautaError::Auth(
            "A Microsoft não devolveu refresh_token (verifique o escopo offline_access).".into(),
        )
    })?;

    // Persiste somente o refresh_token cifrado com DPAPI; access_token fica só em memória.
    secrets::save_refresh_token(&account.id, &refresh_token)?;
    if let Err(e) = state.db.insert_account(&account) {
        secrets::delete_account_secrets(&account.id);
        return Err(e);
    }
    state
        .token_cache
        .put(&account.id, tokens.access_token, tokens.expires_at_unix);

    let db_clone = Arc::clone(&state.db);
    let statuses_clone = Arc::clone(&state.statuses);
    let token_cache_clone = Arc::clone(&state.token_cache);
    let acc_clone = account.clone();
    let app_clone = app.clone();
    tauri::async_runtime::spawn(async move {
        sync_one_account(acc_clone, db_clone, statuses_clone, token_cache_clone).await;
        let _ = app_clone.emit("pauta://sync-updated", ());
    });

    Ok(account)
}

#[tauri::command]
pub fn remove_account(state: State<'_, AppState>, account_id: String) -> PautaResult<()> {
    state.token_cache.remove(&account_id);
    secrets::delete_account_secrets(&account_id);
    if let Ok(mut guard) = state.statuses.write() {
        guard.remove(&account_id);
    }
    state.db.delete_account(&account_id)
}

#[tauri::command]
pub async fn sync_now(
    app: AppHandle,
    state: State<'_, AppState>,
) -> PautaResult<Vec<AccountSyncStatus>> {
    let statuses = sync_all_accounts(
        Arc::clone(&state.db),
        Arc::clone(&state.statuses),
        Arc::clone(&state.token_cache),
    )
    .await;
    let _ = app.emit("pauta://sync-updated", ());
    Ok(statuses)
}

#[tauri::command]
pub fn list_messages(
    state: State<'_, AppState>,
    input: ListMessagesInput,
) -> PautaResult<Vec<MessageSummary>> {
    let filter = ListMessagesFilter {
        folder: input.folder,
        account_id: input.account_id,
        search: input.search,
        sort_by: input.sort_by.unwrap_or_else(|| "date".into()),
        sort_dir: input.sort_dir.unwrap_or_else(|| "desc".into()),
    };
    state.db.list_messages(&filter)
}

#[tauri::command]
pub async fn get_message(
    state: State<'_, AppState>,
    message_id: String,
) -> PautaResult<MessageDetail> {
    let server_loc = state.db.get_message_server_loc(&message_id)?;
    let was_unread = server_loc.as_ref().map(|(_, _, _, read)| !*read).unwrap_or(false);

    if let Some((account_id, folder, uid, true)) = state.db.get_message_partial_meta(&message_id)? {
        if let Ok(Some(account)) = state.db.get_account(&account_id) {
            if let Ok(auth) = resolve_imap_auth(&account, &state.token_cache).await {
                if let Ok(full_parsed) = fetch_full_message_readonly(&account, auth, folder, uid).await {
                    let _ = state.db.hydrate_partial_message(&message_id, &full_parsed);
                }
            }
        }
    }

    let detail = state.db.get_message_and_mark_read_local(&message_id)?;

    // Na v1, só marca como lido no servidor se o diretor ativou a opção em Preferências (desligada por padrão).
    if was_unread && state.db.get_mark_read_on_server()? {
        if let Some((account_id, folder, uid, _)) = server_loc {
            if let Ok(Some(account)) = state.db.get_account(&account_id) {
                let token_cache = Arc::clone(&state.token_cache);
                tauri::async_runtime::spawn(async move {
                    if let Ok(auth) = resolve_imap_auth(&account, &token_cache).await {
                        let _ = mark_seen_on_server(&account, auth, folder, uid).await;
                    }
                });
            }
        }
    }

    Ok(detail)
}

#[tauri::command]
pub fn get_inbox_counts(state: State<'_, AppState>) -> PautaResult<InboxCounts> {
    let (total, unread) = state.db.count_inbox_unread()?;
    let archived = state.db.count_archive_messages()?;
    Ok(InboxCounts {
        total,
        unread,
        archived,
    })
}

#[tauri::command]
pub fn get_preferences(state: State<'_, AppState>) -> PautaResult<AppPreferences> {
    Ok(AppPreferences {
        mark_read_on_server: state.db.get_mark_read_on_server()?,
        show_minibar: state.db.get_show_minibar()?,
        card_ttl_secs: state.db.get_card_ttl_secs()?,
    })
}

#[tauri::command]
pub fn set_card_ttl(app: tauri::AppHandle, state: State<'_, AppState>, secs: u32) -> PautaResult<AppPreferences> {
    use tauri::Emitter;
    state.db.set_card_ttl_secs(secs)?;
    let prefs = get_preferences(state)?;
    let _ = app.emit(PREFS_EVENT, &prefs);
    Ok(prefs)
}

#[tauri::command]
pub fn set_show_minibar(state: State<'_, AppState>, enabled: bool) -> PautaResult<AppPreferences> {
    state.db.set_show_minibar(enabled)?;
    get_preferences(state)
}

#[tauri::command]
pub fn set_mark_read_on_server(state: State<'_, AppState>, enabled: bool) -> PautaResult<AppPreferences> {
    state.db.set_mark_read_on_server(enabled)?;
    get_preferences(state)
}

async fn resolve_imap_auth(account: &Account, token_cache: &TokenCache) -> PautaResult<ImapAuth> {
    match account.provider {
        Provider::Hotmail => {
            let client_id = load_config().microsoft_client_id.ok_or_else(|| {
                PautaError::Config("ID do cliente Microsoft Entra não configurado.".into())
            })?;
            let access_token =
                get_or_refresh_microsoft_access_token(&account.id, &client_id, token_cache).await?;
            Ok(ImapAuth::XOAuth2 { access_token })
        }
        Provider::Gmail | Provider::Imap => {
            let pass = secrets::get_password(&account.id)?;
            Ok(ImapAuth::Password(pass))
        }
    }
}

async fn resolve_smtp_auth(account: &Account, token_cache: &TokenCache) -> PautaResult<SmtpAuth> {
    match account.provider {
        Provider::Hotmail => {
            let client_id = load_config().microsoft_client_id.ok_or_else(|| {
                PautaError::Config("ID do cliente Microsoft Entra não configurado.".into())
            })?;
            let access_token =
                get_or_refresh_microsoft_access_token(&account.id, &client_id, token_cache).await?;
            Ok(SmtpAuth::XOAuth2 { access_token })
        }
        Provider::Gmail | Provider::Imap => {
            let pass = secrets::get_password(&account.id)?;
            Ok(SmtpAuth::Password(pass))
        }
    }
}

fn parse_recipient_list(raw: &str) -> PautaResult<Vec<String>> {
    let list: Vec<String> = raw
        .split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect();
    if list.is_empty() {
        return Err(PautaError::Config("Informe ao menos um destinatário em Para.".into()));
    }
    Ok(list)
}

#[tauri::command]
pub async fn send_reply(
    state: State<'_, AppState>,
    input: SendReplyInput,
) -> PautaResult<SendOutcome> {
    if input.body_text.trim().is_empty() {
        return Err(PautaError::Config(
            "Escreva sua resposta antes de clicar em Enviar.".into(),
        ));
    }

    let orig = state.db.get_message_and_mark_read_local(&input.message_id)?;
    let account = state
        .db
        .get_account(&orig.account_id)?
        .ok_or_else(|| PautaError::NotFound("Conta de origem não encontrada.".into()))?;

    let reply_headers = build_reply_headers(
        &orig.subject,
        orig.message_id_header.as_deref(),
        orig.references_header.as_deref(),
    );
    let subject = if input.subject.trim().is_empty() {
        reply_headers.subject
    } else {
        input.subject.trim().to_string()
    };

    let orig_body = orig.body_text.as_deref().unwrap_or(&orig.preview);
    let orig_from = if orig.from_email.is_empty() {
        orig.from_name.clone()
    } else {
        format!("{} <{}>", orig.from_name, orig.from_email)
    };
    let full_body = format_reply_body(&input.body_text, &orig.date_iso, &orig_from, orig_body);

    let outgoing = OutgoingEmail {
        from_name: account.display_name.clone(),
        from_email: account.email.clone(),
        to_addrs: parse_recipient_list(&input.to)?,
        subject,
        body_text: full_body,
        in_reply_to: reply_headers.in_reply_to,
        references: reply_headers.references,
        attachments: Vec::new(),
    };

    let smtp_auth = resolve_smtp_auth(&account, &state.token_cache).await?;
    let built = send_via_smtp(&account, smtp_auth, &outgoing).await?;

    if let Ok(imap_auth) = resolve_imap_auth(&account, &state.token_cache).await {
        let _ = append_sent_if_missing(&account, imap_auth, &built.message_id, &built.raw_rfc822).await;
    }

    let replied_at = state.db.mark_message_replied_local(&input.message_id)?;

    Ok(SendOutcome {
        account_label: account.provider.short_label().to_string(),
        account_email: account.email,
        replied_at: Some(replied_at),
    })
}

#[tauri::command]
pub async fn send_forward(
    state: State<'_, AppState>,
    input: SendForwardInput,
) -> PautaResult<SendOutcome> {
    if input.body_text.trim().is_empty() {
        return Err(PautaError::Config(
            "Escreva uma mensagem antes de clicar em Enviar.".into(),
        ));
    }

    if let Some((account_id, folder, uid, true)) = state.db.get_message_partial_meta(&input.message_id)? {
        if let Ok(Some(acc)) = state.db.get_account(&account_id) {
            if let Ok(auth) = resolve_imap_auth(&acc, &state.token_cache).await {
                if let Ok(full_parsed) = fetch_full_message_readonly(&acc, auth, folder, uid).await {
                    let _ = state.db.hydrate_partial_message(&input.message_id, &full_parsed);
                }
            }
        }
    }

    let orig = state.db.get_message_and_mark_read_local(&input.message_id)?;
    let account = state
        .db
        .get_account(&orig.account_id)?
        .ok_or_else(|| PautaError::NotFound("Conta de origem não encontrada.".into()))?;

    let attachments = state.db.list_message_attachments_with_bytes(&input.message_id)?;
    let subject = if input.subject.trim().is_empty() {
        build_forward_subject(&orig.subject)
    } else {
        input.subject.trim().to_string()
    };

    let orig_body = orig.body_text.as_deref().unwrap_or(&orig.preview);
    let orig_from = if orig.from_email.is_empty() {
        orig.from_name.clone()
    } else {
        format!("{} <{}>", orig.from_name, orig.from_email)
    };
    let full_body = format_forward_body(
        &input.body_text,
        &orig_from,
        &orig.date_iso,
        &orig.subject,
        &orig.to_addrs,
        orig_body,
    );

    let outgoing = OutgoingEmail {
        from_name: account.display_name.clone(),
        from_email: account.email.clone(),
        to_addrs: parse_recipient_list(&input.to)?,
        subject,
        body_text: full_body,
        in_reply_to: None,
        references: None,
        attachments,
    };

    let smtp_auth = resolve_smtp_auth(&account, &state.token_cache).await?;
    let built = send_via_smtp(&account, smtp_auth, &outgoing).await?;

    if let Ok(imap_auth) = resolve_imap_auth(&account, &state.token_cache).await {
        let _ = append_sent_if_missing(&account, imap_auth, &built.message_id, &built.raw_rfc822).await;
    }

    Ok(SendOutcome {
        account_label: account.provider.short_label().to_string(),
        account_email: account.email,
        replied_at: None,
    })
}

#[tauri::command]
pub async fn send_new_email(
    state: State<'_, AppState>,
    input: SendNewEmailInput,
) -> PautaResult<SendOutcome> {
    if input.body_text.trim().is_empty() {
        return Err(PautaError::Config(
            "Escreva o corpo do e-mail antes de clicar em Enviar.".into(),
        ));
    }

    let account = state
        .db
        .get_account(&input.account_id)?
        .ok_or_else(|| PautaError::NotFound("Conta selecionada não encontrada.".into()))?;

    let outgoing = OutgoingEmail {
        from_name: account.display_name.clone(),
        from_email: account.email.clone(),
        to_addrs: parse_recipient_list(&input.to)?,
        subject: input.subject.trim().to_string(),
        body_text: input.body_text,
        in_reply_to: None,
        references: None,
        attachments: Vec::new(),
    };

    let smtp_auth = resolve_smtp_auth(&account, &state.token_cache).await?;
    let built = send_via_smtp(&account, smtp_auth, &outgoing).await?;

    if let Ok(imap_auth) = resolve_imap_auth(&account, &state.token_cache).await {
        let _ = append_sent_if_missing(&account, imap_auth, &built.message_id, &built.raw_rfc822).await;
    }

    Ok(SendOutcome {
        account_label: account.provider.short_label().to_string(),
        account_email: account.email,
        replied_at: None,
    })
}

#[tauri::command]
pub async fn archive_message(state: State<'_, AppState>, message_id: String) -> PautaResult<()> {
    let (account_id, folder, uid, _) = state
        .db
        .get_message_server_loc(&message_id)?
        .ok_or_else(|| PautaError::NotFound("Mensagem não encontrada.".into()))?;
    let account = state
        .db
        .get_account(&account_id)?
        .ok_or_else(|| PautaError::NotFound("Conta da mensagem não encontrada.".into()))?;

    let imap_auth = resolve_imap_auth(&account, &state.token_cache).await?;
    move_message_on_server(&account, imap_auth, folder, FolderKind::Archive, uid).await?;
    state
        .db
        .move_message_folder_local(&message_id, FolderKind::Archive)?;
    Ok(())
}

#[tauri::command]
pub async fn delete_message(state: State<'_, AppState>, message_id: String) -> PautaResult<()> {
    let (account_id, folder, uid, _) = state
        .db
        .get_message_server_loc(&message_id)?
        .ok_or_else(|| PautaError::NotFound("Mensagem não encontrada.".into()))?;
    let account = state
        .db
        .get_account(&account_id)?
        .ok_or_else(|| PautaError::NotFound("Conta da mensagem não encontrada.".into()))?;

    // Nunca apaga definitivamente: move sempre para a Lixeira do servidor.
    let imap_auth = resolve_imap_auth(&account, &state.token_cache).await?;
    move_message_on_server(&account, imap_auth, folder, FolderKind::Trash, uid).await?;
    state
        .db
        .move_message_folder_local(&message_id, FolderKind::Trash)?;
    Ok(())
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum OpenAttachmentResponse {
    Opened {
        path: String,
    },
    NeedsConfirmation {
        filename: String,
        extension: String,
        message: String,
    },
    Blocked {
        filename: String,
        saved_path: String,
        message: String,
    },
}

#[tauri::command]
pub fn open_attachment(
    app: AppHandle,
    state: State<'_, AppState>,
    attachment_id: String,
    confirmed: Option<bool>,
) -> PautaResult<OpenAttachmentResponse> {
    let att = state.db.get_attachment_binary(&attachment_id)?;
    let (policy, ext) = classify_attachment(&att.filename);
    let base_dir = attachments_temp_dir()?.join(&att.message_id);

    match policy {
        AttachmentPolicy::Block => {
            // Salva com Zone.Identifier para permitir "Mostrar na pasta", mas NUNCA abre.
            let target = write_attachment_safely(&base_dir, &att.filename, &att.content)?;
            Ok(OpenAttachmentResponse::Blocked {
                filename: att.filename,
                saved_path: target.to_string_lossy().to_string(),
                message: "Por segurança, o Pauta não abre este tipo de arquivo.".into(),
            })
        }
        AttachmentPolicy::Confirm if !confirmed.unwrap_or(false) => {
            let ext_label = ext.unwrap_or_default();
            Ok(OpenAttachmentResponse::NeedsConfirmation {
                filename: att.filename.clone(),
                extension: ext_label.clone(),
                message: format!(
                    "O anexo \"{}\" (.{}) pode conter código ativo ou macros. Deseja abrir mesmo assim?",
                    att.filename, ext_label
                ),
            })
        }
        AttachmentPolicy::Allow | AttachmentPolicy::Confirm => {
            let target = write_attachment_safely(&base_dir, &att.filename, &att.content)?;
            let path_str = target.to_string_lossy().to_string();
            app.opener()
                .open_path(&path_str, None::<&str>)
                .map_err(|e| PautaError::Internal(format!("Não foi possível abrir o anexo: {e}")))?;
            Ok(OpenAttachmentResponse::Opened { path: path_str })
        }
    }
}

#[tauri::command]
pub fn open_external_link(app: AppHandle, url: String) -> PautaResult<()> {
    let valid = validate_external_url(&url)?;
    app.opener()
        .open_url(&valid, None::<&str>)
        .map_err(|e| PautaError::Internal(format!("Não foi possível abrir o link: {e}")))?;
    Ok(())
}

#[tauri::command]
pub fn reveal_attachment_in_folder(app: AppHandle, saved_path: String) -> PautaResult<()> {
    let base = fs::canonicalize(attachments_temp_dir()?)?;
    let target = fs::canonicalize(PathBuf::from(&saved_path))
        .map_err(|_| PautaError::NotFound("Arquivo de anexo não encontrado.".into()))?;
    if !target.starts_with(&base) {
        return Err(PautaError::Config(
            "Caminho fora da pasta temporária de anexos do Pauta.".into(),
        ));
    }
    app.opener()
        .reveal_item_in_dir(&target)
        .map_err(|e| PautaError::Internal(format!("Não foi possível abrir a pasta: {e}")))?;
    Ok(())
}

#[tauri::command]
pub fn open_logs_folder(app: AppHandle) -> PautaResult<()> {
    use tauri::Manager;
    let dir = app
        .path()
        .app_log_dir()
        .map_err(|e| PautaError::Internal(format!("Pasta de logs indisponível: {e}")))?;
    fs::create_dir_all(&dir)?;
    app.opener()
        .open_path(dir.to_string_lossy().to_string(), None::<&str>)
        .map_err(|e| PautaError::Internal(format!("Não foi possível abrir a pasta de logs: {e}")))?;
    Ok(())
}
