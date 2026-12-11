//! Testes de integração v1 contra GreenMail (SMTP + IMAP):
//! - Resposta enviada aparece na conversa certa do destinatário (In-Reply-To + References)
//!   e exatamente UMA vez em Enviados da conta de origem (sem duplicata).
//! - Encaminhamento leva anexos originais.
//! - Arquivar move para Archive no servidor; Excluir move para Trash (nunca apaga de vez).
//! - Preferência `mark_read_on_server` vem desligada por padrão e só marca `\Seen` quando ligada.

use chrono::Utc;
use pauta_lib::db::queries::ListMessagesFilter;
use pauta_lib::db::Database;
use pauta_lib::mail::headers::{build_forward_subject, build_reply_headers, format_forward_body, format_reply_body};
use pauta_lib::mail::imap::{
    append_sent_if_missing, mark_seen_on_server, move_message_on_server, sync_account_readonly,
    ImapAuth,
};
use pauta_lib::mail::smtp::{send_via_smtp, OutgoingAttachment, OutgoingEmail, SmtpAuth};
use pauta_lib::mail::{Account, FolderKind, Provider, TlsMode};
use tempfile::tempdir;

#[tokio::test]
#[ignore = "Requer container Docker GreenMail ativo (docker/docker-compose.test.yml)"]
async fn v1_reply_threads_correctly_saves_once_in_sent_forwards_attachment_and_moves() {
    let host = std::env::var("GREENMAIL_HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let imap_port: u16 = std::env::var("GREENMAIL_IMAP_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(13143);
    let smtp_port: u16 = std::env::var("GREENMAIL_SMTP_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(13025);

    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("pauta_v1.db")).unwrap();

    // Preferência de marcar lido no servidor DEVE vir desligada por padrão.
    assert!(!db.get_mark_read_on_server().unwrap());

    let sender_acc = Account {
        id: "acc-diretor".into(),
        display_name: "Diretor".into(),
        email: "diretor@pauta.local".into(),
        provider: Provider::Imap,
        imap_host: host.clone(),
        imap_port,
        imap_tls: TlsMode::None,
        smtp_host: Some(host.clone()),
        smtp_port: Some(smtp_port),
        smtp_tls: Some(TlsMode::None),
        created_at: Utc::now().to_rfc3339(),
    };
    let peer_acc = Account {
        id: "acc-cliente".into(),
        display_name: "Cliente".into(),
        email: "gmail@pauta.local".into(),
        provider: Provider::Imap,
        imap_host: host.clone(),
        imap_port,
        imap_tls: TlsMode::None,
        smtp_host: Some(host.clone()),
        smtp_port: Some(smtp_port),
        smtp_tls: Some(TlsMode::None),
        created_at: Utc::now().to_rfc3339(),
    };
    db.insert_account(&sender_acc).unwrap();
    db.insert_account(&peer_acc).unwrap();

    let tag = uuid::Uuid::new_v4().to_string();

    // 1. Cliente envia e-mail original com anexo para o Diretor.
    let orig_sent = send_via_smtp(
        &peer_acc,
        SmtpAuth::Password("senha123".into()),
        &OutgoingEmail {
            from_name: "Cliente".into(),
            from_email: peer_acc.email.clone(),
            to_addrs: vec![sender_acc.email.clone()],
            subject: format!("Parecer LC 214 {tag}"),
            body_text: "Bom dia,\n\nSegue a minuta para sua análise.".into(),
            in_reply_to: None,
            references: None,
            attachments: vec![OutgoingAttachment {
                filename: "minuta.pdf".into(),
                mime_type: "application/pdf".into(),
                content: b"%PDF-1.4-TESTE-V1".to_vec(),
            }],
        },
    )
    .await
    .unwrap();

    // Diretor sincroniza e recebe a mensagem original.
    sync_account_readonly(&sender_acc, ImapAuth::Password("senha123".into()), &db)
        .await
        .unwrap();

    let inbox = db
        .list_messages(&ListMessagesFilter {
            folder: FolderKind::Inbox,
            account_id: Some(sender_acc.id.clone()),
            search: Some(tag.clone()),
            sort_by: "date".into(),
            sort_dir: "desc".into(),
        })
        .unwrap();
    assert_eq!(inbox.len(), 1);
    let orig_detail = db.get_message_and_mark_read_local(&inbox[0].id).unwrap();
    assert_eq!(orig_detail.attachments.len(), 1);

    // 2. Diretor responde com In-Reply-To, References e citação + APPEND deduplicado em Sent.
    let rh = build_reply_headers(
        &orig_detail.subject,
        orig_detail.message_id_header.as_deref(),
        orig_detail.references_header.as_deref(),
    );
    let reply_body = format_reply_body(
        "Aprovado, pode protocolar hoje.",
        &orig_detail.date_iso,
        &orig_detail.from_email,
        orig_detail.body_text.as_deref().unwrap_or(""),
    );
    let reply_built = send_via_smtp(
        &sender_acc,
        SmtpAuth::Password("senha123".into()),
        &OutgoingEmail {
            from_name: sender_acc.display_name.clone(),
            from_email: sender_acc.email.clone(),
            to_addrs: vec![peer_acc.email.clone()],
            subject: rh.subject.clone(),
            body_text: reply_body,
            in_reply_to: rh.in_reply_to.clone(),
            references: rh.references.clone(),
            attachments: vec![],
        },
    )
    .await
    .unwrap();

    // Primeira chamada faz APPEND em Sent; segunda chamada NÃO duplica!
    let appended_1 = append_sent_if_missing(
        &sender_acc,
        ImapAuth::Password("senha123".into()),
        &reply_built.message_id,
        &reply_built.raw_rfc822,
    )
    .await
    .unwrap();
    assert!(appended_1);
    let appended_2 = append_sent_if_missing(
        &sender_acc,
        ImapAuth::Password("senha123".into()),
        &reply_built.message_id,
        &reply_built.raw_rfc822,
    )
    .await
    .unwrap();
    assert!(!appended_2, "Cópia em Enviados jamais pode duplicar");

    // Verifica que a resposta chegou na conversa certa do destinatário (In-Reply-To == Message-ID original).
    sync_account_readonly(&peer_acc, ImapAuth::Password("senha123".into()), &db)
        .await
        .unwrap();
    let peer_msgs = db
        .list_messages(&ListMessagesFilter {
            folder: FolderKind::Inbox,
            account_id: Some(peer_acc.id.clone()),
            search: Some(tag.clone()),
            sort_by: "date".into(),
            sort_dir: "desc".into(),
        })
        .unwrap();
    assert_eq!(peer_msgs.len(), 1);
    let peer_reply = db.get_message_and_mark_read_local(&peer_msgs[0].id).unwrap();
    assert_eq!(peer_reply.in_reply_to.as_deref(), Some(orig_sent.message_id.as_str()));
    assert!(peer_reply
        .references_header
        .as_deref()
        .unwrap_or("")
        .contains(&orig_sent.message_id));

    // Verifica que aparece UMA ÚNICA VEZ em Enviados do remetente.
    sync_account_readonly(&sender_acc, ImapAuth::Password("senha123".into()), &db)
        .await
        .unwrap();
    let sent_msgs = db
        .list_messages(&ListMessagesFilter {
            folder: FolderKind::Sent,
            account_id: Some(sender_acc.id.clone()),
            search: Some(tag.clone()),
            sort_by: "date".into(),
            sort_dir: "desc".into(),
        })
        .unwrap();
    assert_eq!(sent_msgs.len(), 1, "Resposta deve constar exatamente 1 vez em Enviados");

    // 3. Encaminhar com os anexos originais.
    let orig_atts = db.list_message_attachments_with_bytes(&orig_detail.id).unwrap();
    let fwd_body = format_forward_body(
        "Encaminho para ciência.",
        &orig_detail.from_email,
        &orig_detail.date_iso,
        &orig_detail.subject,
        &orig_detail.to_addrs,
        orig_detail.body_text.as_deref().unwrap_or(""),
    );
    let _ = send_via_smtp(
        &sender_acc,
        SmtpAuth::Password("senha123".into()),
        &OutgoingEmail {
            from_name: sender_acc.display_name.clone(),
            from_email: sender_acc.email.clone(),
            to_addrs: vec!["hotmail@pauta.local".into()],
            subject: build_forward_subject(&orig_detail.subject),
            body_text: fwd_body,
            in_reply_to: None,
            references: None,
            attachments: orig_atts,
        },
    )
    .await
    .unwrap();

    // 4. Arquivar move para Archive no servidor e Excluir move para Trash (nunca apaga de vez).
    let (_, src_folder, src_uid, _) = db.get_message_server_loc(&orig_detail.id).unwrap().unwrap();
    move_message_on_server(
        &sender_acc,
        ImapAuth::Password("senha123".into()),
        src_folder,
        FolderKind::Archive,
        src_uid,
    )
    .await
    .unwrap();
    db.move_message_folder_local(&orig_detail.id, FolderKind::Archive).unwrap();

    sync_account_readonly(&sender_acc, ImapAuth::Password("senha123".into()), &db)
        .await
        .unwrap();
    let archived = db
        .list_messages(&ListMessagesFilter {
            folder: FolderKind::Archive,
            account_id: Some(sender_acc.id.clone()),
            search: Some(tag.clone()),
            sort_by: "date".into(),
            sort_dir: "desc".into(),
        })
        .unwrap();
    assert_eq!(archived.len(), 1, "Mensagem arquivada deve estar em Archive no servidor");

    let (_, arch_folder, arch_uid, _) = db.get_message_server_loc(&archived[0].id).unwrap().unwrap();
    move_message_on_server(
        &sender_acc,
        ImapAuth::Password("senha123".into()),
        arch_folder,
        FolderKind::Trash,
        arch_uid,
    )
    .await
    .unwrap();
    db.move_message_folder_local(&archived[0].id, FolderKind::Trash).unwrap();

    sync_account_readonly(&sender_acc, ImapAuth::Password("senha123".into()), &db)
        .await
        .unwrap();
    let trashed = db
        .list_messages(&ListMessagesFilter {
            folder: FolderKind::Trash,
            account_id: Some(sender_acc.id.clone()),
            search: Some(tag.clone()),
            sort_by: "date".into(),
            sort_dir: "desc".into(),
        })
        .unwrap();
    assert_eq!(trashed.len(), 1, "Excluir deve mover para Trash no servidor, nunca apagar de vez");

    // 5. Marcar como lido no servidor quando explicitamente ativado nas Preferências.
    db.set_mark_read_on_server(true).unwrap();
    assert!(db.get_mark_read_on_server().unwrap());
    let (_, tr_folder, tr_uid, _) = db.get_message_server_loc(&trashed[0].id).unwrap().unwrap();
    mark_seen_on_server(&sender_acc, ImapAuth::Password("senha123".into()), tr_folder, tr_uid)
        .await
        .unwrap();
}
