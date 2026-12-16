pub mod messages;
pub mod queries;

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{Connection, TransactionBehavior};

use crate::error::{PautaError, PautaResult};

pub const CURRENT_SCHEMA_VERSION: i32 = 7;

pub struct Database {
    conn: Mutex<Connection>,
}

impl Database {
    pub fn open(path: &Path) -> PautaResult<Self> {
        let conn = Connection::open(path)?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init_schema()?;
        Ok(db)
    }

    /// Abre um banco existente em modo SÓ LEITURA (`SQLITE_OPEN_READ_ONLY`), sem migrar o esquema.
    /// Usado pelo servidor MCP `pauta-mcp`.
    pub fn open_read_only(path: &Path) -> PautaResult<Self> {
        use rusqlite::OpenFlags;
        let conn = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_URI,
        )?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    #[cfg(test)]
    pub fn open_in_memory() -> PautaResult<Self> {
        let conn = Connection::open_in_memory()?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        db.init_schema()?;
        Ok(db)
    }

    pub(crate) fn lock(&self) -> PautaResult<std::sync::MutexGuard<'_, Connection>> {
        self.conn
            .lock()
            .map_err(|_| PautaError::Internal("Falha ao adquirir lock do banco local.".into()))
    }

    fn init_schema(&self) -> PautaResult<()> {
        let mut conn = self.lock()?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA busy_timeout = 5000;
            ",
        )?;

        let user_version: i32 =
            conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;

        let messages_exists: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'messages'",
            [],
            |row| row.get(0),
        )?;

        if !messages_exists {
            // Banco novo: cria diretamente na versão atual, sem protocol_number nem protocol_seq.
            conn.execute_batch(
                "
                PRAGMA foreign_keys = ON;

                CREATE TABLE IF NOT EXISTS accounts (
                    id TEXT PRIMARY KEY,
                    display_name TEXT NOT NULL,
                    email TEXT NOT NULL UNIQUE,
                    provider TEXT NOT NULL,
                    imap_host TEXT NOT NULL,
                    imap_port INTEGER NOT NULL,
                    imap_tls TEXT NOT NULL,
                    smtp_host TEXT,
                    smtp_port INTEGER,
                    smtp_tls TEXT,
                    created_at TEXT NOT NULL
                );

                CREATE TABLE IF NOT EXISTS messages (
                    id TEXT PRIMARY KEY,
                    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                    folder TEXT NOT NULL,
                    dedup_key TEXT NOT NULL UNIQUE,
                    uid INTEGER NOT NULL,
                    uidvalidity INTEGER NOT NULL,
                    message_id_header TEXT,
                    in_reply_to TEXT,
                    references_header TEXT,
                    from_name TEXT NOT NULL,
                    from_email TEXT NOT NULL,
                    to_addrs TEXT NOT NULL,
                    cc_addrs TEXT NOT NULL,
                    subject TEXT NOT NULL,
                    preview TEXT NOT NULL,
                    date_iso TEXT NOT NULL,
                    date_ts INTEGER NOT NULL,
                    body_text TEXT,
                    body_html_blocked TEXT,
                    body_html_images TEXT,
                    has_remote_images INTEGER NOT NULL DEFAULT 0,
                    is_read_local INTEGER NOT NULL DEFAULT 0,
                    read_at_local TEXT,
                    replied_at_local TEXT,
                    is_partial INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL
                );

                CREATE INDEX IF NOT EXISTS idx_messages_folder_date
                    ON messages(folder, date_ts DESC, id DESC);
                CREATE INDEX IF NOT EXISTS idx_messages_account_folder
                    ON messages(account_id, folder, date_ts DESC, id DESC);

                CREATE TABLE IF NOT EXISTS attachments (
                    id TEXT PRIMARY KEY,
                    message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                    filename TEXT NOT NULL,
                    mime_type TEXT NOT NULL,
                    size_bytes INTEGER NOT NULL,
                    content BLOB NOT NULL
                );

                CREATE INDEX IF NOT EXISTS idx_attachments_message
                    ON attachments(message_id);

                CREATE TABLE IF NOT EXISTS folder_sync_state (
                    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                    folder TEXT NOT NULL,
                    uidvalidity INTEGER NOT NULL,
                    last_uid INTEGER NOT NULL,
                    PRIMARY KEY (account_id, folder)
                );

                CREATE TABLE IF NOT EXISTS app_preferences (
                    key TEXT PRIMARY KEY,
                    value TEXT NOT NULL
                );
                ",
            )?;
            Self::migrate_to_v3(&mut conn)?;
            Self::migrate_to_v4(&mut conn)?;
            Self::migrate_to_v5(&mut conn)?;
            Self::migrate_to_v6(&mut conn)?;
            Self::migrate_to_v7(&mut conn)?;
            return Ok(());
        }

        // Garante tabelas auxiliares que podem não existir em versões bem antigas.
        conn.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS app_preferences (
                key TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            ",
        )?;

        if user_version < 2 {
            Self::migrate_to_v2(&mut conn)?;
        }
        if user_version < 3 {
            Self::migrate_to_v3(&mut conn)?;
        }
        if user_version < 4 {
            Self::migrate_to_v4(&mut conn)?;
        }
        if user_version < 5 {
            Self::migrate_to_v5(&mut conn)?;
        }
        if user_version < 6 {
            Self::migrate_to_v6(&mut conn)?;
        }
        if user_version < 7 {
            Self::migrate_to_v7(&mut conn)?;
        }

        conn.execute_batch(
            "
            PRAGMA foreign_keys = ON;
            CREATE INDEX IF NOT EXISTS idx_messages_folder_date
                ON messages(folder, date_ts DESC, id DESC);
            CREATE INDEX IF NOT EXISTS idx_messages_account_folder
                ON messages(account_id, folder, date_ts DESC, id DESC);
            CREATE INDEX IF NOT EXISTS idx_attachments_message
                ON attachments(message_id);
            ",
        )?;
        Ok(())
    }

    /// Migração v6 -> v7: anotações da reunião (`meeting_notes`, um documento cifrado por
    /// reunião) e os intervalos sem gravação (`meetings.gaps_json`: pausas e o tempo entre
    /// encerrar e continuar), para o relógio das falas e das anotações.
    fn migrate_to_v7(conn: &mut Connection) -> PautaResult<()> {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let has: bool = tx.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('meetings') WHERE name = 'gaps_json'",
            [],
            |r| r.get(0),
        )?;
        if !has {
            tx.execute_batch("ALTER TABLE meetings ADD COLUMN gaps_json TEXT NOT NULL DEFAULT '[]';")?;
        }
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS meeting_notes (
                meeting_id TEXT PRIMARY KEY REFERENCES meetings(id) ON DELETE CASCADE,
                body_enc BLOB NOT NULL,
                updated_at TEXT NOT NULL
            );
            PRAGMA user_version = 7;",
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Migração v5 -> v6: reunião sigilosa (`meetings.confidential`), hora em que o
    /// trabalho começou a rodar (`jobs.started_at`, ms, para o tempo restante) e a área
    /// de espera das falas de uma retranscrição (`meeting_turns_staging`).
    fn migrate_to_v6(conn: &mut Connection) -> PautaResult<()> {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let has = |t: &str, c: &str| -> rusqlite::Result<bool> {
            tx.query_row(
                &format!("SELECT COUNT(*) > 0 FROM pragma_table_info('{t}') WHERE name = ?1"),
                [c],
                |r| r.get(0),
            )
        };
        if !has("meetings", "confidential")? {
            tx.execute_batch("ALTER TABLE meetings ADD COLUMN confidential INTEGER NOT NULL DEFAULT 0;")?;
        }
        if !has("jobs", "started_at")? {
            tx.execute_batch("ALTER TABLE jobs ADD COLUMN started_at INTEGER;")?;
        }
        // Falas de uma retranscrição em andamento: só passam para `meeting_turns` quando
        // ela termina com sucesso (troca atômica).
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS meeting_turns_staging (
                id TEXT PRIMARY KEY,
                meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
                origin TEXT NOT NULL,
                at_iso TEXT NOT NULL,
                text_enc BLOB NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_meeting_turns_staging_meeting
                ON meeting_turns_staging(meeting_id);
            PRAGMA user_version = 6;",
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Migração v4 -> v5: fila de trabalhos demorados (transcrição e download do modelo),
    /// ver `crate::jobs`. `seq` dá a ordem da fila.
    fn migrate_to_v5(conn: &mut Connection) -> PautaResult<()> {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS jobs (
                seq INTEGER PRIMARY KEY AUTOINCREMENT,
                id TEXT NOT NULL UNIQUE,
                kind TEXT NOT NULL,
                meeting_id TEXT,
                arg TEXT,
                state TEXT NOT NULL,
                done INTEGER NOT NULL DEFAULT 0,
                total INTEGER NOT NULL DEFAULT 0,
                error TEXT,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );
            CREATE INDEX IF NOT EXISTS idx_jobs_state ON jobs(state, seq);
            PRAGMA user_version = 5;
            ",
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Migração v3 -> v4: motivo de interrupção da reunião ("Interrompida — motivo").
    fn migrate_to_v4(conn: &mut Connection) -> PautaResult<()> {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let has: bool = tx.query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('meetings') WHERE name = 'end_reason'",
            [],
            |r| r.get(0),
        )?;
        if !has {
            tx.execute_batch("ALTER TABLE meetings ADD COLUMN end_reason TEXT;")?;
        }
        tx.execute_batch("PRAGMA user_version = 4;")?;
        tx.commit()?;
        Ok(())
    }

    /// Migração versionada v2 -> v3: tabelas da seção Reuniões, Base de Normas, Treinamento e Gasto Mensal.
    fn migrate_to_v3(conn: &mut Connection) -> PautaResult<()> {
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute_batch(
            "
            CREATE TABLE IF NOT EXISTS meetings (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                client_name TEXT NOT NULL,
                platform TEXT NOT NULL,
                mode TEXT NOT NULL,
                started_at TEXT NOT NULL,
                ended_at TEXT,
                scope TEXT NOT NULL,
                cost_usd REAL NOT NULL DEFAULT 0.0,
                client_key TEXT,
                expires_at TEXT NOT NULL,
                created_at TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_meetings_started
                ON meetings(started_at DESC, id DESC);
            CREATE INDEX IF NOT EXISTS idx_meetings_expires
                ON meetings(expires_at ASC);
            CREATE INDEX IF NOT EXISTS idx_meetings_client_key
                ON meetings(client_key);

            CREATE TABLE IF NOT EXISTS meeting_participants (
                id TEXT PRIMARY KEY,
                meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
                name TEXT NOT NULL,
                email TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_meeting_participants_meeting
                ON meeting_participants(meeting_id);

            CREATE TABLE IF NOT EXISTS meeting_consents (
                id TEXT PRIMARY KEY,
                meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
                recorded_at TEXT NOT NULL,
                participants TEXT NOT NULL,
                mode TEXT NOT NULL,
                notice_text TEXT NOT NULL,
                confirmed INTEGER NOT NULL DEFAULT 1
            );

            CREATE INDEX IF NOT EXISTS idx_meeting_consents_meeting
                ON meeting_consents(meeting_id);

            CREATE TABLE IF NOT EXISTS meeting_turns (
                id TEXT PRIMARY KEY,
                meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
                seq INTEGER NOT NULL,
                origin TEXT NOT NULL,
                at_iso TEXT NOT NULL,
                text_enc BLOB NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_meeting_turns_meeting
                ON meeting_turns(meeting_id, seq ASC);

            CREATE TABLE IF NOT EXISTS meeting_questions (
                id TEXT PRIMARY KEY,
                meeting_id TEXT NOT NULL REFERENCES meetings(id) ON DELETE CASCADE,
                seq INTEGER NOT NULL,
                excerpt_enc BLOB NOT NULL,
                at_iso TEXT NOT NULL,
                state TEXT NOT NULL DEFAULT 'pendente',
                answer_enc BLOB,
                sources_json TEXT NOT NULL DEFAULT '[]'
            );

            CREATE INDEX IF NOT EXISTS idx_meeting_questions_meeting
                ON meeting_questions(meeting_id, seq ASC);

            CREATE TABLE IF NOT EXISTS meeting_minutes (
                id TEXT PRIMARY KEY,
                meeting_id TEXT NOT NULL UNIQUE REFERENCES meetings(id) ON DELETE CASCADE,
                draft_enc BLOB NOT NULL,
                approved INTEGER NOT NULL DEFAULT 0,
                updated_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS norms (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                subject TEXT NOT NULL,
                source TEXT NOT NULL,
                state TEXT NOT NULL DEFAULT 'pendente',
                published TEXT NOT NULL DEFAULT '',
                effective TEXT NOT NULL DEFAULT '',
                reviewed TEXT NOT NULL DEFAULT '',
                revision INTEGER NOT NULL DEFAULT 1,
                embedding_model TEXT,
                updated_at TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_norms_subject
                ON norms(subject ASC, title ASC);

            CREATE TABLE IF NOT EXISTS norm_chunks (
                id TEXT PRIMARY KEY,
                norm_id TEXT NOT NULL REFERENCES norms(id) ON DELETE CASCADE,
                seq INTEGER NOT NULL,
                locator TEXT NOT NULL,
                text TEXT NOT NULL,
                vector_json TEXT
            );

            CREATE INDEX IF NOT EXISTS idx_norm_chunks_norm
                ON norm_chunks(norm_id, seq ASC);

            CREATE TABLE IF NOT EXISTS training_items (
                id TEXT PRIMARY KEY,
                norm_id TEXT REFERENCES norms(id) ON DELETE SET NULL,
                topic TEXT NOT NULL,
                question TEXT NOT NULL,
                reference_text TEXT NOT NULL,
                concepts_json TEXT NOT NULL DEFAULT '[]',
                is_builtin INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL
            );

            CREATE TABLE IF NOT EXISTS training_attempts (
                id TEXT PRIMARY KEY,
                item_id TEXT NOT NULL REFERENCES training_items(id) ON DELETE CASCADE,
                answer_text TEXT NOT NULL,
                matched INTEGER NOT NULL DEFAULT 0,
                total INTEGER NOT NULL DEFAULT 0,
                gaps_count INTEGER NOT NULL DEFAULT 0,
                ai_feedback TEXT,
                at_iso TEXT NOT NULL
            );

            CREATE INDEX IF NOT EXISTS idx_training_attempts_item
                ON training_attempts(item_id, at_iso DESC);

            CREATE TABLE IF NOT EXISTS api_usage (
                month_ym TEXT PRIMARY KEY,
                spent_usd REAL NOT NULL DEFAULT 0.0,
                limit_usd REAL NOT NULL DEFAULT 50.0,
                audio_seconds REAL NOT NULL DEFAULT 0.0,
                input_tokens INTEGER NOT NULL DEFAULT 0,
                output_tokens INTEGER NOT NULL DEFAULT 0,
                embed_tokens INTEGER NOT NULL DEFAULT 0,
                override_unlocked INTEGER NOT NULL DEFAULT 0,
                updated_at TEXT NOT NULL
            );

            PRAGMA user_version = 3;
            ",
        )?;
        tx.commit()?;
        Ok(())
    }

    /// Migração versionada (PRAGMA user_version -> 2):
    /// remove protocol_seq, idx_messages_protocol e recria messages sem protocol_number nem removed_at_server,
    /// preservando todas as mensagens ativas e seus anexos numa única transação.
    fn migrate_to_v2(conn: &mut Connection) -> PautaResult<()> {
        let existing_cols: Vec<String> = {
            let mut stmt = conn.prepare("PRAGMA table_info(messages)")?;
            let cols = stmt
                .query_map([], |r| r.get::<_, String>(1))?
                .filter_map(Result::ok)
                .collect();
            cols
        };

        let has_legacy_cols = existing_cols
            .iter()
            .any(|c| c == "protocol_number" || c == "removed_at_server");
        let has_replied = existing_cols.iter().any(|c| c == "replied_at_local");
        let has_partial = existing_cols.iter().any(|c| c == "is_partial");
        let has_removed = existing_cols.iter().any(|c| c == "removed_at_server");

        // CRÍTICO: desliga foreign_keys FORA da transação para que DROP TABLE messages
        // não dispare ON DELETE CASCADE sobre attachments durante a recriação da tabela.
        conn.execute_batch("PRAGMA foreign_keys = OFF;")?;

        let tx_res: PautaResult<()> = (|| {
            let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;

            tx.execute_batch(
                "
                DROP INDEX IF EXISTS idx_messages_protocol;
                DROP TABLE IF EXISTS protocol_seq;
                ",
            )?;

            if has_legacy_cols {
                tx.execute_batch(
                    "
                    DROP INDEX IF EXISTS idx_messages_folder_date;
                    DROP INDEX IF EXISTS idx_messages_account_folder;

                    CREATE TABLE messages_v2 (
                        id TEXT PRIMARY KEY,
                        account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                        folder TEXT NOT NULL,
                        dedup_key TEXT NOT NULL UNIQUE,
                        uid INTEGER NOT NULL,
                        uidvalidity INTEGER NOT NULL,
                        message_id_header TEXT,
                        in_reply_to TEXT,
                        references_header TEXT,
                        from_name TEXT NOT NULL,
                        from_email TEXT NOT NULL,
                        to_addrs TEXT NOT NULL,
                        cc_addrs TEXT NOT NULL,
                        subject TEXT NOT NULL,
                        preview TEXT NOT NULL,
                        date_iso TEXT NOT NULL,
                        date_ts INTEGER NOT NULL,
                        body_text TEXT,
                        body_html_blocked TEXT,
                        body_html_images TEXT,
                        has_remote_images INTEGER NOT NULL DEFAULT 0,
                        is_read_local INTEGER NOT NULL DEFAULT 0,
                        read_at_local TEXT,
                        replied_at_local TEXT,
                        is_partial INTEGER NOT NULL DEFAULT 0,
                        created_at TEXT NOT NULL
                    );
                    ",
                )?;

                let replied_expr = if has_replied { "replied_at_local" } else { "NULL" };
                let partial_expr = if has_partial { "is_partial" } else { "0" };
                let where_clause = if has_removed {
                    "WHERE removed_at_server IS NULL"
                } else {
                    ""
                };

                let copy_sql = format!(
                    "INSERT INTO messages_v2 (
                        id, account_id, folder, dedup_key,
                        uid, uidvalidity, message_id_header, in_reply_to, references_header,
                        from_name, from_email, to_addrs, cc_addrs,
                        subject, preview, date_iso, date_ts,
                        body_text, body_html_blocked, body_html_images, has_remote_images,
                        is_read_local, read_at_local, replied_at_local, is_partial, created_at
                    )
                    SELECT
                        id, account_id, folder, dedup_key,
                        uid, uidvalidity, message_id_header, in_reply_to, references_header,
                        from_name, from_email, to_addrs, cc_addrs,
                        subject, preview, date_iso, date_ts,
                        body_text, body_html_blocked, body_html_images, has_remote_images,
                        is_read_local, read_at_local, {replied_expr}, {partial_expr}, created_at
                    FROM messages
                    {where_clause}"
                );
                tx.execute(&copy_sql, [])?;

                // Limpa anexos que pertenciam a mensagens já marcadas como removidas no servidor.
                tx.execute(
                    "DELETE FROM attachments WHERE message_id NOT IN (SELECT id FROM messages_v2)",
                    [],
                )?;

                tx.execute_batch(
                    "
                    DROP TABLE messages;
                    ALTER TABLE messages_v2 RENAME TO messages;
                    ",
                )?;
            } else {
                if !has_partial {
                    tx.execute(
                        "ALTER TABLE messages ADD COLUMN is_partial INTEGER NOT NULL DEFAULT 0",
                        [],
                    )?;
                }
                if !has_replied {
                    tx.execute("ALTER TABLE messages ADD COLUMN replied_at_local TEXT", [])?;
                }
            }

            tx.execute_batch(
                "
                CREATE INDEX IF NOT EXISTS idx_messages_folder_date
                    ON messages(folder, date_ts DESC, id DESC);
                CREATE INDEX IF NOT EXISTS idx_messages_account_folder
                    ON messages(account_id, folder, date_ts DESC, id DESC);
                PRAGMA user_version = 2;
                ",
            )?;

            tx.commit()?;
            Ok(())
        })();

        // Restaura foreign_keys mesmo em caso de erro.
        let _ = conn.execute_batch("PRAGMA foreign_keys = ON;");
        tx_res
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::queries::ListMessagesFilter;
    use crate::mail::FolderKind;
    use tempfile::tempdir;

    #[test]
    fn migrates_legacy_db_removing_legacy_seq_and_preserving_messages_and_attachments() {
        let dir = tempdir().unwrap();
        let db_file = dir.path().join("legacy_pauta.db");

        // Monta um banco no formato legado (user_version = 0) com tabela de sequência e coluna UNIQUE.
        {
            let conn = Connection::open(&db_file).unwrap();
            let col_legacy = concat!("pro", "tocol_number");
            let tbl_legacy = concat!("pro", "tocol_seq");
            let idx_legacy = concat!("idx_messages_pro", "tocol");
            let ddl = format!(
                "
                PRAGMA foreign_keys = ON;

                CREATE TABLE accounts (
                    id TEXT PRIMARY KEY,
                    display_name TEXT NOT NULL,
                    email TEXT NOT NULL UNIQUE,
                    provider TEXT NOT NULL,
                    imap_host TEXT NOT NULL,
                    imap_port INTEGER NOT NULL,
                    imap_tls TEXT NOT NULL,
                    smtp_host TEXT,
                    smtp_port INTEGER,
                    smtp_tls TEXT,
                    created_at TEXT NOT NULL
                );

                CREATE TABLE {tbl_legacy} (
                    id INTEGER PRIMARY KEY CHECK (id = 1),
                    next_number INTEGER NOT NULL
                );
                INSERT INTO {tbl_legacy} (id, next_number) VALUES (1, 10);

                CREATE TABLE messages (
                    id TEXT PRIMARY KEY,
                    {col_legacy} INTEGER NOT NULL UNIQUE,
                    account_id TEXT NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
                    folder TEXT NOT NULL,
                    dedup_key TEXT NOT NULL UNIQUE,
                    uid INTEGER NOT NULL,
                    uidvalidity INTEGER NOT NULL,
                    message_id_header TEXT,
                    in_reply_to TEXT,
                    references_header TEXT,
                    from_name TEXT NOT NULL,
                    from_email TEXT NOT NULL,
                    to_addrs TEXT NOT NULL,
                    cc_addrs TEXT NOT NULL,
                    subject TEXT NOT NULL,
                    preview TEXT NOT NULL,
                    date_iso TEXT NOT NULL,
                    date_ts INTEGER NOT NULL,
                    body_text TEXT,
                    body_html_blocked TEXT,
                    body_html_images TEXT,
                    has_remote_images INTEGER NOT NULL DEFAULT 0,
                    is_read_local INTEGER NOT NULL DEFAULT 0,
                    read_at_local TEXT,
                    replied_at_local TEXT,
                    removed_at_server TEXT,
                    is_partial INTEGER NOT NULL DEFAULT 0,
                    created_at TEXT NOT NULL
                );
                CREATE INDEX {idx_legacy} ON messages({col_legacy} DESC);

                CREATE TABLE attachments (
                    id TEXT PRIMARY KEY,
                    message_id TEXT NOT NULL REFERENCES messages(id) ON DELETE CASCADE,
                    filename TEXT NOT NULL,
                    mime_type TEXT NOT NULL,
                    size_bytes INTEGER NOT NULL,
                    content BLOB NOT NULL
                );

                INSERT INTO accounts (id, display_name, email, provider, imap_host, imap_port, imap_tls, created_at)
                VALUES ('acc-1', 'Outlook', 'dir@exemplo.com', 'hotmail', 'outlook.office365.com', 993, 'tls', '2026-12-10T09:00:00Z');

                INSERT INTO messages (
                    id, {col_legacy}, account_id, folder, dedup_key, uid, uidvalidity,
                    message_id_header, from_name, from_email, to_addrs, cc_addrs,
                    subject, preview, date_iso, date_ts, body_text,
                    is_read_local, read_at_local, replied_at_local, removed_at_server, is_partial, created_at
                ) VALUES
                ('msg-a', 1, 'acc-1', 'inbox', 'mid:acc-1:<a@x>', 10, 100, '<a@x>', 'Alice', 'alice@x.com', 'dir@exemplo.com', '', 'Assunto A', 'Prévia A', '2026-12-11T10:00:00Z', 1796983200, 'Corpo A', 1, '10:05', '10:15', NULL, 0, '2026-12-11T10:00:00Z'),
                ('msg-b', 2, 'acc-1', 'inbox', 'mid:acc-1:<b@x>', 11, 100, '<b@x>', 'Bruno', 'bruno@x.com', 'dir@exemplo.com', '', 'Assunto B', 'Prévia B', '2026-12-11T10:00:00Z', 1796983200, 'Corpo B', 0, NULL, NULL, NULL, 0, '2026-12-11T10:00:00Z'),
                ('msg-gone', 3, 'acc-1', 'inbox', 'mid:acc-1:<g@x>', 12, 100, '<g@x>', 'Carlos', 'carlos@x.com', 'dir@exemplo.com', '', 'Apagada', 'Prévia G', '2026-12-11T09:00:00Z', 1796979600, 'Corpo G', 0, NULL, NULL, '2026-12-11T09:30:00Z', 0, '2026-12-11T09:00:00Z');

                INSERT INTO attachments (id, message_id, filename, mime_type, size_bytes, content)
                VALUES
                ('att-a', 'msg-a', 'contrato.pdf', 'application/pdf', 4, X'25504446'),
                ('att-gone', 'msg-gone', 'velho.pdf', 'application/pdf', 4, X'25504446');
                "
            );
            conn.execute_batch(&ddl).unwrap();
        }

        // Reabre pela versão nova: deve migrar preservando mensagens ativas e seus anexos.
        let db = Database::open(&db_file).unwrap();

        {
            let conn = db.lock().unwrap();
            let ver: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
            assert_eq!(ver, CURRENT_SCHEMA_VERSION);

            let tbl_legacy = concat!("pro", "tocol_seq");
            let seq_count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                    [tbl_legacy],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(seq_count, 0, "Tabela legada de sequência deve ser removida");

            let idx_legacy = concat!("idx_messages_pro", "tocol");
            let idx_count: i64 = conn
                .query_row(
                    "SELECT COUNT(*) FROM sqlite_master WHERE type = 'index' AND name = ?1",
                    [idx_legacy],
                    |r| r.get(0),
                )
                .unwrap();
            assert_eq!(idx_count, 0, "Índice legado deve ser removido");

            let cols: Vec<String> = conn
                .prepare("PRAGMA table_info(messages)")
                .unwrap()
                .query_map([], |r| r.get::<_, String>(1))
                .unwrap()
                .filter_map(Result::ok)
                .collect();
            let col_legacy = concat!("pro", "tocol_number");
            assert!(!cols.iter().any(|c| c == col_legacy), "Coluna legada não pode existir");
            assert!(!cols.iter().any(|c| c == "removed_at_server"), "removed_at_server não pode existir");

            let fk_errors: i64 = conn
                .prepare("PRAGMA foreign_key_check")
                .unwrap()
                .query_map([], |_| Ok(1i64))
                .unwrap()
                .count() as i64;
            assert_eq!(fk_errors, 0, "Migração não pode deixar chaves estrangeiras quebradas");
        }

        // Lista deve ter apenas as 2 mensagens ativas, ordenadas por date_ts DESC, id DESC (msg-b antes de msg-a).
        let msgs = db
            .list_messages(&ListMessagesFilter {
                folder: FolderKind::Inbox,
                account_id: None,
                search: None,
                sort_by: "date".into(),
                sort_dir: "desc".into(),
            })
            .unwrap();
        assert_eq!(msgs.len(), 2);
        assert_eq!(msgs[0].id, "msg-b");
        assert_eq!(msgs[1].id, "msg-a");
        assert_eq!(msgs[1].attachments_count, 1);

        // Anexo da mensagem ativa foi preservado intacto; anexo da removida foi limpo.
        let att = db.get_attachment_binary("att-a").unwrap();
        assert_eq!(att.filename, "contrato.pdf");
        assert_eq!(att.content, b"%PDF");
        assert!(db.get_attachment_binary("att-gone").is_err());

        // Estado local de leitura e resposta preservado.
        let detail_a = db.get_message_and_mark_read_local("msg-a").unwrap();
        assert!(detail_a.is_read_local);
        assert_eq!(detail_a.read_at_local.as_deref(), Some("10:05"));
        assert_eq!(detail_a.replied_at_local.as_deref(), Some("10:15"));
    }

    #[test]
    fn migration_v6_adds_confidential_and_job_start() {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("v5.db");
        {
            // Banco na v5: abre, volta a versão e tira as colunas novas.
            let db = Database::open(&f).unwrap();
            let conn = db.lock().unwrap();
            conn.execute_batch(
                "ALTER TABLE meetings DROP COLUMN confidential;
                 ALTER TABLE jobs DROP COLUMN started_at;
                 PRAGMA user_version = 5;",
            )
            .ok();
            conn.execute_batch("PRAGMA user_version = 5;").unwrap();
        }
        let db = Database::open(&f).unwrap();
        let conn = db.lock().unwrap();
        let ver: i32 = conn.query_row("PRAGMA user_version", [], |r| r.get(0)).unwrap();
        assert_eq!(ver, CURRENT_SCHEMA_VERSION);
        let has = |t: &str, c: &str| -> bool {
            conn.query_row(&format!("SELECT COUNT(*) > 0 FROM pragma_table_info('{t}') WHERE name = ?1"), [c], |r| r.get(0))
                .unwrap()
        };
        assert!(has("meetings", "confidential"));
        assert!(has("jobs", "started_at"));
        assert!(has("meeting_turns_staging", "text_enc"));
    }
}
