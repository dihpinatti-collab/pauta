use chrono::Utc;
use rusqlite::{params, OptionalExtension, TransactionBehavior};
use uuid::Uuid;

use crate::db::Database;
use crate::error::PautaResult;
use crate::mail::parser::ParsedMessage;
use crate::mail::FolderKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UpsertMessageOutcome {
    pub message_id: String,
    pub protocol_number: i64,
    pub is_new: bool,
}

/// Chave de identidade imutável para atribuição de número de protocolo:
/// - conta + Message-ID (quando presente)
/// - conta + UID + UIDVALIDITY (quando faltar o Message-ID)
pub fn build_dedup_key(
    account_id: &str,
    folder: FolderKind,
    message_id_header: Option<&str>,
    uid: u32,
    uidvalidity: u32,
) -> String {
    if let Some(mid) = message_id_header {
        let norm = mid.trim().to_ascii_lowercase();
        if !norm.is_empty() {
            return format!("mid:{account_id}:{norm}");
        }
    }
    format!(
        "uid:{account_id}:{}:{uidvalidity}:{uid}",
        folder.as_str()
    )
}

impl Database {
    pub fn upsert_message_with_protocol(
        &self,
        account_id: &str,
        folder: FolderKind,
        uid: u32,
        uidvalidity: u32,
        parsed: &ParsedMessage,
    ) -> PautaResult<UpsertMessageOutcome> {
        self.upsert_message_with_protocol_ex(account_id, folder, uid, uidvalidity, parsed, false)
    }

    /// Insere mensagem nova atribuindo o próximo número de protocolo sequencial
    /// (nunca reutilizado), ou devolve o número já existente caso a mensagem já tenha entrado.
    /// `is_partial = true` indica mensagem > 5 MB baixada inicialmente só com cabeçalho + texto.
    pub fn upsert_message_with_protocol_ex(
        &self,
        account_id: &str,
        folder: FolderKind,
        uid: u32,
        uidvalidity: u32,
        parsed: &ParsedMessage,
        is_partial: bool,
    ) -> PautaResult<UpsertMessageOutcome> {
        let dedup_key = build_dedup_key(
            account_id,
            folder,
            parsed.message_id_header.as_deref(),
            uid,
            uidvalidity,
        );

        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let existing: Option<(String, i64)> = tx
            .query_row(
                "SELECT id, protocol_number FROM messages WHERE dedup_key = ?1",
                params![dedup_key],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;

        if let Some((existing_id, existing_protocol)) = existing {
            // Atualiza mapeamento de pasta/UID/UIDVALIDITY (ex.: mudança de UIDVALIDITY ou restauração)
            // sem gerar número novo nem alterar o estado local de leitura.
            tx.execute(
                "UPDATE messages
                 SET folder = ?1, uid = ?2, uidvalidity = ?3, removed_at_server = NULL
                 WHERE id = ?4",
                params![folder.as_str(), uid as i64, uidvalidity as i64, existing_id],
            )?;
            tx.commit()?;
            return Ok(UpsertMessageOutcome {
                message_id: existing_id,
                protocol_number: existing_protocol,
                is_new: false,
            });
        }

        let protocol_number: i64 = tx.query_row(
            "SELECT next_number FROM protocol_seq WHERE id = 1",
            [],
            |row| row.get(0),
        )?;

        tx.execute(
            "UPDATE protocol_seq SET next_number = ?1 WHERE id = 1",
            params![protocol_number + 1],
        )?;

        let new_id = Uuid::new_v4().to_string();
        let now_iso = Utc::now().to_rfc3339();

        tx.execute(
            "INSERT INTO messages (
                id, protocol_number, account_id, folder, dedup_key,
                uid, uidvalidity, message_id_header, in_reply_to, references_header,
                from_name, from_email, to_addrs, cc_addrs,
                subject, preview, date_iso, date_ts,
                body_text, body_html_blocked, body_html_images, has_remote_images,
                is_read_local, read_at_local, is_partial, created_at
            ) VALUES (
                ?1, ?2, ?3, ?4, ?5,
                ?6, ?7, ?8, ?9, ?10,
                ?11, ?12, ?13, ?14,
                ?15, ?16, ?17, ?18,
                ?19, ?20, ?21, ?22,
                0, NULL, ?23, ?24
            )",
            params![
                new_id,
                protocol_number,
                account_id,
                folder.as_str(),
                dedup_key,
                uid as i64,
                uidvalidity as i64,
                parsed.message_id_header,
                parsed.in_reply_to,
                parsed.references_header,
                parsed.from_name,
                parsed.from_email,
                parsed.to_addrs,
                parsed.cc_addrs,
                parsed.subject,
                parsed.preview,
                parsed.date_iso,
                parsed.date_ts,
                parsed.body_text,
                parsed.body_html_blocked,
                parsed.body_html_images,
                if parsed.has_remote_images { 1 } else { 0 },
                if is_partial { 1 } else { 0 },
                now_iso,
            ],
        )?;

        for att in &parsed.attachments {
            let att_id = Uuid::new_v4().to_string();
            tx.execute(
                "INSERT INTO attachments (id, message_id, filename, mime_type, size_bytes, content)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    att_id,
                    new_id,
                    att.filename,
                    att.mime_type,
                    att.content.len() as i64,
                    att.content,
                ],
            )?;
        }

        tx.commit()?;
        Ok(UpsertMessageOutcome {
            message_id: new_id,
            protocol_number,
            is_new: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::{Account, Provider, TlsMode};
    use tempfile::tempdir;

    fn sample_account(id: &str, email: &str) -> Account {
        Account {
            id: id.into(),
            display_name: "Conta Teste".into(),
            email: email.into(),
            provider: Provider::Imap,
            imap_host: "localhost".into(),
            imap_port: 13143,
            imap_tls: TlsMode::None,
            smtp_host: None,
            smtp_port: None,
            smtp_tls: None,
            created_at: Utc::now().to_rfc3339(),
        }
    }

    fn sample_parsed(msg_id: Option<&str>, subject: &str) -> ParsedMessage {
        ParsedMessage {
            message_id_header: msg_id.map(str::to_string),
            in_reply_to: None,
            references_header: None,
            from_name: "Cliente".into(),
            from_email: "cliente@exemplo.com.br".into(),
            to_addrs: "diretor@pauta.local".into(),
            cc_addrs: String::new(),
            subject: subject.into(),
            preview: "Corpo de teste".into(),
            date_iso: Utc::now().to_rfc3339(),
            date_ts: Utc::now().timestamp(),
            body_text: Some("Corpo de teste".into()),
            body_html_blocked: None,
            body_html_images: None,
            has_remote_images: false,
            attachments: Vec::new(),
        }
    }

    #[test]
    fn assigns_sequential_never_reused_protocol_numbers() {
        let db = Database::open_in_memory().unwrap();
        let acc = sample_account("acc-1", "a@pauta.local");
        db.insert_account(&acc).unwrap();

        let r1 = db
            .upsert_message_with_protocol("acc-1", FolderKind::Inbox, 10, 100, &sample_parsed(Some("<m1@x>"), "Um"))
            .unwrap();
        let r2 = db
            .upsert_message_with_protocol("acc-1", FolderKind::Inbox, 11, 100, &sample_parsed(Some("<m2@x>"), "Dois"))
            .unwrap();

        assert_eq!(r1.protocol_number, 1);
        assert!(r1.is_new);
        assert_eq!(r2.protocol_number, 2);
        assert!(r2.is_new);

        // Re-sincronizar a mesma mensagem preserva o Nº 1.
        let r1_again = db
            .upsert_message_with_protocol("acc-1", FolderKind::Inbox, 10, 100, &sample_parsed(Some("<m1@x>"), "Um"))
            .unwrap();
        assert_eq!(r1_again.protocol_number, 1);
        assert!(!r1_again.is_new);

        // Remover a conta/mensagem NÃO reutiliza os números 1 e 2.
        db.delete_account("acc-1").unwrap();
        let acc2 = sample_account("acc-2", "b@pauta.local");
        db.insert_account(&acc2).unwrap();

        let r3 = db
            .upsert_message_with_protocol("acc-2", FolderKind::Inbox, 1, 200, &sample_parsed(None, "Sem Message-ID"))
            .unwrap();
        assert_eq!(r3.protocol_number, 3);
        assert!(r3.is_new);

        // Fallback UID + UIDVALIDITY evita duplicação quando falta Message-ID.
        let r3_again = db
            .upsert_message_with_protocol("acc-2", FolderKind::Inbox, 1, 200, &sample_parsed(None, "Sem Message-ID"))
            .unwrap();
        assert_eq!(r3_again.protocol_number, 3);
        assert!(!r3_again.is_new);
    }

    #[test]
    fn persists_protocol_numbers_across_reopen() {
        let dir = tempdir().unwrap();
        let db_file = dir.path().join("pauta.db");

        {
            let db = Database::open(&db_file).unwrap();
            db.insert_account(&sample_account("acc-1", "a@pauta.local")).unwrap();
            let r1 = db
                .upsert_message_with_protocol("acc-1", FolderKind::Inbox, 1, 55, &sample_parsed(Some("<persist@x>"), "Persistente"))
                .unwrap();
            assert_eq!(r1.protocol_number, 1);
        }

        {
            let db = Database::open(&db_file).unwrap();
            let r1_check = db
                .upsert_message_with_protocol("acc-1", FolderKind::Inbox, 1, 55, &sample_parsed(Some("<persist@x>"), "Persistente"))
                .unwrap();
            assert_eq!(r1_check.protocol_number, 1);
            assert!(!r1_check.is_new);

            let r2 = db
                .upsert_message_with_protocol("acc-1", FolderKind::Inbox, 2, 55, &sample_parsed(Some("<novo@x>"), "Novo"))
                .unwrap();
            assert_eq!(r2.protocol_number, 2);
        }
    }
}
