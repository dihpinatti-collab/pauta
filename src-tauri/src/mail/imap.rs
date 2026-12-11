use std::collections::HashSet;
use std::fmt::Debug;
use std::time::Duration;

use async_imap::imap_proto::types::BodyStructure;
use async_imap::types::NameAttribute;
use async_imap::{Authenticator, Client, Session};
use futures::TryStreamExt;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;

use crate::db::Database;
use crate::error::{PautaError, PautaResult};
use crate::mail::parser::parse_raw_email;
use crate::mail::{Account, FolderKind, TlsMode};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const INITIAL_FETCH_LIMIT: usize = 150;
/// Acima de 5 MB, a sincronização inicial baixa apenas cabeçalho + parte de texto (BODY.PEEK)
/// e carrega o corpo completo/anexos sob demanda quando o diretor abre a mensagem.
pub const LARGE_MESSAGE_THRESHOLD_BYTES: u32 = 5 * 1024 * 1024;

/// Localiza o número da seção MIME (ex.: "1" ou "1.1") da primeira parte `text/plain`
/// (ou, na ausência dela, `text/html`) a partir do `BODYSTRUCTURE` IMAP.
pub fn find_preferred_text_section(bs: &BodyStructure<'_>) -> Option<String> {
    fn walk(bs: &BodyStructure<'_>, prefix: &str, want_subtype: &str) -> Option<String> {
        match bs {
            BodyStructure::Text { common, .. } => {
                if common.ty.subtype.eq_ignore_ascii_case(want_subtype) {
                    Some(if prefix.is_empty() {
                        "1".to_string()
                    } else {
                        prefix.to_string()
                    })
                } else {
                    None
                }
            }
            BodyStructure::Multipart { bodies, .. } => {
                for (i, child) in bodies.iter().enumerate() {
                    let part_num = if prefix.is_empty() {
                        format!("{}", i + 1)
                    } else {
                        format!("{prefix}.{}", i + 1)
                    };
                    if let Some(found) = walk(child, &part_num, want_subtype) {
                        return Some(found);
                    }
                }
                None
            }
            _ => None,
        }
    }

    walk(bs, "", "plain").or_else(|| walk(bs, "", "html"))
}

pub enum ImapAuth {
    Password(String),
    XOAuth2 { access_token: String },
}

struct XOAuth2Authenticator {
    user: String,
    access_token: String,
}

impl Authenticator for XOAuth2Authenticator {
    type Response = String;

    fn process(&mut self, _challenge: &[u8]) -> Self::Response {
        format!(
            "user={}\x01auth=Bearer {}\x01\x01",
            self.user, self.access_token
        )
    }
}

#[derive(Debug, Clone)]
pub struct SyncFolderStats {
    pub folder: FolderKind,
    pub fetched: usize,
    pub inserted: usize,
}

fn friendly_imap_error(err: &str) -> String {
    let lower = err.to_ascii_lowercase();
    if lower.contains("authenticationfailed")
        || lower.contains("invalid credentials")
        || lower.contains("login failed")
        || lower.contains("authenticate failed")
        || lower.contains("no [authenticationfailed]")
        || lower.contains("application-specific password")
        || lower.contains("bad username or password")
    {
        return "senha recusada".into();
    }
    if lower.contains("timed out") || lower.contains("timeout") {
        return "tempo esgotado".into();
    }
    if lower.contains("failed to lookup")
        || lower.contains("no such host")
        || lower.contains("network is unreachable")
        || lower.contains("connection refused")
        || lower.contains("os error 11001")
        || lower.contains("os error 10060")
        || lower.contains("os error 10061")
    {
        return "sem conexão".into();
    }
    if lower.contains("tls") || lower.contains("certificate") || lower.contains("handshake") {
        return "erro TLS/certificado".into();
    }
    "falha IMAP".into()
}

/// Testa conexão e autenticação em modo estritamente somente leitura (EXAMINE INBOX).
pub async fn test_imap_readonly(
    host: &str,
    port: u16,
    tls: TlsMode,
    email: &str,
    auth: ImapAuth,
) -> PautaResult<()> {
    match tls {
        TlsMode::Tls => {
            let tcp = connect_tcp(host, port).await?;
            let tls_stream = wrap_tls(host, tcp, false).await?;
            let mut session = login_session(Client::new(tls_stream), email, auth, true).await?;
            session
                .examine("INBOX")
                .await
                .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;
            let _ = session.logout().await;
            Ok(())
        }
        TlsMode::StartTls => {
            let tcp = connect_tcp(host, port).await?;
            let mut client = Client::new(tcp);
            read_greeting(&mut client).await?;
            client
                .run_command_and_check_ok("STARTTLS", None)
                .await
                .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;
            let tcp_inner = client.into_inner();
            let tls_stream = wrap_tls(host, tcp_inner, false).await?;
            let mut session = login_session(Client::new(tls_stream), email, auth, false).await?;
            session
                .examine("INBOX")
                .await
                .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;
            let _ = session.logout().await;
            Ok(())
        }
        TlsMode::None => {
            let tcp = connect_tcp(host, port).await?;
            let mut session = login_session(Client::new(tcp), email, auth, true).await?;
            session
                .examine("INBOX")
                .await
                .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;
            let _ = session.logout().await;
            Ok(())
        }
    }
}

/// Sincroniza Entrada, Enviados e Arquivados em modo estritamente somente leitura
/// (EXAMINE + BODY.PEEK[]). Nada muda no servidor.
pub async fn sync_account_readonly(
    account: &Account,
    auth: ImapAuth,
    db: &Database,
) -> PautaResult<Vec<SyncFolderStats>> {
    match account.imap_tls {
        TlsMode::Tls => {
            let tcp = connect_tcp(&account.imap_host, account.imap_port).await?;
            let tls_stream = wrap_tls(&account.imap_host, tcp, false).await?;
            let mut session = login_session(Client::new(tls_stream), &account.email, auth, true).await?;
            let res = sync_folders_with_session(&mut session, account, db).await;
            let _ = session.logout().await;
            res
        }
        TlsMode::StartTls => {
            let tcp = connect_tcp(&account.imap_host, account.imap_port).await?;
            let mut client = Client::new(tcp);
            read_greeting(&mut client).await?;
            client
                .run_command_and_check_ok("STARTTLS", None)
                .await
                .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;
            let tcp_inner = client.into_inner();
            let tls_stream = wrap_tls(&account.imap_host, tcp_inner, false).await?;
            let mut session = login_session(Client::new(tls_stream), &account.email, auth, false).await?;
            let res = sync_folders_with_session(&mut session, account, db).await;
            let _ = session.logout().await;
            res
        }
        TlsMode::None => {
            let tcp = connect_tcp(&account.imap_host, account.imap_port).await?;
            let mut session = login_session(Client::new(tcp), &account.email, auth, true).await?;
            let res = sync_folders_with_session(&mut session, account, db).await;
            let _ = session.logout().await;
            res
        }
    }
}

async fn connect_tcp(host: &str, port: u16) -> PautaResult<TcpStream> {
    let addr = format!("{host}:{port}");
    tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(&addr))
        .await
        .map_err(|_| PautaError::Imap("tempo esgotado".into()))?
        .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))
}

async fn wrap_tls(
    host: &str,
    tcp: TcpStream,
    accept_invalid_certs: bool,
) -> PautaResult<tokio_native_tls::TlsStream<TcpStream>> {
    let mut builder = native_tls::TlsConnector::builder();
    if accept_invalid_certs {
        builder.danger_accept_invalid_certs(true);
    }
    let native = builder
        .build()
        .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;
    let connector = tokio_native_tls::TlsConnector::from(native);
    tokio::time::timeout(CONNECT_TIMEOUT, connector.connect(host, tcp))
        .await
        .map_err(|_| PautaError::Imap("tempo esgotado".into()))?
        .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))
}

async fn read_greeting<S>(client: &mut Client<S>) -> PautaResult<()>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + Debug,
{
    match client.read_response().await {
        Some(Ok(_)) => Ok(()),
        Some(Err(e)) => Err(PautaError::Imap(friendly_imap_error(&e.to_string()))),
        None => Err(PautaError::Imap("conexão encerrada pelo servidor".into())),
    }
}

async fn login_session<S>(
    mut client: Client<S>,
    email: &str,
    auth: ImapAuth,
    expect_greeting: bool,
) -> PautaResult<Session<S>>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + Debug,
{
    if expect_greeting {
        read_greeting(&mut client).await?;
    }
    match auth {
        ImapAuth::Password(pass) => client
            .login(email, pass)
            .await
            .map_err(|(e, _)| PautaError::Auth(friendly_imap_error(&e.to_string()))),
        ImapAuth::XOAuth2 { access_token } => {
            let authenticator = XOAuth2Authenticator {
                user: email.to_string(),
                access_token,
            };
            client
                .authenticate("XOAUTH2", authenticator)
                .await
                .map_err(|(e, _)| PautaError::Auth(friendly_imap_error(&e.to_string())))
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct SpecialFolders {
    pub sent: Option<String>,
    pub archive: Option<String>,
    pub trash: Option<String>,
}

async fn discover_special_folders<S>(session: &mut Session<S>) -> SpecialFolders
where
    S: AsyncRead + AsyncWrite + Unpin + Send + Debug,
{
    let mut found = SpecialFolders::default();

    let Ok(list_stream) = session.list(Some(""), Some("*")).await else {
        return found;
    };
    let Ok(names) = list_stream.try_collect::<Vec<_>>().await else {
        return found;
    };

    for mbox in &names {
        let name = mbox.name();
        let attrs = mbox.attributes();

        if found.sent.is_none() && attrs.iter().any(|a| matches!(a, NameAttribute::Sent)) {
            found.sent = Some(name.to_string());
        }
        if found.archive.is_none() && attrs.iter().any(|a| matches!(a, NameAttribute::Archive)) {
            found.archive = Some(name.to_string());
        }
        if found.trash.is_none() && attrs.iter().any(|a| matches!(a, NameAttribute::Trash)) {
            found.trash = Some(name.to_string());
        }
    }

    // Fallback por nomes comuns em PT-BR e EN quando o servidor não envia atributos SPECIAL-USE.
    for mbox in &names {
        let name = mbox.name();
        let lower = name.to_ascii_lowercase();
        if found.sent.is_none()
            && (lower == "sent"
                || lower == "sent items"
                || lower == "sent messages"
                || lower == "enviados"
                || lower == "itens enviados"
                || lower.ends_with("/sent mail")
                || lower.ends_with("/e-mails enviados"))
        {
            found.sent = Some(name.to_string());
        }
        if found.archive.is_none()
            && (lower == "archive"
                || lower == "arquivo"
                || lower == "arquivados"
                || lower.ends_with("/archive"))
        {
            found.archive = Some(name.to_string());
        }
        if found.trash.is_none()
            && (lower == "trash"
                || lower == "deleted"
                || lower == "deleted items"
                || lower == "lixeira"
                || lower == "itens excluídos"
                || lower.ends_with("/trash")
                || lower.ends_with("/lixeira"))
        {
            found.trash = Some(name.to_string());
        }
    }

    found
}

async fn sync_folders_with_session<S>(
    session: &mut Session<S>,
    account: &Account,
    db: &Database,
) -> PautaResult<Vec<SyncFolderStats>>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + Debug,
{
    let mut stats = Vec::new();
    let special = discover_special_folders(session).await;

    let mut targets: Vec<(FolderKind, String)> = vec![(FolderKind::Inbox, "INBOX".to_string())];
    if let Some(s) = special.sent {
        targets.push((FolderKind::Sent, s));
    }
    if let Some(a) = special.archive {
        targets.push((FolderKind::Archive, a));
    }
    if let Some(t) = special.trash {
        targets.push((FolderKind::Trash, t));
    }

    for (folder_kind, mailbox_name) in targets {
        match sync_single_mailbox_examine(session, account, folder_kind, &mailbox_name, db).await {
            Ok(s) => stats.push(s),
            Err(e) => {
                // Se INBOX falhar, propaga erro da conta; pastas secundárias ausentes não quebram a Entrada.
                if folder_kind == FolderKind::Inbox {
                    return Err(e);
                }
            }
        }
    }

    Ok(stats)
}

/// Sincroniza uma caixa usando EXCLUSIVAMENTE `EXAMINE` e `BODY.PEEK[]`.
async fn sync_single_mailbox_examine<S>(
    session: &mut Session<S>,
    account: &Account,
    folder_kind: FolderKind,
    mailbox_name: &str,
    db: &Database,
) -> PautaResult<SyncFolderStats>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + Debug,
{
    // REGRA INEGOCIÁVEL v0: EXAMINE (somente leitura no servidor), nunca SELECT.
    let mailbox = session
        .examine(mailbox_name)
        .await
        .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;

    let uidvalidity = mailbox.uid_validity.unwrap_or(0);
    if mailbox.exists == 0 {
        let _ = db.delete_all_folder_messages(&account.id, folder_kind)?;
        return Ok(SyncFolderStats {
            folder: folder_kind,
            fetched: 0,
            inserted: 0,
        });
    }

    let prev_state = db.get_folder_sync_state(&account.id, folder_kind)?;
    let (uidvalidity_changed, last_uid) = match prev_state {
        Some((prev_uv, prev_uid)) if prev_uv == uidvalidity => (false, prev_uid),
        Some((_prev_uv, _)) => (true, 0),
        None => (false, 0),
    };

    // Sempre consulta UID SEARCH ALL (somente leitura) para reconciliar remoções/movimentações no servidor.
    let all_server_uids: HashSet<u32> = session
        .uid_search("ALL")
        .await
        .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?
        .into_iter()
        .collect();

    let mut uids_to_fetch: Vec<u32> = if !uidvalidity_changed && last_uid > 0 {
        all_server_uids
            .iter()
            .copied()
            .filter(|&u| u > last_uid)
            .collect()
    } else {
        let mut all: Vec<u32> = all_server_uids.iter().copied().collect();
        all.sort_unstable();
        if all.len() > INITIAL_FETCH_LIMIT {
            all = all.split_off(all.len() - INITIAL_FETCH_LIMIT);
        }
        all
    };
    uids_to_fetch.sort_unstable();

    let mut fetched_count = 0usize;
    let mut inserted_count = 0usize;
    let mut max_uid = last_uid;

    // Busca em lotes de 25 UIDs: primeiro consulta RFC822.SIZE e BODYSTRUCTURE.
    // Mensagens <= 5 MB descem completas (BODY.PEEK[]); > 5 MB descem só cabeçalho + texto (BODY.PEEK).
    for chunk in uids_to_fetch.chunks(25) {
        let uid_list = chunk
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(",");

        let meta_stream = session
            .uid_fetch(&uid_list, "(UID RFC822.SIZE BODYSTRUCTURE)")
            .await
            .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;

        let meta_fetches = meta_stream
            .try_collect::<Vec<_>>()
            .await
            .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;

        let mut small_uids: Vec<u32> = Vec::new();
        let mut large_items: Vec<(u32, Option<String>)> = Vec::new();

        for mf in meta_fetches {
            let Some(uid) = mf.uid else {
                continue;
            };
            let size = mf.size.unwrap_or(0);
            if size > LARGE_MESSAGE_THRESHOLD_BYTES {
                let text_sec = mf.bodystructure().and_then(find_preferred_text_section);
                large_items.push((uid, text_sec));
            } else {
                small_uids.push(uid);
            }
        }

        if !small_uids.is_empty() {
            let small_list = small_uids
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(",");

            let fetches_stream = session
                .uid_fetch(small_list, "(UID BODY.PEEK[])")
                .await
                .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;

            let fetches = fetches_stream
                .try_collect::<Vec<_>>()
                .await
                .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;

            for fetch in fetches {
                let Some(uid) = fetch.uid else {
                    continue;
                };
                let Some(raw_body) = fetch.body() else {
                    continue;
                };

                let parsed = parse_raw_email(raw_body);
                let outcome = db.upsert_message_ex(
                    &account.id,
                    folder_kind,
                    uid,
                    uidvalidity,
                    &parsed,
                    false,
                )?;

                fetched_count += 1;
                if outcome.is_new {
                    inserted_count += 1;
                }
                if uid > max_uid {
                    max_uid = uid;
                }
            }
        }

        // Mensagens acima de 5 MB: baixa apenas cabeçalho + parte de texto (sempre BODY.PEEK).
        for (uid, text_sec) in large_items {
            let query = match &text_sec {
                Some(sec) => format!("(UID BODY.PEEK[HEADER] BODY.PEEK[{sec}])"),
                None => "(UID BODY.PEEK[HEADER])".to_string(),
            };
            let fetches_stream = session
                .uid_fetch(uid.to_string(), query)
                .await
                .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;
            let fetches = fetches_stream
                .try_collect::<Vec<_>>()
                .await
                .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;

            if let Some(fetch) = fetches.into_iter().next() {
                let mut combined = Vec::new();
                if let Some(hdr) = fetch.header() {
                    combined.extend_from_slice(hdr);
                }
                if let Some(sec_bytes) = fetch.text() {
                    combined.extend_from_slice(b"\r\n");
                    combined.extend_from_slice(sec_bytes);
                }
                let parsed = parse_raw_email(&combined);
                let outcome = db.upsert_message_ex(
                    &account.id,
                    folder_kind,
                    uid,
                    uidvalidity,
                    &parsed,
                    true,
                )?;
                fetched_count += 1;
                if outcome.is_new {
                    inserted_count += 1;
                }
                if uid > max_uid {
                    max_uid = uid;
                }
            }
        }
    }

    // Remove do cache local (junto com anexos) mensagens apagadas/movidas no servidor.
    if uidvalidity_changed {
        let _ = db.delete_stale_uidvalidity_messages(&account.id, folder_kind, uidvalidity)?;
    } else {
        let _ = db.delete_missing_uids(
            &account.id,
            folder_kind,
            uidvalidity,
            &all_server_uids,
        )?;
    }

    let highest_server_uid = all_server_uids.iter().copied().max().unwrap_or(0);
    let final_last_uid = max_uid.max(highest_server_uid);
    if final_last_uid > last_uid || uidvalidity_changed {
        db.set_folder_sync_state(&account.id, folder_kind, uidvalidity, final_last_uid)?;
    }

    Ok(SyncFolderStats {
        folder: folder_kind,
        fetched: fetched_count,
        inserted: inserted_count,
    })
}

/// Baixa sob demanda o corpo completo + anexos de uma única mensagem (> 5 MB)
/// usando exclusivamente `EXAMINE` e `BODY.PEEK[]`.
pub async fn fetch_full_message_readonly(
    account: &Account,
    auth: ImapAuth,
    folder: FolderKind,
    uid: u32,
) -> PautaResult<crate::mail::parser::ParsedMessage> {
    match account.imap_tls {
        TlsMode::Tls => {
            let tcp = connect_tcp(&account.imap_host, account.imap_port).await?;
            let tls_stream = wrap_tls(&account.imap_host, tcp, false).await?;
            let mut session = login_session(Client::new(tls_stream), &account.email, auth, true).await?;
            let res = fetch_single_uid_examine(&mut session, folder, uid).await;
            let _ = session.logout().await;
            res
        }
        TlsMode::StartTls => {
            let tcp = connect_tcp(&account.imap_host, account.imap_port).await?;
            let mut client = Client::new(tcp);
            read_greeting(&mut client).await?;
            client
                .run_command_and_check_ok("STARTTLS", None)
                .await
                .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;
            let tcp_inner = client.into_inner();
            let tls_stream = wrap_tls(&account.imap_host, tcp_inner, false).await?;
            let mut session = login_session(Client::new(tls_stream), &account.email, auth, false).await?;
            let res = fetch_single_uid_examine(&mut session, folder, uid).await;
            let _ = session.logout().await;
            res
        }
        TlsMode::None => {
            let tcp = connect_tcp(&account.imap_host, account.imap_port).await?;
            let mut session = login_session(Client::new(tcp), &account.email, auth, true).await?;
            let res = fetch_single_uid_examine(&mut session, folder, uid).await;
            let _ = session.logout().await;
            res
        }
    }
}

async fn resolve_mailbox_name<S>(
    session: &mut Session<S>,
    folder: FolderKind,
    create_if_missing: bool,
) -> PautaResult<String>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + Debug,
{
    if folder == FolderKind::Inbox {
        return Ok("INBOX".to_string());
    }
    let special = discover_special_folders(session).await;
    let existing = match folder {
        FolderKind::Inbox => Some("INBOX".to_string()),
        FolderKind::Sent => special.sent,
        FolderKind::Archive => special.archive,
        FolderKind::Trash => special.trash,
    };
    if let Some(name) = existing {
        return Ok(name);
    }
    if !create_if_missing {
        return Err(PautaError::NotFound(format!(
            "Pasta {:?} não localizada no servidor.",
            folder
        )));
    }
    let default_name = match folder {
        FolderKind::Sent => "Sent",
        FolderKind::Archive => "Archive",
        FolderKind::Trash => "Trash",
        FolderKind::Inbox => "INBOX",
    };
    let _ = session.create(default_name).await;
    Ok(default_name.to_string())
}

async fn fetch_single_uid_examine<S>(
    session: &mut Session<S>,
    folder: FolderKind,
    uid: u32,
) -> PautaResult<crate::mail::parser::ParsedMessage>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + Debug,
{
    let mailbox_name = resolve_mailbox_name(session, folder, false).await?;

    session
        .examine(&mailbox_name)
        .await
        .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;

    let stream = session
        .uid_fetch(uid.to_string(), "(UID BODY.PEEK[])")
        .await
        .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;
    let fetches = stream
        .try_collect::<Vec<_>>()
        .await
        .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;

    let raw = fetches
        .into_iter()
        .find_map(|f| f.body().map(|b| b.to_vec()))
        .ok_or_else(|| PautaError::NotFound("Mensagem não encontrada no servidor.".into()))?;

    Ok(parse_raw_email(&raw))
}

/// Garante cópia única em Enviados após envio SMTP confirmado.
/// Hotmail e Gmail gravam sozinhos pelo SMTP (não fazemos APPEND para evitar duplicata).
/// Em IMAP genérico, confere se o Message-ID já existe em Sent e só então faz APPEND.
pub async fn append_sent_if_missing(
    account: &Account,
    auth: ImapAuth,
    message_id: &str,
    raw_rfc822: &[u8],
) -> PautaResult<bool> {
    if matches!(account.provider, crate::mail::Provider::Hotmail | crate::mail::Provider::Gmail) {
        return Ok(false);
    }

    match account.imap_tls {
        TlsMode::Tls => {
            let tcp = connect_tcp(&account.imap_host, account.imap_port).await?;
            let tls_stream = wrap_tls(&account.imap_host, tcp, false).await?;
            let mut session = login_session(Client::new(tls_stream), &account.email, auth, true).await?;
            let res = append_sent_session(&mut session, message_id, raw_rfc822).await;
            let _ = session.logout().await;
            res
        }
        TlsMode::StartTls => {
            let tcp = connect_tcp(&account.imap_host, account.imap_port).await?;
            let mut client = Client::new(tcp);
            read_greeting(&mut client).await?;
            client
                .run_command_and_check_ok("STARTTLS", None)
                .await
                .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;
            let tcp_inner = client.into_inner();
            let tls_stream = wrap_tls(&account.imap_host, tcp_inner, false).await?;
            let mut session = login_session(Client::new(tls_stream), &account.email, auth, false).await?;
            let res = append_sent_session(&mut session, message_id, raw_rfc822).await;
            let _ = session.logout().await;
            res
        }
        TlsMode::None => {
            let tcp = connect_tcp(&account.imap_host, account.imap_port).await?;
            let mut session = login_session(Client::new(tcp), &account.email, auth, true).await?;
            let res = append_sent_session(&mut session, message_id, raw_rfc822).await;
            let _ = session.logout().await;
            res
        }
    }
}

async fn append_sent_session<S>(
    session: &mut Session<S>,
    message_id: &str,
    raw_rfc822: &[u8],
) -> PautaResult<bool>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + Debug,
{
    let sent_mbox = resolve_mailbox_name(session, FolderKind::Sent, true).await?;

    // Confere antes (somente leitura) se o servidor já salvou a cópia automaticamente.
    if session.examine(&sent_mbox).await.is_ok() {
        let escaped = message_id.replace('"', "");
        let query = format!("HEADER Message-ID \"{escaped}\"");
        if let Ok(found) = session.uid_search(query).await {
            if !found.is_empty() {
                return Ok(false);
            }
        }
    }

    session
        .append(&sent_mbox, Some("(\\Seen)"), None, raw_rfc822)
        .await
        .map_err(|e| PautaError::Imap(format!("Falha ao gravar cópia em Enviados: {e}")))?;
    Ok(true)
}

pub const UNSAFE_MOVE_ERROR: &str =
    "Este servidor não permite mover com segurança. Mova a mensagem pelo webmail.";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MoveStrategy {
    Move,
    UidPlus,
    Unsupported,
}

pub fn choose_move_strategy(has_move: bool, has_uidplus: bool) -> MoveStrategy {
    if has_move {
        MoveStrategy::Move
    } else if has_uidplus {
        MoveStrategy::UidPlus
    } else {
        MoveStrategy::Unsupported
    }
}

/// Resolve a estratégia efetiva de movimentação respeitando sempre as capacidades anunciadas:
/// o override pode apenas RESTRINGIR (ex.: forçar `UidPlus` quando o servidor anuncia `UIDPLUS`,
/// ou forçar `Unsupported`), jamais ampliar capacidades que o servidor não anunciou.
pub fn resolve_move_strategy(
    has_move: bool,
    has_uidplus: bool,
    override_strategy: Option<MoveStrategy>,
) -> MoveStrategy {
    match override_strategy {
        None => choose_move_strategy(has_move, has_uidplus),
        Some(MoveStrategy::Move) => {
            if has_move {
                MoveStrategy::Move
            } else {
                MoveStrategy::Unsupported
            }
        }
        Some(MoveStrategy::UidPlus) => {
            if has_uidplus {
                MoveStrategy::UidPlus
            } else {
                MoveStrategy::Unsupported
            }
        }
        Some(MoveStrategy::Unsupported) => MoveStrategy::Unsupported,
    }
}

/// Move mensagem no servidor para Arquivo ou Lixeira (nunca apaga definitivamente e nunca usa EXPUNGE sem UID).
pub async fn move_message_on_server(
    account: &Account,
    auth: ImapAuth,
    from_folder: FolderKind,
    target_folder: FolderKind,
    uid: u32,
) -> PautaResult<()> {
    move_message_on_server_with_override(account, auth, from_folder, target_folder, uid, None).await
}

/// Variante interna/testável que permite restringir a estratégia de movimentação
/// (ex.: exercitar `UIDPLUS` em servidores que também anunciam `MOVE`, como o GreenMail 2.1.3).
/// Nunca amplia capacidades: se o servidor não anunciou a capacidade pedida, devolve `UNSAFE_MOVE_ERROR`.
#[doc(hidden)]
pub async fn move_message_on_server_with_override(
    account: &Account,
    auth: ImapAuth,
    from_folder: FolderKind,
    target_folder: FolderKind,
    uid: u32,
    strategy_override: Option<MoveStrategy>,
) -> PautaResult<()> {
    if !matches!(target_folder, FolderKind::Archive | FolderKind::Trash) {
        return Err(PautaError::Config(
            "Destino inválido: apenas Arquivo ou Lixeira são permitidos.".into(),
        ));
    }

    match account.imap_tls {
        TlsMode::Tls => {
            let tcp = connect_tcp(&account.imap_host, account.imap_port).await?;
            let tls_stream = wrap_tls(&account.imap_host, tcp, false).await?;
            let mut session = login_session(Client::new(tls_stream), &account.email, auth, true).await?;
            let res = move_uid_session(&mut session, from_folder, target_folder, uid, strategy_override).await;
            let _ = session.logout().await;
            res
        }
        TlsMode::StartTls => {
            let tcp = connect_tcp(&account.imap_host, account.imap_port).await?;
            let mut client = Client::new(tcp);
            read_greeting(&mut client).await?;
            client
                .run_command_and_check_ok("STARTTLS", None)
                .await
                .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;
            let tcp_inner = client.into_inner();
            let tls_stream = wrap_tls(&account.imap_host, tcp_inner, false).await?;
            let mut session = login_session(Client::new(tls_stream), &account.email, auth, false).await?;
            let res = move_uid_session(&mut session, from_folder, target_folder, uid, strategy_override).await;
            let _ = session.logout().await;
            res
        }
        TlsMode::None => {
            let tcp = connect_tcp(&account.imap_host, account.imap_port).await?;
            let mut session = login_session(Client::new(tcp), &account.email, auth, true).await?;
            let res = move_uid_session(&mut session, from_folder, target_folder, uid, strategy_override).await;
            let _ = session.logout().await;
            res
        }
    }
}

async fn move_uid_session<S>(
    session: &mut Session<S>,
    from_folder: FolderKind,
    target_folder: FolderKind,
    uid: u32,
    strategy_override: Option<MoveStrategy>,
) -> PautaResult<()>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + Debug,
{
    // Lê CAPABILITY uma vez por sessão antes de qualquer operação de movimentação.
    let caps = session
        .capabilities()
        .await
        .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;
    let strategy = resolve_move_strategy(
        caps.has_str("MOVE"),
        caps.has_str("UIDPLUS"),
        strategy_override,
    );

    if strategy == MoveStrategy::Unsupported {
        return Err(PautaError::Imap(UNSAFE_MOVE_ERROR.into()));
    }

    let src_mbox = resolve_mailbox_name(session, from_folder, false).await?;
    let dst_mbox = resolve_mailbox_name(session, target_folder, true).await?;
    if src_mbox.eq_ignore_ascii_case(&dst_mbox) {
        return Ok(());
    }

    session
        .select(&src_mbox)
        .await
        .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;

    let uid_str = uid.to_string();
    match strategy {
        MoveStrategy::Move => {
            // RFC 6851: UID MOVE move atomicamente apenas este UID sem tocar em outros \Deleted.
            session
                .uid_mv(&uid_str, &dst_mbox)
                .await
                .map_err(|e| PautaError::Imap(format!("Falha ao mover mensagem para {dst_mbox}: {e}")))?;
        }
        MoveStrategy::UidPlus => {
            // RFC 4315: UID COPY + UID STORE \Deleted + UID EXPUNGE <uid> (nunca EXPUNGE global!).
            session
                .uid_copy(&uid_str, &dst_mbox)
                .await
                .map_err(|e| PautaError::Imap(format!("Falha ao mover mensagem para {dst_mbox}: {e}")))?;

            let store_stream = session
                .uid_store(&uid_str, "+FLAGS.SILENT (\\Deleted)")
                .await
                .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;
            let _ = store_stream.try_collect::<Vec<_>>().await;

            let expunge_stream = session
                .uid_expunge(&uid_str)
                .await
                .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;
            let _ = expunge_stream.try_collect::<Vec<_>>().await;
        }
        MoveStrategy::Unsupported => unreachable!(),
    }
    Ok(())
}

/// Marca uma mensagem como `\Seen` no servidor (v1 — somente quando ativado em Preferências).
pub async fn mark_seen_on_server(
    account: &Account,
    auth: ImapAuth,
    folder: FolderKind,
    uid: u32,
) -> PautaResult<()> {
    match account.imap_tls {
        TlsMode::Tls => {
            let tcp = connect_tcp(&account.imap_host, account.imap_port).await?;
            let tls_stream = wrap_tls(&account.imap_host, tcp, false).await?;
            let mut session = login_session(Client::new(tls_stream), &account.email, auth, true).await?;
            let res = mark_seen_session(&mut session, folder, uid).await;
            let _ = session.logout().await;
            res
        }
        TlsMode::StartTls => {
            let tcp = connect_tcp(&account.imap_host, account.imap_port).await?;
            let mut client = Client::new(tcp);
            read_greeting(&mut client).await?;
            client
                .run_command_and_check_ok("STARTTLS", None)
                .await
                .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;
            let tcp_inner = client.into_inner();
            let tls_stream = wrap_tls(&account.imap_host, tcp_inner, false).await?;
            let mut session = login_session(Client::new(tls_stream), &account.email, auth, false).await?;
            let res = mark_seen_session(&mut session, folder, uid).await;
            let _ = session.logout().await;
            res
        }
        TlsMode::None => {
            let tcp = connect_tcp(&account.imap_host, account.imap_port).await?;
            let mut session = login_session(Client::new(tcp), &account.email, auth, true).await?;
            let res = mark_seen_session(&mut session, folder, uid).await;
            let _ = session.logout().await;
            res
        }
    }
}

async fn mark_seen_session<S>(
    session: &mut Session<S>,
    folder: FolderKind,
    uid: u32,
) -> PautaResult<()>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + Debug,
{
    let mbox = resolve_mailbox_name(session, folder, false).await?;
    session
        .select(&mbox)
        .await
        .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;
    let store_stream = session
        .uid_store(uid.to_string(), "+FLAGS.SILENT (\\Seen)")
        .await
        .map_err(|e| PautaError::Imap(friendly_imap_error(&e.to_string())))?;
    let _ = store_stream.try_collect::<Vec<_>>().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn selects_move_then_uidplus_then_unsupported() {
        assert_eq!(choose_move_strategy(true, true), MoveStrategy::Move);
        assert_eq!(choose_move_strategy(true, false), MoveStrategy::Move);
        assert_eq!(choose_move_strategy(false, true), MoveStrategy::UidPlus);
        assert_eq!(choose_move_strategy(false, false), MoveStrategy::Unsupported);
    }

    #[test]
    fn override_only_restricts_and_never_widens_move_capabilities() {
        // Sem override segue a escolha padrão.
        assert_eq!(resolve_move_strategy(true, true, None), MoveStrategy::Move);
        assert_eq!(resolve_move_strategy(false, true, None), MoveStrategy::UidPlus);
        assert_eq!(resolve_move_strategy(false, false, None), MoveStrategy::Unsupported);

        // Restringir para UidPlus funciona só quando UIDPLUS é anunciado.
        assert_eq!(
            resolve_move_strategy(true, true, Some(MoveStrategy::UidPlus)),
            MoveStrategy::UidPlus
        );
        assert_eq!(
            resolve_move_strategy(false, true, Some(MoveStrategy::UidPlus)),
            MoveStrategy::UidPlus
        );
        assert_eq!(
            resolve_move_strategy(true, false, Some(MoveStrategy::UidPlus)),
            MoveStrategy::Unsupported
        );
        assert_eq!(
            resolve_move_strategy(false, false, Some(MoveStrategy::UidPlus)),
            MoveStrategy::Unsupported
        );

        // Forçar Move funciona só quando MOVE é anunciado.
        assert_eq!(
            resolve_move_strategy(true, false, Some(MoveStrategy::Move)),
            MoveStrategy::Move
        );
        assert_eq!(
            resolve_move_strategy(false, true, Some(MoveStrategy::Move)),
            MoveStrategy::Unsupported
        );
        assert_eq!(
            resolve_move_strategy(false, false, Some(MoveStrategy::Move)),
            MoveStrategy::Unsupported
        );

        // Unsupported sempre recusa.
        assert_eq!(
            resolve_move_strategy(true, true, Some(MoveStrategy::Unsupported)),
            MoveStrategy::Unsupported
        );
    }

    #[test]
    fn forbids_bare_expunge_anywhere_in_src_tree() {
        fn scan_dir(dir: &Path, hits: &mut Vec<String>) {
            for entry in std::fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    scan_dir(&path, hits);
                } else if path.extension().and_then(|e| e.to_str()) == Some("rs") {
                    let content = std::fs::read_to_string(&path).unwrap();
                    let forbidden = concat!(".expunge", "(");
                    for (idx, line) in content.lines().enumerate() {
                        if line.contains(forbidden) {
                            hits.push(format!("{}:{}: {}", path.display(), idx + 1, line.trim()));
                        }
                    }
                }
            }
        }

        let src_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut hits = Vec::new();
        scan_dir(&src_dir, &mut hits);
        assert!(
            hits.is_empty(),
            "PROIBIDO: chamada a EXPUNGE sem UID encontrada em src-tauri/src:\n{}",
            hits.join("\n")
        );
    }
}
