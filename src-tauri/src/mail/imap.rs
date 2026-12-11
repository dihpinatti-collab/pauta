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

async fn discover_special_folders<S>(
    session: &mut Session<S>,
) -> (Option<String>, Option<String>)
where
    S: AsyncRead + AsyncWrite + Unpin + Send + Debug,
{
    let mut sent_name: Option<String> = None;
    let mut archive_name: Option<String> = None;

    let Ok(list_stream) = session.list(Some(""), Some("*")).await else {
        return (None, None);
    };
    let Ok(names) = list_stream.try_collect::<Vec<_>>().await else {
        return (None, None);
    };

    for mbox in &names {
        let name = mbox.name();
        let attrs = mbox.attributes();

        if sent_name.is_none()
            && attrs.iter().any(|a| matches!(a, NameAttribute::Sent))
        {
            sent_name = Some(name.to_string());
        }
        if archive_name.is_none()
            && attrs.iter().any(|a| matches!(a, NameAttribute::Archive))
        {
            archive_name = Some(name.to_string());
        }
    }

    // Fallback por nomes comuns em PT-BR e EN quando o servidor não envia atributos SPECIAL-USE.
    for mbox in &names {
        let name = mbox.name();
        let lower = name.to_ascii_lowercase();
        if sent_name.is_none()
            && (lower == "sent"
                || lower == "sent items"
                || lower == "sent messages"
                || lower == "enviados"
                || lower == "itens enviados"
                || lower.ends_with("/sent mail")
                || lower.ends_with("/e-mails enviados"))
        {
            sent_name = Some(name.to_string());
        }
        if archive_name.is_none()
            && (lower == "archive"
                || lower == "arquivo"
                || lower == "arquivados"
                || lower.ends_with("/archive"))
        {
            archive_name = Some(name.to_string());
        }
    }

    (sent_name, archive_name)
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
    let (sent_folder, archive_folder) = discover_special_folders(session).await;

    let mut targets: Vec<(FolderKind, String)> = vec![(FolderKind::Inbox, "INBOX".to_string())];
    if let Some(s) = sent_folder {
        targets.push((FolderKind::Sent, s));
    }
    if let Some(a) = archive_folder {
        targets.push((FolderKind::Archive, a));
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
        let _ = db.mark_all_folder_removed(&account.id, folder_kind)?;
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
                let outcome = db.upsert_message_with_protocol_ex(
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
                let outcome = db.upsert_message_with_protocol_ex(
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

    // Reconcilia mensagens apagadas/movidas no servidor sem apagar o registro nem reusar protocolo.
    if uidvalidity_changed {
        let _ = db.mark_stale_uidvalidity_removed(&account.id, folder_kind, uidvalidity)?;
    } else {
        let _ = db.mark_missing_uids_removed(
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

async fn fetch_single_uid_examine<S>(
    session: &mut Session<S>,
    folder: FolderKind,
    uid: u32,
) -> PautaResult<crate::mail::parser::ParsedMessage>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + Debug,
{
    let mailbox_name = match folder {
        FolderKind::Inbox => "INBOX".to_string(),
        FolderKind::Sent => discover_special_folders(session)
            .await
            .0
            .ok_or_else(|| PautaError::NotFound("Pasta Enviados não localizada no servidor.".into()))?,
        FolderKind::Archive => discover_special_folders(session)
            .await
            .1
            .ok_or_else(|| PautaError::NotFound("Pasta Arquivados não localizada no servidor.".into()))?,
    };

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
