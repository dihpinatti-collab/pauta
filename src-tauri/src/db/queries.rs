use std::collections::HashSet;

use chrono::Local;
use rusqlite::{params, OptionalExtension, TransactionBehavior};

use crate::db::Database;
use crate::error::{PautaError, PautaResult};
use crate::mail::{
    Account, AttachmentMeta, FolderKind, MessageDetail, MessageSummary, Provider, TlsMode,
};

#[derive(Debug, Clone)]
pub struct ListMessagesFilter {
    pub folder: FolderKind,
    pub account_id: Option<String>,
    pub search: Option<String>,
    pub sort_by: String,  // "date" | "sender"
    pub sort_dir: String, // "asc" | "desc"
}

#[derive(Debug, Clone)]
pub struct AttachmentBinary {
    pub message_id: String,
    pub filename: String,
    pub content: Vec<u8>,
}


/// Prazos que as Preferências oferecem para os cartões do painel (0 = nunca somem).
pub const CARD_TTL_CHOICES: [u32; 5] = [0, 20, 60, 120, 300];

impl Database {
    pub fn insert_account(&self, account: &Account) -> PautaResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO accounts (
                id, display_name, email, provider,
                imap_host, imap_port, imap_tls,
                smtp_host, smtp_port, smtp_tls, created_at
            ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                account.id,
                account.display_name,
                account.email.to_ascii_lowercase(),
                account.provider.as_str(),
                account.imap_host,
                account.imap_port as i64,
                account.imap_tls.as_str(),
                account.smtp_host,
                account.smtp_port.map(|p| p as i64),
                account.smtp_tls.map(|t| t.as_str().to_string()),
                account.created_at,
            ],
        )?;
        Ok(())
    }

    pub fn list_accounts(&self) -> PautaResult<Vec<Account>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT id, display_name, email, provider,
                    imap_host, imap_port, imap_tls,
                    smtp_host, smtp_port, smtp_tls, created_at
             FROM accounts
             ORDER BY created_at ASC",
        )?;

        let rows = stmt.query_map([], |row| {
            let provider_str: String = row.get(3)?;
            let imap_tls_str: String = row.get(6)?;
            let smtp_tls_opt: Option<String> = row.get(9)?;
            let smtp_port_opt: Option<i64> = row.get(8)?;

            Ok(Account {
                id: row.get(0)?,
                display_name: row.get(1)?,
                email: row.get(2)?,
                provider: Provider::from_str(&provider_str),
                imap_host: row.get(4)?,
                imap_port: row.get::<_, i64>(5)? as u16,
                imap_tls: TlsMode::from_str(&imap_tls_str),
                smtp_host: row.get(7)?,
                smtp_port: smtp_port_opt.map(|p| p as u16),
                smtp_tls: smtp_tls_opt.map(|s| TlsMode::from_str(&s)),
                created_at: row.get(10)?,
            })
        })?;

        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn get_account(&self, account_id: &str) -> PautaResult<Option<Account>> {
        let accounts = self.list_accounts()?;
        Ok(accounts.into_iter().find(|a| a.id == account_id))
    }

    pub fn delete_account(&self, account_id: &str) -> PautaResult<()> {
        let conn = self.lock()?;
        conn.execute("DELETE FROM accounts WHERE id = ?1", params![account_id])?;
        Ok(())
    }

    pub fn get_folder_sync_state(
        &self,
        account_id: &str,
        folder: FolderKind,
    ) -> PautaResult<Option<(u32, u32)>> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT uidvalidity, last_uid FROM folder_sync_state WHERE account_id = ?1 AND folder = ?2",
                params![account_id, folder.as_str()],
                |r| Ok((r.get::<_, i64>(0)? as u32, r.get::<_, i64>(1)? as u32)),
            )
            .optional()?;
        Ok(row)
    }

    pub fn set_folder_sync_state(
        &self,
        account_id: &str,
        folder: FolderKind,
        uidvalidity: u32,
        last_uid: u32,
    ) -> PautaResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO folder_sync_state (account_id, folder, uidvalidity, last_uid)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(account_id, folder)
             DO UPDATE SET uidvalidity = excluded.uidvalidity, last_uid = excluded.last_uid",
            params![account_id, folder.as_str(), uidvalidity as i64, last_uid as i64],
        )?;
        Ok(())
    }

    pub fn list_messages(&self, filter: &ListMessagesFilter) -> PautaResult<Vec<MessageSummary>> {
        let conn = self.lock()?;

        let order_col = match filter.sort_by.as_str() {
            "sender" => "LOWER(m.from_name)",
            _ => "m.date_ts",
        };
        let order_dir = if filter.sort_dir.eq_ignore_ascii_case("asc") {
            "ASC"
        } else {
            "DESC"
        };

        let search_pattern = filter
            .search
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|s| format!("%{}%", s.to_lowercase()));

        let sql = format!(
            "SELECT
                m.id, m.account_id, a.email, a.provider, m.folder,
                m.from_name, m.from_email, m.subject, m.preview, m.date_iso, m.date_ts,
                m.is_read_local, m.read_at_local, m.replied_at_local,
                (SELECT COUNT(*) FROM attachments att WHERE att.message_id = m.id) AS att_count
             FROM messages m
             JOIN accounts a ON a.id = m.account_id
             WHERE m.folder = ?1
               AND (?2 IS NULL OR m.account_id = ?2)
               AND (
                   ?3 IS NULL
                   OR LOWER(m.from_name) LIKE ?3
                   OR LOWER(m.from_email) LIKE ?3
                   OR LOWER(m.subject) LIKE ?3
                   OR LOWER(COALESCE(m.body_text, '')) LIKE ?3
                   OR LOWER(COALESCE(m.body_html_blocked, '')) LIKE ?3
               )
             ORDER BY {order_col} {order_dir}, m.id DESC
             LIMIT 1000"
        );

        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(
            params![filter.folder.as_str(), filter.account_id, search_pattern],
            |row| {
                let provider_str: String = row.get(3)?;
                let folder_str: String = row.get(4)?;
                Ok(MessageSummary {
                    id: row.get(0)?,
                    account_id: row.get(1)?,
                    account_email: row.get(2)?,
                    provider: Provider::from_str(&provider_str),
                    folder: FolderKind::from_str(&folder_str),
                    from_name: row.get(5)?,
                    from_email: row.get(6)?,
                    subject: row.get(7)?,
                    preview: row.get(8)?,
                    date_iso: row.get(9)?,
                    date_ts: row.get(10)?,
                    is_read_local: row.get::<_, i64>(11)? != 0,
                    read_at_local: row.get(12)?,
                    replied_at_local: row.get(13)?,
                    attachments_count: row.get(14)?,
                })
            },
        )?;

        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    /// Lê a mensagem completa e registra "LIDO hh:mm" SOMENTE no banco local (v0).
    pub fn get_message_and_mark_read_local(&self, message_id: &str) -> PautaResult<MessageDetail> {
        let conn = self.lock()?;

        let already_read: Option<(i64, Option<String>)> = conn
            .query_row(
                "SELECT is_read_local, read_at_local FROM messages WHERE id = ?1",
                params![message_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        let (is_read, existing_stamp) =
            already_read.ok_or_else(|| PautaError::NotFound("Mensagem não encontrada.".into()))?;

        if is_read == 0 || existing_stamp.is_none() {
            let stamp = Local::now().format("%H:%M").to_string();
            conn.execute(
                "UPDATE messages SET is_read_local = 1, read_at_local = ?1 WHERE id = ?2",
                params![stamp, message_id],
            )?;
        }

        let mut detail = conn.query_row(
            "SELECT
                m.id, m.account_id, a.email, a.provider, m.folder,
                m.from_name, m.from_email, m.to_addrs, m.cc_addrs,
                m.message_id_header, m.in_reply_to, m.references_header,
                m.subject, m.preview, m.date_iso, m.date_ts,
                m.body_text, m.body_html_blocked, m.body_html_images, m.has_remote_images,
                m.is_read_local, m.read_at_local, m.replied_at_local
             FROM messages m
             JOIN accounts a ON a.id = m.account_id
             WHERE m.id = ?1",
            params![message_id],
            |row| {
                let provider_str: String = row.get(3)?;
                let folder_str: String = row.get(4)?;
                Ok(MessageDetail {
                    id: row.get(0)?,
                    account_id: row.get(1)?,
                    account_email: row.get(2)?,
                    provider: Provider::from_str(&provider_str),
                    folder: FolderKind::from_str(&folder_str),
                    from_name: row.get(5)?,
                    from_email: row.get(6)?,
                    to_addrs: row.get(7)?,
                    cc_addrs: row.get(8)?,
                    message_id_header: row.get(9)?,
                    in_reply_to: row.get(10)?,
                    references_header: row.get(11)?,
                    subject: row.get(12)?,
                    preview: row.get(13)?,
                    date_iso: row.get(14)?,
                    date_ts: row.get(15)?,
                    body_text: row.get(16)?,
                    body_html_blocked: row.get(17)?,
                    body_html_images: row.get(18)?,
                    has_remote_images: row.get::<_, i64>(19)? != 0,
                    is_read_local: row.get::<_, i64>(20)? != 0,
                    read_at_local: row.get(21)?,
                    replied_at_local: row.get(22)?,
                    attachments: Vec::new(),
                })
            },
        )?;

        let mut att_stmt = conn.prepare(
            "SELECT id, message_id, filename, mime_type, size_bytes
             FROM attachments
             WHERE message_id = ?1
             ORDER BY filename ASC",
        )?;

        let att_rows = att_stmt.query_map(params![message_id], |r| {
            Ok(AttachmentMeta {
                id: r.get(0)?,
                message_id: r.get(1)?,
                filename: r.get(2)?,
                mime_type: r.get(3)?,
                size_bytes: r.get(4)?,
            })
        })?;

        for row in att_rows {
            detail.attachments.push(row?);
        }

        Ok(detail)
    }

    pub fn get_attachment_binary(&self, attachment_id: &str) -> PautaResult<AttachmentBinary> {
        let conn = self.lock()?;
        conn.query_row(
            "SELECT message_id, filename, content FROM attachments WHERE id = ?1",
            params![attachment_id],
            |r| {
                Ok(AttachmentBinary {
                    message_id: r.get(0)?,
                    filename: r.get(1)?,
                    content: r.get(2)?,
                })
            },
        )
        .optional()?
        .ok_or_else(|| PautaError::NotFound("Anexo não encontrado no cache local.".into()))
    }

    pub fn count_inbox_unread(&self) -> PautaResult<(i64, i64)> {
        let conn = self.lock()?;
        let total: i64 = conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE folder = 'inbox'",
            [],
            |r| r.get(0),
        )?;
        let unread: i64 = conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE folder = 'inbox' AND is_read_local = 0",
            [],
            |r| r.get(0),
        )?;
        Ok((total, unread))
    }

    /// Apaga do cache local (numa transação, junto com os anexos) as mensagens da pasta
    /// cujo UID não existe mais no servidor. Nada é alterado no servidor.
    pub fn delete_missing_uids(
        &self,
        account_id: &str,
        folder: FolderKind,
        uidvalidity: u32,
        server_uids: &HashSet<u32>,
    ) -> PautaResult<usize> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        let local_rows: Vec<(String, u32)> = {
            let mut stmt = tx.prepare(
                "SELECT id, uid FROM messages
                 WHERE account_id = ?1
                   AND folder = ?2
                   AND uidvalidity = ?3",
            )?;
            let rows = stmt
                .query_map(
                    params![account_id, folder.as_str(), uidvalidity as i64],
                    |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u32)),
                )?
                .filter_map(Result::ok)
                .collect();
            rows
        };

        let mut deleted = 0usize;
        for (msg_id, uid) in local_rows {
            if !server_uids.contains(&uid) {
                tx.execute("DELETE FROM attachments WHERE message_id = ?1", params![msg_id])?;
                tx.execute("DELETE FROM messages WHERE id = ?1", params![msg_id])?;
                deleted += 1;
            }
        }

        tx.commit()?;
        Ok(deleted)
    }

    /// Quando o UIDVALIDITY muda, após remarcar as mensagens conhecidas pelo dedup_key,
    /// apaga do cache local (junto com os anexos, numa transação) as que ficaram com UIDVALIDITY antigo.
    pub fn delete_stale_uidvalidity_messages(
        &self,
        account_id: &str,
        folder: FolderKind,
        current_uidvalidity: u32,
    ) -> PautaResult<usize> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        tx.execute(
            "DELETE FROM attachments
             WHERE message_id IN (
                 SELECT id FROM messages
                 WHERE account_id = ?1
                   AND folder = ?2
                   AND uidvalidity != ?3
             )",
            params![account_id, folder.as_str(), current_uidvalidity as i64],
        )?;
        let count = tx.execute(
            "DELETE FROM messages
             WHERE account_id = ?1
               AND folder = ?2
               AND uidvalidity != ?3",
            params![account_id, folder.as_str(), current_uidvalidity as i64],
        )?;

        tx.commit()?;
        Ok(count)
    }

    /// Retorna metadados de busca sob demanda para mensagens parciais (> 5 MB).
    pub fn get_message_partial_meta(
        &self,
        message_id: &str,
    ) -> PautaResult<Option<(String, FolderKind, u32, bool)>> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT account_id, folder, uid, is_partial FROM messages WHERE id = ?1",
                params![message_id],
                |r| {
                    let folder_s: String = r.get(1)?;
                    Ok((
                        r.get::<_, String>(0)?,
                        FolderKind::from_str(&folder_s),
                        r.get::<_, i64>(2)? as u32,
                        r.get::<_, i64>(3)? != 0,
                    ))
                },
            )
            .optional()?;
        Ok(row)
    }

    /// Hidrata o corpo completo e os anexos de uma mensagem anteriormente baixada parcialmente (> 5 MB),
    /// preservando o estado local de leitura.
    pub fn hydrate_partial_message(
        &self,
        message_id: &str,
        parsed: &crate::mail::parser::ParsedMessage,
    ) -> PautaResult<()> {
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        tx.execute(
            "UPDATE messages
             SET body_text = ?1,
                 body_html_blocked = ?2,
                 body_html_images = ?3,
                 has_remote_images = ?4,
                 preview = ?5,
                 is_partial = 0
             WHERE id = ?6",
            params![
                parsed.body_text,
                parsed.body_html_blocked,
                parsed.body_html_images,
                if parsed.has_remote_images { 1 } else { 0 },
                parsed.preview,
                message_id,
            ],
        )?;
        tx.execute("DELETE FROM attachments WHERE message_id = ?1", params![message_id])?;
        for att in &parsed.attachments {
            let att_id = uuid::Uuid::new_v4().to_string();
            tx.execute(
                "INSERT INTO attachments (id, message_id, filename, mime_type, size_bytes, content)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![
                    att_id,
                    message_id,
                    att.filename,
                    att.mime_type,
                    att.content.len() as i64,
                    att.content,
                ],
            )?;
        }
        tx.commit()?;
        Ok(())
    }

    pub fn count_archive_messages(&self) -> PautaResult<i64> {
        let conn = self.lock()?;
        let count: i64 = conn.query_row(
            "SELECT COUNT(*) FROM messages WHERE folder = 'archive'",
            [],
            |r| r.get(0),
        )?;
        Ok(count)
    }

    pub fn list_message_attachments_with_bytes(
        &self,
        message_id: &str,
    ) -> PautaResult<Vec<crate::mail::smtp::OutgoingAttachment>> {
        let conn = self.lock()?;
        let mut stmt = conn.prepare(
            "SELECT filename, mime_type, content FROM attachments WHERE message_id = ?1 ORDER BY filename ASC",
        )?;
        let rows = stmt.query_map(params![message_id], |r| {
            Ok(crate::mail::smtp::OutgoingAttachment {
                filename: r.get(0)?,
                mime_type: r.get(1)?,
                content: r.get(2)?,
            })
        })?;
        let mut out = Vec::new();
        for row in rows {
            out.push(row?);
        }
        Ok(out)
    }

    pub fn mark_message_replied_local(&self, message_id: &str) -> PautaResult<String> {
        let stamp = Local::now().format("%H:%M").to_string();
        let conn = self.lock()?;
        conn.execute(
            "UPDATE messages SET replied_at_local = ?1 WHERE id = ?2",
            params![stamp, message_id],
        )?;
        Ok(stamp)
    }

    pub fn move_message_folder_local(&self, message_id: &str, target: FolderKind) -> PautaResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "UPDATE messages SET folder = ?1 WHERE id = ?2",
            params![target.as_str(), message_id],
        )?;
        Ok(())
    }

    pub fn get_message_server_loc(
        &self,
        message_id: &str,
    ) -> PautaResult<Option<(String, FolderKind, u32, bool)>> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT account_id, folder, uid, is_read_local FROM messages WHERE id = ?1",
                params![message_id],
                |r| {
                    let f: String = r.get(1)?;
                    Ok((
                        r.get::<_, String>(0)?,
                        FolderKind::from_str(&f),
                        r.get::<_, i64>(2)? as u32,
                        r.get::<_, i64>(3)? != 0,
                    ))
                },
            )
            .optional()?;
        Ok(row)
    }

    /// Preferência v1: marcar como lido no servidor (desligada por padrão).
    pub fn get_mark_read_on_server(&self) -> PautaResult<bool> {
        let conn = self.lock()?;
        let val: Option<String> = conn
            .query_row(
                "SELECT value FROM app_preferences WHERE key = 'mark_read_on_server'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(val.as_deref() == Some("true"))
    }

    /// "Abrir o painel ao começar a gravar": ligada por padrão. A chave no banco continua
    /// `show_minibar`, do tempo em que era a barra mínima.

    pub fn get_show_minibar(&self) -> PautaResult<bool> {
        let conn = self.lock()?;
        let val: Option<String> = conn
            .query_row("SELECT value FROM app_preferences WHERE key = 'show_minibar'", [], |r| r.get(0))
            .optional()?;
        Ok(val.as_deref() != Some("false"))
    }

    pub fn set_show_minibar(&self, enabled: bool) -> PautaResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO app_preferences (key, value) VALUES ('show_minibar', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![if enabled { "true" } else { "false" }],
        )?;
        Ok(())
    }

    /// Em quantos segundos um cartão de pergunta some do painel (0 = nunca). Padrão: 60.
    pub fn get_card_ttl_secs(&self) -> PautaResult<u32> {
        let conn = self.lock()?;
        let val: Option<String> = conn
            .query_row("SELECT value FROM app_preferences WHERE key = 'card_ttl_secs'", [], |r| r.get(0))
            .optional()?;
        Ok(val.and_then(|v| v.parse().ok()).filter(|v| CARD_TTL_CHOICES.contains(v)).unwrap_or(60))
    }

    pub fn set_card_ttl_secs(&self, secs: u32) -> PautaResult<()> {
        if !CARD_TTL_CHOICES.contains(&secs) {
            return Err(crate::error::PautaError::Config(format!("Prazo dos cartões inválido: {secs} s.")));
        }
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO app_preferences (key, value) VALUES ('card_ttl_secs', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![secs.to_string()],
        )?;
        Ok(())
    }

    pub fn set_mark_read_on_server(&self, enabled: bool) -> PautaResult<()> {
        let conn = self.lock()?;
        conn.execute(
            "INSERT INTO app_preferences (key, value) VALUES ('mark_read_on_server', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![if enabled { "true" } else { "false" }],
        )?;
        Ok(())
    }

    /// Apaga do cache local (junto com os anexos, numa transação) todas as mensagens da pasta
    /// quando a caixa está vazia no servidor.
    pub fn delete_all_folder_messages(&self, account_id: &str, folder: FolderKind) -> PautaResult<usize> {
        let mut conn = self.lock()?;
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

        tx.execute(
            "DELETE FROM attachments
             WHERE message_id IN (
                 SELECT id FROM messages
                 WHERE account_id = ?1
                   AND folder = ?2
             )",
            params![account_id, folder.as_str()],
        )?;
        let count = tx.execute(
            "DELETE FROM messages
             WHERE account_id = ?1
               AND folder = ?2",
            params![account_id, folder.as_str()],
        )?;

        tx.commit()?;
        Ok(count)
    }
}

#[cfg(test)]
mod preferencias_tests {
    use crate::db::Database;

    #[test]
    fn barra_flutuante_ligada_por_padrao_e_guardada() {
        let db = Database::open_in_memory().unwrap();
        assert_eq!(db.get_card_ttl_secs().unwrap(), 60);
        db.set_card_ttl_secs(0).unwrap();
        assert_eq!(db.get_card_ttl_secs().unwrap(), 0);
        assert!(db.set_card_ttl_secs(7).is_err());
        assert!(db.get_show_minibar().unwrap());
        db.set_show_minibar(false).unwrap();
        assert!(!db.get_show_minibar().unwrap());
        db.set_show_minibar(true).unwrap();
        assert!(db.get_show_minibar().unwrap());
    }
}
