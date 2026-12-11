//! Contexto da reunião adquirido aos poucos, sem formulário.
//!
//! A gravação começa como "Nova gravação". Enquanto a conversa acontece, o app sugere
//! plataforma, participantes, cliente e título a partir de dados que já estão no
//! computador: os apps de chamada abertos, as falas transcritas e os remetentes da
//! Entrada. Tudo é local e sem custo; o diretor confirma cada sugestão com um clique.

use std::collections::{BTreeMap, HashSet};

use rusqlite::params;
use serde::Serialize;
use uuid::Uuid;

use crate::db::Database;
use crate::error::{PautaError, PautaResult};
use crate::meetings::signals::normalize_pt;
use crate::meetings::{MeetingPlatform, PUBLIC_EMAIL_DOMAINS};

/// Título de toda gravação recém-iniciada, até o diretor aceitar outro.
pub const DEFAULT_RECORDING_TITLE: &str = "Nova gravação";

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct ParticipantHint {
    pub name: String,
    pub email: String,
    /// Por que o app acha que essa pessoa está na reunião (mostrado ao diretor).
    pub evidence: String,
}

#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
pub struct ContextSuggestion {
    pub title: Option<String>,
    pub client_name: Option<String>,
    pub client_key: Option<String>,
    pub client_evidence: Option<String>,
    pub participants: Vec<ParticipantHint>,
}

/// Plataforma provável pelos processos abertos. Meet roda no navegador e não é detectável.
pub fn platform_from_process_names<S: AsRef<str>>(names: &[S]) -> Option<MeetingPlatform> {
    let lower: HashSet<String> = names.iter().map(|n| n.as_ref().to_ascii_lowercase()).collect();
    let has = |cands: &[&str]| cands.iter().any(|c| lower.contains(*c));
    if has(&["ms-teams.exe", "teams.exe"]) {
        Some(MeetingPlatform::Teams)
    } else if has(&["zoom.exe"]) {
        Some(MeetingPlatform::Zoom)
    } else if has(&["whatsapp.exe", "whatsapp.root.exe"]) {
        Some(MeetingPlatform::Whatsapp)
    } else {
        None
    }
}

/// Lê os nomes dos processos em execução (Windows). Fora do Windows não detecta nada.
pub fn running_process_names() -> Vec<String> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::Diagnostics::ToolHelp::{
            CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W, TH32CS_SNAPPROCESS,
        };
        let mut out = Vec::new();
        // SAFETY: snapshot e estrutura seguem o contrato da ToolHelp32; o handle é fechado no fim.
        unsafe {
            let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
            if snap == INVALID_HANDLE_VALUE {
                return out;
            }
            let mut entry: PROCESSENTRY32W = std::mem::zeroed();
            entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
            if Process32FirstW(snap, &mut entry) != 0 {
                loop {
                    let len = entry.szExeFile.iter().position(|&c| c == 0).unwrap_or(entry.szExeFile.len());
                    out.push(String::from_utf16_lossy(&entry.szExeFile[..len]));
                    if Process32NextW(snap, &mut entry) == 0 {
                        break;
                    }
                }
            }
            CloseHandle(snap);
        }
        out
    }
    #[cfg(not(windows))]
    {
        Vec::new()
    }
}

pub fn detect_call_platform() -> Option<MeetingPlatform> {
    platform_from_process_names(&running_process_names())
}

/// Título curto a partir da primeira pergunta do cliente.
fn title_from_question(excerpt: &str) -> Option<String> {
    let clean = excerpt.trim().trim_end_matches('?').trim();
    if clean.chars().count() < 8 {
        return None;
    }
    let mut out = String::new();
    for word in clean.split_whitespace() {
        if out.chars().count() + word.chars().count() + 1 > 70 {
            out.push('…');
            break;
        }
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    let mut chars = out.chars();
    chars.next().map(|first| first.to_uppercase().collect::<String>() + chars.as_str())
}

impl Database {
    /// Sugestões de contexto para a reunião. Nada é gravado: o diretor confirma depois.
    pub fn suggest_meeting_context(&self, meeting_id: &str) -> PautaResult<ContextSuggestion> {
        let detail = self.get_meeting_detail(meeting_id)?;
        let mut out = ContextSuggestion::default();

        if detail.summary.title.trim() == DEFAULT_RECORDING_TITLE {
            out.title = detail.questions.first().and_then(|q| title_from_question(&q.excerpt));
        }

        let transcript = normalize_pt(&detail.turns.iter().map(|t| t.text.as_str()).collect::<Vec<_>>().join(" "));
        let words: HashSet<&str> = transcript.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect();
        if words.is_empty() {
            return Ok(out);
        }

        let known: HashSet<String> = detail
            .participants
            .iter()
            .filter_map(|p| p.email.as_deref().map(str::to_ascii_lowercase))
            .collect();

        let (senders, own) = {
            let conn = self.lock()?;
            let mut stmt = conn.prepare(
                "SELECT MAX(from_name), LOWER(from_email), COUNT(*) FROM messages
                 WHERE TRIM(from_name) <> '' GROUP BY LOWER(from_email)
                 ORDER BY MAX(date_ts) DESC LIMIT 2000",
            )?;
            let senders = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))?
                .collect::<Result<Vec<_>, _>>()?;
            let mut stmt = conn.prepare("SELECT LOWER(email) FROM accounts")?;
            let own = stmt.query_map([], |r| r.get::<_, String>(0))?.collect::<Result<HashSet<_>, _>>()?;
            (senders, own)
        };

        // Primeiro nome dito na conversa. Se vários remetentes têm o mesmo primeiro nome,
        // só vale quem também teve o sobrenome dito.
        let mut by_first: BTreeMap<String, Vec<(String, String, i64, bool)>> = BTreeMap::new();
        for (name, email, count) in senders {
            if own.contains(&email) || known.contains(&email) {
                continue;
            }
            let norm = normalize_pt(&name);
            let mut parts = norm.split_whitespace().filter(|p| p.chars().count() >= 3);
            let Some(first) = parts.next() else { continue };
            if !words.contains(first) {
                continue;
            }
            let surname_said = parts.any(|p| words.contains(p));
            by_first.entry(first.to_string()).or_default().push((name, email, count, surname_said));
        }
        for (_, cands) in by_first {
            let chosen: Vec<_> = if cands.len() == 1 { cands } else { cands.into_iter().filter(|c| c.3).collect() };
            if chosen.len() != 1 {
                continue;
            }
            let (name, email, count, _) = chosen.into_iter().next().unwrap();
            let first = name.split_whitespace().next().unwrap_or(&name).to_string();
            out.participants.push(ParticipantHint {
                evidence: format!("“{first}” foi dito na conversa; {count} e-mail(s) de {email} na Entrada"),
                name,
                email,
            });
            if out.participants.len() >= 5 {
                break;
            }
        }

        if detail.summary.client_name.trim().is_empty() {
            let mut domains: BTreeMap<String, usize> = BTreeMap::new();
            for p in &out.participants {
                if let Some((_, d)) = p.email.split_once('@') {
                    if !PUBLIC_EMAIL_DOMAINS.contains(&d) {
                        *domains.entry(d.to_string()).or_default() += 1;
                    }
                }
            }
            if let Some((domain, _)) = domains.into_iter().max_by_key(|(_, n)| *n) {
                let conn = self.lock()?;
                let earlier: Option<String> = conn
                    .query_row(
                        "SELECT client_name FROM meetings WHERE client_key = ?1 AND TRIM(client_name) <> ''
                         ORDER BY started_at DESC LIMIT 1",
                        params![domain],
                        |r| r.get(0),
                    )
                    .ok();
                let mails: i64 = conn.query_row(
                    "SELECT COUNT(*) FROM messages WHERE LOWER(from_email) LIKE ?1",
                    params![format!("%@{domain}")],
                    |r| r.get(0),
                )?;
                out.client_evidence = Some(format!("{mails} e-mail(s) de @{domain} na Entrada"));
                out.client_name = Some(earlier.unwrap_or_else(|| domain.clone()));
                out.client_key = Some(domain);
            }
        }
        Ok(out)
    }

    /// Atualiza título e plataforma de uma reunião (confirmação de sugestão ou edição).
    pub fn update_meeting_info(
        &self,
        meeting_id: &str,
        title: Option<&str>,
        platform: Option<MeetingPlatform>,
    ) -> PautaResult<()> {
        let conn = self.lock()?;
        if let Some(t) = title {
            let t = t.trim();
            if t.is_empty() {
                return Err(PautaError::Config("O título não pode ficar vazio.".into()));
            }
            let n = conn.execute("UPDATE meetings SET title = ?1 WHERE id = ?2", params![t, meeting_id])?;
            if n == 0 {
                return Err(PautaError::NotFound("Reunião não encontrada.".into()));
            }
        }
        if let Some(p) = platform {
            conn.execute("UPDATE meetings SET platform = ?1 WHERE id = ?2", params![p.as_str(), meeting_id])?;
        }
        Ok(())
    }

    /// Acrescenta um participante confirmado; ignora e-mail repetido.
    pub fn add_meeting_participant(&self, meeting_id: &str, name: &str, email: Option<&str>) -> PautaResult<()> {
        let email = email.map(str::trim).filter(|e| !e.is_empty()).map(str::to_ascii_lowercase);
        let conn = self.lock()?;
        if let Some(e) = &email {
            let exists: i64 = conn.query_row(
                "SELECT COUNT(*) FROM meeting_participants WHERE meeting_id = ?1 AND LOWER(email) = ?2",
                params![meeting_id, e],
                |r| r.get(0),
            )?;
            if exists > 0 {
                return Ok(());
            }
        }
        conn.execute(
            "INSERT INTO meeting_participants (id, meeting_id, name, email) VALUES (?1, ?2, ?3, ?4)",
            params![Uuid::new_v4().to_string(), meeting_id, name.trim(), email],
        )?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mail::parser::ParsedMessage;
    use crate::mail::{Account, FolderKind, Provider, TlsMode};
    use crate::meetings::{CreateMeetingInput, MeetingMode, QuestionState, TurnOrigin, LGPD_NOTICE_TEXT};

    fn account(db: &Database) {
        db.insert_account(&Account {
            id: "acc".into(),
            display_name: "Diretor".into(),
            email: "diretor@escritorio.com.br".into(),
            provider: Provider::Imap,
            imap_host: "imap.escritorio.com.br".into(),
            imap_port: 993,
            imap_tls: TlsMode::Tls,
            smtp_host: None,
            smtp_port: None,
            smtp_tls: None,
            created_at: "2026-12-01T10:00:00Z".into(),
        })
        .unwrap();
    }

    fn mail(db: &Database, uid: u32, name: &str, email: &str) {
        let parsed = ParsedMessage {
            message_id_header: Some(format!("<m{uid}@t>")),
            in_reply_to: None,
            references_header: None,
            from_name: name.into(),
            from_email: email.into(),
            to_addrs: "diretor@escritorio.com.br".into(),
            cc_addrs: String::new(),
            subject: "Assunto".into(),
            date_iso: "2026-12-10T10:00:00Z".into(),
            date_ts: 1_796_900_000 + uid as i64,
            body_text: Some("Corpo".into()),
            body_html_blocked: None,
            body_html_images: None,
            has_remote_images: false,
            preview: "Corpo".into(),
            attachments: Vec::new(),
        };
        db.upsert_message("acc", FolderKind::Inbox, uid, 1, &parsed).unwrap();
    }

    fn quick_meeting(db: &Database) -> String {
        db.create_meeting(&CreateMeetingInput {
            title: String::new(),
            client_name: String::new(),
            platform: MeetingPlatform::Outra,
            mode: MeetingMode::Remota,
            scope: String::new(),
            client_key: None,
            participants: Vec::new(),
            consent_confirmed: true,
            consent_notice_text: LGPD_NOTICE_TEXT.into(),
        })
        .unwrap()
        .id
    }

    #[test]
    fn detects_platform_from_process_names() {
        assert_eq!(platform_from_process_names(&["explorer.exe", "ms-teams.exe"]), Some(MeetingPlatform::Teams));
        assert_eq!(platform_from_process_names(&["Zoom.exe"]), Some(MeetingPlatform::Zoom));
        assert_eq!(platform_from_process_names(&["WhatsApp.exe"]), Some(MeetingPlatform::Whatsapp));
        assert_eq!(platform_from_process_names(&["chrome.exe"]), None);
    }

    #[test]
    fn quick_recording_starts_as_nova_gravacao_without_client() {
        let db = Database::open_in_memory().unwrap();
        let id = quick_meeting(&db);
        let d = db.get_meeting_detail(&id).unwrap();
        assert_eq!(d.summary.title, DEFAULT_RECORDING_TITLE);
        assert_eq!(d.summary.client_name, "");
        assert!(d.consent.is_some(), "o aviso confirmado no modal fica registrado");
    }

    #[test]
    fn suggests_participant_client_and_title_from_conversation_and_inbox() {
        let db = Database::open_in_memory().unwrap();
        account(&db);
        mail(&db, 1, "Marina Lopes", "marina@clienteexemplo.com.br");
        mail(&db, 2, "Marina Lopes", "marina@clienteexemplo.com.br");
        mail(&db, 3, "Carlos Souza", "carlos@outra.com.br");
        mail(&db, 4, "Diretor", "diretor@escritorio.com.br");
        let id = quick_meeting(&db);
        db.append_meeting_turn(&id, TurnOrigin::Outros, "2026-12-11T10:00:00Z", "Bom dia, aqui é a Marína da Cliente Exemplo.")
            .unwrap();
        db.append_meeting_question(&id, "como fica a cláusula 7.2 na transição do IBS?", "2026-12-11T10:01:00Z", QuestionState::Pendente, None, &[])
            .unwrap();

        let s = db.suggest_meeting_context(&id).unwrap();
        assert_eq!(s.participants.len(), 1);
        assert_eq!(s.participants[0].email, "marina@clienteexemplo.com.br");
        assert_eq!(s.client_key.as_deref(), Some("clienteexemplo.com.br"));
        assert_eq!(s.client_evidence.as_deref(), Some("2 e-mail(s) de @clienteexemplo.com.br na Entrada"));
        assert_eq!(s.title.as_deref(), Some("Como fica a cláusula 7.2 na transição do IBS"));

        db.add_meeting_participant(&id, "Marina Lopes", Some("marina@clienteexemplo.com.br")).unwrap();
        db.update_meeting_info(&id, Some("Cláusula 7.2"), Some(MeetingPlatform::Teams)).unwrap();
        let again = db.suggest_meeting_context(&id).unwrap();
        assert!(again.participants.is_empty(), "participante confirmado não é sugerido de novo");
        assert!(again.title.is_none(), "título já trocado não é sugerido de novo");
    }

    #[test]
    fn ambiguous_first_name_needs_surname() {
        let db = Database::open_in_memory().unwrap();
        account(&db);
        mail(&db, 1, "Ana Prado", "ana@alfa.com.br");
        mail(&db, 2, "Ana Reis", "ana@beta.com.br");
        let id = quick_meeting(&db);
        db.append_meeting_turn(&id, TurnOrigin::Outros, "2026-12-11T10:00:00Z", "Oi, é a Ana.").unwrap();
        assert!(db.suggest_meeting_context(&id).unwrap().participants.is_empty());
        db.append_meeting_turn(&id, TurnOrigin::Outros, "2026-12-11T10:00:05Z", "Ana Reis, da Beta.").unwrap();
        let s = db.suggest_meeting_context(&id).unwrap();
        assert_eq!(s.participants.len(), 1);
        assert_eq!(s.participants[0].email, "ana@beta.com.br");
    }
}
