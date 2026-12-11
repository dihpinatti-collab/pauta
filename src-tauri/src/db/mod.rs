pub mod protocol;
pub mod queries;

use std::path::Path;
use std::sync::Mutex;

use rusqlite::Connection;

use crate::error::{PautaError, PautaResult};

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
        let conn = self.lock()?;
        conn.execute_batch(
            "
            PRAGMA journal_mode = WAL;
            PRAGMA foreign_keys = ON;
            PRAGMA busy_timeout = 5000;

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

            CREATE TABLE IF NOT EXISTS protocol_seq (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                next_number INTEGER NOT NULL
            );

            INSERT OR IGNORE INTO protocol_seq (id, next_number) VALUES (1, 1);

            CREATE TABLE IF NOT EXISTS messages (
                id TEXT PRIMARY KEY,
                protocol_number INTEGER NOT NULL UNIQUE,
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

            CREATE INDEX IF NOT EXISTS idx_messages_folder_date
                ON messages(folder, date_ts DESC);
            CREATE INDEX IF NOT EXISTS idx_messages_account_folder
                ON messages(account_id, folder, date_ts DESC);
            CREATE INDEX IF NOT EXISTS idx_messages_protocol
                ON messages(protocol_number DESC);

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

        // Migração aditiva segura para bancos SQLite criados antes desta revisão.
        let existing_cols: Vec<String> = conn
            .prepare("PRAGMA table_info(messages)")?
            .query_map([], |r| r.get::<_, String>(1))?
            .filter_map(Result::ok)
            .collect();
        if !existing_cols.iter().any(|name| name == "removed_at_server") {
            conn.execute("ALTER TABLE messages ADD COLUMN removed_at_server TEXT", [])?;
        }
        if !existing_cols.iter().any(|name| name == "is_partial") {
            conn.execute("ALTER TABLE messages ADD COLUMN is_partial INTEGER NOT NULL DEFAULT 0", [])?;
        }
        if !existing_cols.iter().any(|name| name == "replied_at_local") {
            conn.execute("ALTER TABLE messages ADD COLUMN replied_at_local TEXT", [])?;
        }
        Ok(())
    }
}
