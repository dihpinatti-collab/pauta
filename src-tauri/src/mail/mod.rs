pub mod headers;
pub mod imap;
pub mod oauth;
pub mod parser;
pub mod sanitize;
pub mod smtp;
pub mod sync;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Provider {
    Hotmail,
    Gmail,
    Imap,
}

impl Provider {
    pub fn as_str(&self) -> &'static str {
        match self {
            Provider::Hotmail => "hotmail",
            Provider::Gmail => "gmail",
            Provider::Imap => "imap",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "hotmail" | "outlook" => Provider::Hotmail,
            "gmail" => Provider::Gmail,
            _ => Provider::Imap,
        }
    }

    pub fn short_label(&self) -> &'static str {
        match self {
            Provider::Hotmail => "Outlook",
            Provider::Gmail => "Gmail",
            Provider::Imap => "IMAP",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TlsMode {
    Tls,
    StartTls,
    None,
}

impl TlsMode {
    pub fn as_str(&self) -> &'static str {
        match self {
            TlsMode::Tls => "tls",
            TlsMode::StartTls => "starttls",
            TlsMode::None => "none",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "starttls" => TlsMode::StartTls,
            "none" => TlsMode::None,
            _ => TlsMode::Tls,
        }
    }

    /// Em builds de produção (release), recusa IMAP sem criptografia (`TlsMode::None`),
    /// exceto quando autorizado explicitamente pela variável `PAUTA_ALLOW_INSECURE_IMAP=1`.
    pub fn ensure_allowed_for_account(&self, allow_insecure_env: bool, is_debug: bool) -> Result<(), String> {
        if *self == TlsMode::None && !is_debug && !allow_insecure_env {
            return Err(
                "Conexão IMAP sem TLS não é permitida em produção. Use TLS (993) ou STARTTLS (143).".into(),
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tls_tests {
    use super::*;

    #[test]
    fn rejects_plain_imap_in_release_without_env_opt_in() {
        assert!(TlsMode::None.ensure_allowed_for_account(false, false).is_err());
        assert!(TlsMode::None.ensure_allowed_for_account(true, false).is_ok());
        assert!(TlsMode::None.ensure_allowed_for_account(false, true).is_ok());
        assert!(TlsMode::Tls.ensure_allowed_for_account(false, false).is_ok());
        assert!(TlsMode::StartTls.ensure_allowed_for_account(false, false).is_ok());
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FolderKind {
    Inbox,
    Sent,
    Archive,
    Trash,
}

impl FolderKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            FolderKind::Inbox => "inbox",
            FolderKind::Sent => "sent",
            FolderKind::Archive => "archive",
            FolderKind::Trash => "trash",
        }
    }

    pub fn from_str(s: &str) -> Self {
        match s.to_ascii_lowercase().as_str() {
            "sent" => FolderKind::Sent,
            "archive" => FolderKind::Archive,
            "trash" => FolderKind::Trash,
            _ => FolderKind::Inbox,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub display_name: String,
    pub email: String,
    pub provider: Provider,
    pub imap_host: String,
    pub imap_port: u16,
    pub imap_tls: TlsMode,
    pub smtp_host: Option<String>,
    pub smtp_port: Option<u16>,
    pub smtp_tls: Option<TlsMode>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountSyncStatus {
    pub account_id: String,
    pub label: String,
    pub provider: Provider,
    pub state: String, // "ok" | "syncing" | "error" | "offline"
    pub detail: Option<String>,
    pub last_sync_iso: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AttachmentMeta {
    pub id: String,
    pub message_id: String,
    pub filename: String,
    pub mime_type: String,
    pub size_bytes: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageSummary {
    pub id: String,
    pub protocol_number: i64,
    pub account_id: String,
    pub account_email: String,
    pub provider: Provider,
    pub folder: FolderKind,
    pub from_name: String,
    pub from_email: String,
    pub subject: String,
    pub preview: String,
    pub date_iso: String,
    pub date_ts: i64,
    pub is_read_local: bool,
    pub read_at_local: Option<String>,
    pub replied_at_local: Option<String>,
    pub attachments_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MessageDetail {
    pub id: String,
    pub protocol_number: i64,
    pub account_id: String,
    pub account_email: String,
    pub provider: Provider,
    pub folder: FolderKind,
    pub from_name: String,
    pub from_email: String,
    pub to_addrs: String,
    pub cc_addrs: String,
    pub message_id_header: Option<String>,
    pub in_reply_to: Option<String>,
    pub references_header: Option<String>,
    pub subject: String,
    pub preview: String,
    pub date_iso: String,
    pub date_ts: i64,
    pub body_text: Option<String>,
    pub body_html_blocked: Option<String>,
    pub body_html_images: Option<String>,
    pub has_remote_images: bool,
    pub is_read_local: bool,
    pub read_at_local: Option<String>,
    pub replied_at_local: Option<String>,
    pub attachments: Vec<AttachmentMeta>,
}
