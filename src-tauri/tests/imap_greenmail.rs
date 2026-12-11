//! Teste de integração IMAP somente leitura contra GreenMail local em Docker.
//! Para rodar:
//!   docker compose -f docker/docker-compose.test.yml up -d
//!   cargo test --test imap_greenmail -- --ignored --nocapture

use std::io::{Read, Write};
use std::net::TcpStream;

use chrono::Utc;
use pauta_lib::db::queries::ListMessagesFilter;
use pauta_lib::db::Database;
use pauta_lib::mail::imap::{sync_account_readonly, ImapAuth};
use pauta_lib::mail::{Account, FolderKind, Provider, TlsMode};
use tempfile::tempdir;

fn smtp_send_raw(host: &str, port: u16, from: &str, to: &str, raw_message: &str) {
    use std::io::{BufRead, BufReader};

    let stream =
        TcpStream::connect((host, port)).expect("GreenMail SMTP não acessível");
    let mut writer = stream.try_clone().unwrap();
    let mut reader = BufReader::new(stream);

    let mut read_reply = || -> String {
        let mut out = String::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            out.push_str(&line);
            let bytes = line.as_bytes();
            if bytes.len() >= 4 && bytes[3] == b' ' {
                break;
            }
        }
        out
    };

    let r0 = read_reply();
    assert!(r0.starts_with("220"), "Greeting SMTP inesperado: {r0}");
    writer.write_all(b"EHLO pauta.test\r\n").unwrap();
    let r1 = read_reply();
    assert!(r1.contains("250"), "EHLO falhou: {r1}");

    // GreenMail com auth habilitada exige AUTH PLAIN para enviar via SMTP.
    // base64("\0diretor@pauta.local\0senha123") = "AGRpcmV0b3JAcGF1dGEubG9jYWwAc2VuaGExMjM="
    writer
        .write_all(b"AUTH PLAIN AGRpcmV0b3JAcGF1dGEubG9jYWwAc2VuaGExMjM=\r\n")
        .unwrap();
    let r_auth = read_reply();
    assert!(r_auth.starts_with("235"), "AUTH PLAIN falhou: {r_auth}");

    writer
        .write_all(format!("MAIL FROM:<{from}>\r\n").as_bytes())
        .unwrap();
    let r2 = read_reply();
    assert!(r2.starts_with("250"), "MAIL FROM falhou: {r2}");

    writer
        .write_all(format!("RCPT TO:<{to}>\r\n").as_bytes())
        .unwrap();
    let r3 = read_reply();
    assert!(r3.starts_with("250"), "RCPT TO falhou: {r3}");

    writer.write_all(b"DATA\r\n").unwrap();
    let r4 = read_reply();
    assert!(r4.starts_with("354"), "DATA falhou: {r4}");

    writer
        .write_all(format!("{raw_message}\r\n.\r\n").as_bytes())
        .unwrap();
    let r5 = read_reply();
    assert!(r5.starts_with("250"), "Corpo DATA falhou: {r5}");
    let _ = writer.write_all(b"QUIT\r\n");
}

/// Verifica diretamente no servidor IMAP quais mensagens estão com a flag `\Seen`.
fn imap_search_seen_raw(host: &str, port: u16, user: &str, pass: &str) -> Vec<u32> {
    let mut stream =
        TcpStream::connect((host, port)).expect("GreenMail IMAP não acessível");
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let mut buf = [0u8; 4096];

    // Greeting
    let _ = stream.read(&mut buf).unwrap();

    let mut cmd = |line: &str| -> String {
        stream.write_all(line.as_bytes()).unwrap();
        let mut collected = String::new();
        loop {
            let n = stream.read(&mut buf).unwrap();
            collected.push_str(&String::from_utf8_lossy(&buf[..n]));
            let tag = line.split_whitespace().next().unwrap_or("");
            if collected.lines().any(|l| l.starts_with(&format!("{tag} OK")) || l.starts_with(&format!("{tag} NO")) || l.starts_with(&format!("{tag} BAD"))) {
                break;
            }
        }
        collected
    };

    let login_res = cmd(&format!("a1 LOGIN \"{user}\" \"{pass}\"\r\n"));
    assert!(login_res.contains("a1 OK"), "Login falhou: {login_res}");
    let ex_res = cmd("a2 EXAMINE INBOX\r\n");
    assert!(ex_res.contains("a2 OK"), "EXAMINE falhou: {ex_res}");
    let search_res = cmd("a3 SEARCH SEEN\r\n");
    let _ = cmd("a4 LOGOUT\r\n");

    let mut seen = Vec::new();
    for line in search_res.lines() {
        if let Some(rest) = line.strip_prefix("* SEARCH") {
            for tok in rest.split_whitespace() {
                if let Ok(num) = tok.parse::<u32>() {
                    seen.push(num);
                }
            }
        }
    }
    seen
}

#[tokio::test]
#[ignore = "Requer container Docker GreenMail ativo (docker/docker-compose.test.yml)"]
async fn greenmail_sync_preserves_server_unseen_state_and_dedup() {
    let host = std::env::var("GREENMAIL_HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let imap_port: u16 = std::env::var("GREENMAIL_IMAP_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(13143);
    let smtp_port: u16 = std::env::var("GREENMAIL_SMTP_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(13025);
    let tag = uuid::Uuid::new_v4().to_string();

    // 1. Injeta mensagens de teste em 3 contas distintas no GreenMail local.
    let m_hotmail = format!(
        "From: Receita Estadual <sefaz@sp.gov.br>\r\n\
         To: hotmail@pauta.local\r\n\
         Subject: Intimacao ICMS {tag}\r\n\
         Message-ID: <hm-{tag}@sp.gov.br>\r\n\
         Date: Fri, 11 Dec 2026 09:30:00 -0300\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\n\
         Bom dia,\r\n\r\nNotificamos a abertura de prazo de 15 dias para manifestacao."
    );
    let m_gmail = format!(
        "From: Cliente Alfa <financeiro@alfa.com.br>\r\n\
         To: gmail@pauta.local\r\n\
         Subject: Comprovante DARF {tag}\r\n\
         Message-ID: <gm-{tag}@alfa.com.br>\r\n\
         Date: Fri, 11 Dec 2026 10:15:00 -0300\r\n\
         Content-Type: text/html; charset=utf-8\r\n\r\n\
         <p>Ola Dr. Diretor,</p><p>Segue comprovante recolhido hoje.</p><script>alert(1)</script><img src=\"https://alfa.com.br/pixel.png\">"
    );
    let m_imap = format!(
        "From: Cartorio 2 Oficio <registro@cartorio.com.br>\r\n\
         To: diretor@pauta.local\r\n\
         Subject: Certidao pronta {tag}\r\n\
         Date: Fri, 11 Dec 2026 11:00:00 -0300\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\n\
         Prezado,\r\n\r\nA certidao positiva com efeitos de negativa esta disponivel."
    );

    smtp_send_raw(&host, smtp_port, "sefaz@sp.gov.br", "hotmail@pauta.local", &m_hotmail);
    smtp_send_raw(&host, smtp_port, "financeiro@alfa.com.br", "gmail@pauta.local", &m_gmail);
    smtp_send_raw(&host, smtp_port, "registro@cartorio.com.br", "diretor@pauta.local", &m_imap);

    let dir = tempdir().unwrap();
    let db_file = dir.path().join("pauta_test.db");

    let accounts = vec![
        Account {
            id: "acc-hm".into(),
            display_name: "Outlook Teste".into(),
            email: "hotmail@pauta.local".into(),
            provider: Provider::Hotmail,
            imap_host: host.clone(),
            imap_port,
            imap_tls: TlsMode::None,
            smtp_host: None,
            smtp_port: None,
            smtp_tls: None,
            created_at: Utc::now().to_rfc3339(),
        },
        Account {
            id: "acc-gm".into(),
            display_name: "Gmail Teste".into(),
            email: "gmail@pauta.local".into(),
            provider: Provider::Gmail,
            imap_host: host.clone(),
            imap_port,
            imap_tls: TlsMode::None,
            smtp_host: None,
            smtp_port: None,
            smtp_tls: None,
            created_at: Utc::now().to_rfc3339(),
        },
        Account {
            id: "acc-im".into(),
            display_name: "IMAP Teste".into(),
            email: "diretor@pauta.local".into(),
            provider: Provider::Imap,
            imap_host: host.clone(),
            imap_port,
            imap_tls: TlsMode::None,
            smtp_host: None,
            smtp_port: None,
            smtp_tls: None,
            created_at: Utc::now().to_rfc3339(),
        },
    ];

    // 2. Primeira sincronização em modo estritamente somente leitura.
    let first_ids: Vec<String> = {
        let db = Database::open(&db_file).unwrap();
        for acc in &accounts {
            db.insert_account(acc).unwrap();
            let stats = sync_account_readonly(acc, ImapAuth::Password("senha123".into()), &db)
                .await
                .expect("Sync GreenMail falhou");
            assert!(
                stats.iter().any(|s| s.folder == FolderKind::Inbox && s.fetched >= 1),
                "Esperava ao menos 1 mensagem na Entrada de {}",
                acc.email
            );
        }

        let msgs = db
            .list_messages(&ListMessagesFilter {
                folder: FolderKind::Inbox,
                account_id: None,
                search: Some(tag.clone()),
                sort_by: "date".into(),
                sort_dir: "desc".into(),
            })
            .unwrap();

        assert_eq!(msgs.len(), 3, "As 3 contas devem aparecer misturadas na busca");
        // Ordem decrescente por hora: 11:00 (IMAP) -> 10:15 (Gmail) -> 09:30 (Hotmail)
        assert_eq!(msgs[0].provider, Provider::Imap);
        assert_eq!(msgs[1].provider, Provider::Gmail);
        assert_eq!(msgs[2].provider, Provider::Hotmail);

        // Abre mensagem localmente (marca LIDO hh:mm só no SQLite).
        let detail = db.get_message_and_mark_read_local(&msgs[1].id).unwrap();
        assert!(detail.is_read_local);
        assert!(detail.read_at_local.is_some());
        assert!(detail.has_remote_images);
        assert!(!detail.body_html_blocked.as_deref().unwrap_or("").contains("<script"));

        msgs.into_iter().map(|m| m.id).collect()
    };

    // 3. PROVA CRÍTICA v0: nenhuma mensagem foi marcada como \Seen no servidor IMAP!
    for acc in &accounts {
        let seen = imap_search_seen_raw(&host, imap_port, &acc.email, "senha123");
        assert!(
            seen.is_empty(),
            "VIOLAÇÃO v0: conta {} teve mensagens marcadas como \\Seen no servidor: {:?}",
            acc.email,
            seen
        );
    }

    // 4. Fechar e reabrir o banco + re-sincronizar mantém os mesmos registros sem duplicar.
    {
        let db = Database::open(&db_file).unwrap();
        for acc in &accounts {
            sync_account_readonly(acc, ImapAuth::Password("senha123".into()), &db)
                .await
                .unwrap();
        }
        let msgs_after = db
            .list_messages(&ListMessagesFilter {
                folder: FolderKind::Inbox,
                account_id: None,
                search: Some(tag.clone()),
                sort_by: "date".into(),
                sort_dir: "desc".into(),
            })
            .unwrap();
        let after_ids: Vec<String> = msgs_after.into_iter().map(|m| m.id).collect();
        assert_eq!(first_ids, after_ids);
    }

    // 5. Conta offline / inacessível retorna erro amigável sem travar e preserva o cache.
    let offline_acc = Account {
        id: "acc-off".into(),
        display_name: "Offline".into(),
        email: "off@pauta.local".into(),
        provider: Provider::Imap,
        imap_host: "127.0.0.1".into(),
        imap_port: 19999,
        imap_tls: TlsMode::None,
        smtp_host: None,
        smtp_port: None,
        smtp_tls: None,
        created_at: Utc::now().to_rfc3339(),
    };
    let db = Database::open(&db_file).unwrap();
    let err = sync_account_readonly(&offline_acc, ImapAuth::Password("x".into()), &db)
        .await
        .unwrap_err();
    assert!(
        err.to_string().contains("sem conexão"),
        "Esperava erro 'sem conexão', veio: {err}"
    );
}

/// Apaga no servidor IMAP a mensagem que casa com `subject_token` (simula exclusão no webmail).
fn imap_delete_by_subject_raw(host: &str, port: u16, user: &str, pass: &str, subject_token: &str) {
    let mut stream =
        TcpStream::connect((host, port)).expect("GreenMail IMAP não acessível");
    stream
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let mut buf = [0u8; 4096];
    let _ = stream.read(&mut buf).unwrap();

    let mut cmd = |line: &str| -> String {
        stream.write_all(line.as_bytes()).unwrap();
        let mut collected = String::new();
        loop {
            let n = stream.read(&mut buf).unwrap();
            collected.push_str(&String::from_utf8_lossy(&buf[..n]));
            let tag = line.split_whitespace().next().unwrap_or("");
            if collected.lines().any(|l| {
                l.starts_with(&format!("{tag} OK"))
                    || l.starts_with(&format!("{tag} NO"))
                    || l.starts_with(&format!("{tag} BAD"))
            }) {
                break;
            }
        }
        collected
    };

    assert!(cmd(&format!("d1 LOGIN \"{user}\" \"{pass}\"\r\n")).contains("d1 OK"));
    assert!(cmd("d2 SELECT INBOX\r\n").contains("d2 OK"));
    let search = cmd(&format!("d3 UID SEARCH SUBJECT \"{subject_token}\"\r\n"));
    let mut uids = Vec::new();
    for line in search.lines() {
        if let Some(rest) = line.strip_prefix("* SEARCH") {
            for tok in rest.split_whitespace() {
                if let Ok(u) = tok.parse::<u32>() {
                    uids.push(u);
                }
            }
        }
    }
    assert!(!uids.is_empty(), "Nenhum UID encontrado para apagar: {search}");
    for u in uids {
        let store = cmd(&format!("d4 UID STORE {u} +FLAGS (\\Deleted)\r\n"));
        assert!(store.contains("d4 OK"), "STORE Deleted falhou: {store}");
    }
    assert!(cmd("d5 EXPUNGE\r\n").contains("d5 OK"));
    let _ = cmd("d6 LOGOUT\r\n");
}

#[tokio::test]
#[ignore = "Requer container Docker GreenMail ativo (docker/docker-compose.test.yml)"]
async fn greenmail_deleted_message_and_attachments_disappear_on_next_sync() {
    let host = std::env::var("GREENMAIL_HOST").unwrap_or_else(|_| "127.0.0.1".into());
    let imap_port: u16 = std::env::var("GREENMAIL_IMAP_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(13143);
    let smtp_port: u16 = std::env::var("GREENMAIL_SMTP_PORT")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(13025);

    let batch = uuid::Uuid::new_v4().to_string();
    let del_token = format!("DEL-{batch}");
    let keep_token = format!("KEEP-{batch}");
    let next_token = format!("NEXT-{batch}");

    // Primeira mensagem leva anexo PDF para validar que a remoção no servidor apaga mensagem e anexo do cache local.
    let del_raw = format!(
        "From: A <a@cliente.com.br>\r\n\
         To: diretor@pauta.local\r\n\
         Subject: {del_token}\r\n\
         Message-ID: <{del_token}@cliente.com.br>\r\n\
         Date: Fri, 11 Dec 2026 12:00:00 -0300\r\n\
         MIME-Version: 1.0\r\n\
         Content-Type: multipart/mixed; boundary=\"bnd-del\"\r\n\r\n\
         --bnd-del\r\n\
         Content-Type: text/plain; charset=utf-8\r\n\r\n\
         Primeira mensagem com anexo para excluir no servidor.\r\n\
         --bnd-del\r\n\
         Content-Type: application/pdf; name=\"comprovante.pdf\"\r\n\
         Content-Disposition: attachment; filename=\"comprovante.pdf\"\r\n\
         Content-Transfer-Encoding: base64\r\n\r\n\
         JVBERi0xLjQ=\r\n\
         --bnd-del--\r\n"
    );
    smtp_send_raw(&host, smtp_port, "a@cliente.com.br", "diretor@pauta.local", &del_raw);
    smtp_send_raw(
        &host,
        smtp_port,
        "b@cliente.com.br",
        "diretor@pauta.local",
        &format!(
            "From: B <b@cliente.com.br>\r\nTo: diretor@pauta.local\r\nSubject: {keep_token}\r\nMessage-ID: <{keep_token}@cliente.com.br>\r\nDate: Fri, 11 Dec 2026 12:05:00 -0300\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nSegunda mensagem que fica."
        ),
    );

    let dir = tempdir().unwrap();
    let db = Database::open(&dir.path().join("pauta_del.db")).unwrap();
    let acc = Account {
        id: "acc-del-test".into(),
        display_name: "IMAP Teste".into(),
        email: "diretor@pauta.local".into(),
        provider: Provider::Imap,
        imap_host: host.clone(),
        imap_port,
        imap_tls: TlsMode::None,
        smtp_host: None,
        smtp_port: None,
        smtp_tls: None,
        created_at: Utc::now().to_rfc3339(),
    };
    db.insert_account(&acc).unwrap();

    sync_account_readonly(&acc, ImapAuth::Password("senha123".into()), &db)
        .await
        .unwrap();

    let before = db
        .list_messages(&ListMessagesFilter {
            folder: FolderKind::Inbox,
            account_id: Some(acc.id.clone()),
            search: Some(batch.clone()),
            sort_by: "date".into(),
            sort_dir: "asc".into(),
        })
        .unwrap();
    assert_eq!(before.len(), 2);

    let del_summary = before.iter().find(|m| m.subject == del_token).unwrap();
    assert_eq!(del_summary.attachments_count, 1, "Mensagem a remover deve ter 1 anexo no cache");
    let del_detail = db.get_message_and_mark_read_local(&del_summary.id).unwrap();
    let del_att_id = del_detail.attachments[0].id.clone();
    assert!(db.get_attachment_binary(&del_att_id).is_ok());

    // Apaga a primeira mensagem no servidor (webmail) e sincroniza novamente.
    imap_delete_by_subject_raw(&host, imap_port, "diretor@pauta.local", "senha123", &del_token);
    sync_account_readonly(&acc, ImapAuth::Password("senha123".into()), &db)
        .await
        .unwrap();

    let after_del = db
        .list_messages(&ListMessagesFilter {
            folder: FolderKind::Inbox,
            account_id: Some(acc.id.clone()),
            search: Some(batch.clone()),
            sort_by: "date".into(),
            sort_dir: "asc".into(),
        })
        .unwrap();
    assert_eq!(after_del.len(), 1, "Mensagem apagada no servidor deve sumir da lista");
    assert_eq!(after_del[0].subject, keep_token);
    assert!(
        db.get_attachment_binary(&del_att_id).is_err(),
        "Anexo da mensagem apagada no servidor também deve sumir do cache local"
    );

    // Envia uma 3ª mensagem e confirma que entra normalmente na lista.
    smtp_send_raw(
        &host,
        smtp_port,
        "c@cliente.com.br",
        "diretor@pauta.local",
        &format!(
            "From: C <c@cliente.com.br>\r\nTo: diretor@pauta.local\r\nSubject: {next_token}\r\nMessage-ID: <{next_token}@cliente.com.br>\r\nDate: Fri, 11 Dec 2026 12:10:00 -0300\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nTerceira mensagem."
        ),
    );
    sync_account_readonly(&acc, ImapAuth::Password("senha123".into()), &db)
        .await
        .unwrap();

    let after_next = db
        .list_messages(&ListMessagesFilter {
            folder: FolderKind::Inbox,
            account_id: Some(acc.id.clone()),
            search: Some(batch.clone()),
            sort_by: "date".into(),
            sort_dir: "asc".into(),
        })
        .unwrap();
    assert_eq!(after_next.len(), 2);
    assert!(after_next.iter().any(|m| m.subject == next_token));

    // Confirma que nenhuma mensagem ficou \Seen no servidor.
    let seen = imap_search_seen_raw(&host, imap_port, "diretor@pauta.local", "senha123");
    assert!(seen.is_empty(), "Nenhuma mensagem pode ter sido marcada \\Seen: {:?}", seen);
}
