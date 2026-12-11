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
    pub is_new: bool,
}

/// Chave de deduplicação local por conta:
/// - conta + Message-ID (quando presente)
/// - conta + pasta + UIDVALIDITY + UID (quando faltar o Message-ID)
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
    pub fn upsert_message(
        &self,
        account_id: &str,
        folder: FolderKind,
        uid: u32,
        uidvalidity: u32,
        parsed: &ParsedMessage,
    ) -> PautaResult<UpsertMessageOutcome> {
        self.upsert_message_ex(account_id, folder, uid, uidvalidity, parsed, false)
    }

    /// Insere mensagem nova no cache local ou atualiza pasta/UID/UIDVALIDITY se já existir
    /// pela chave de deduplicação (preservando o estado local de leitura).
    /// `is_partial = true` indica mensagem > 5 MB baixada inicialmente só com cabeçalho + texto.
    pub fn upsert_message_ex(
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

        let existing: Option<String> = tx
            .query_row(
                "SELECT id FROM messages WHERE dedup_key = ?1",
                params![dedup_key],
                |row| row.get(0),
            )
            .optional()?;

        if let Some(existing_id) = existing {
            tx.execute(
                "UPDATE messages
                 SET folder = ?1, uid = ?2, uidvalidity = ?3
                 WHERE id = ?4",
                params![folder.as_str(), uid as i64, uidvalidity as i64, existing_id],
            )?;
            tx.commit()?;
            return Ok(UpsertMessageOutcome {
                message_id: existing_id,
                is_new: false,
            });
        }

        let new_id = Uuid::new_v4().to_string();
        let now_iso = Utc::now().to_rfc3339();

        tx.execute(
            "INSERT INTO messages (
                id, account_id, folder, dedup_key,
                uid, uidvalidity, message_id_header, in_reply_to, references_header,
                from_name, from_email, to_addrs, cc_addrs,
                subject, preview, date_iso, date_ts,
                body_text, body_html_blocked, body_html_images, has_remote_images,
                is_read_local, read_at_local, is_partial, created_at
            ) VALUES (
                ?1, ?2, ?3, ?4,
                ?5, ?6, ?7, ?8, ?9,
                ?10, ?11, ?12, ?13,
                ?14, ?15, ?16, ?17,
                ?18, ?19, ?20, ?21,
                0, NULL, ?22, ?23
            )",
            params![
                new_id,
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
            is_new: true,
        })
    }
}
